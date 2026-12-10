//! The git repository that carries `vault.kdbx` (libgit2, no `git` binary needed).
//!
//! Only two files are ever written by Sandiq: `vault.kdbx` and `.gitattributes`
//! (`*.kdbx binary`). Commit messages are `<device> <time>` and nothing else.
//!
//! The remote is not trusted: the GitHub token goes only to `https://github.com`,
//! redirects are not followed, nothing but `vault.kdbx` is ever taken from the
//! remote's tree, and commits store the exact encrypted bytes (no git filters).

use std::{
    cell::Cell,
    path::{Path, PathBuf},
    sync::Once,
};

use git2::{
    Commit, ConfigLevel, Cred, ErrorClass, ErrorCode, FetchOptions, FileMode, ObjectType, Oid, ProxyOptions,
    PushOptions, RemoteCallbacks, RemoteRedirect, Repository, RepositoryInitOptions, Signature,
};
use zeroize::Zeroizing;

use crate::{
    config::DB_FILE,
    error::{Error, Result},
    store,
};

pub const GITATTRIBUTES: &str = ".gitattributes";
const GITATTRIBUTES_CONTENT: &str = "*.kdbx binary\n";
const REMOTE: &str = "origin";
/// Local attributes that switch every git filter off, whatever a remote ships.
const INFO_ATTRIBUTES: &str = "* -text -filter -ident -diff -merge\n";
/// A vault larger than this is not a vault: refuse it instead of loading it.
pub const MAX_VAULT_BYTES: usize = 256 * 1024 * 1024;

/// The GitHub token is sent only to GitHub over https. Local test remotes
/// (paths, `file://`) never get it, and neither does any other host.
pub fn token_allowed_for(url: &str) -> bool {
    match url.strip_prefix("https://github.com/") {
        Some(rest) => !rest.is_empty() && !rest.contains(['@', '\\']),
        None => false,
    }
}

/// Credentials for an `https://` remote: a GitHub token, sent as the password.
#[derive(Clone, Default)]
pub struct Auth {
    pub token: Option<Zeroizing<String>>,
}

impl Auth {
    pub fn none() -> Self {
        Auth { token: None }
    }
    pub fn token(t: impl Into<String>) -> Self {
        Auth {
            token: Some(Zeroizing::new(t.into())),
        }
    }
}

pub struct Repo {
    repo: Repository,
    dir: PathBuf,
    branch: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PushResult {
    Pushed,
    /// The remote moved on: fetch, merge and try again.
    Rejected,
}

fn callbacks<'a>(auth: &'a Auth, tried: &'a Cell<bool>) -> RemoteCallbacks<'a> {
    let mut cb = RemoteCallbacks::new();
    cb.credentials(move |url, _user, _allowed| {
        if !token_allowed_for(url) {
            return Err(git2::Error::from_str("credentials are sent only to https://github.com"));
        }
        if tried.replace(true) {
            return Err(git2::Error::from_str("authentication failed"));
        }
        match &auth.token {
            Some(t) => Cred::userpass_plaintext("x-access-token", t),
            None => Err(git2::Error::from_str("authentication required")),
        }
    });
    cb
}

fn map_net_error(e: git2::Error, tried_auth: bool) -> Error {
    let msg = e.message().to_lowercase();
    if e.code() == ErrorCode::Auth
        || tried_auth && (msg.contains("authentication") || msg.contains("401") || msg.contains("403"))
        || msg.contains("authentication required")
    {
        // a token was sent and refused (not "there is none": after the user
        // denied Keychain access, looking again would ask again)
        if !msg.contains("authentication required") {
            crate::github::TokenStore::forget();
        }
        return Error::GitHub("нет доступа к репозиторию: войдите в GitHub заново".into());
    }
    if msg.contains("not found") && msg.contains("repository") || msg.contains("404") {
        return Error::RepoNotFound;
    }
    // a certificate that does not check out is not "no network": it may be interception
    if e.class() == ErrorClass::Ssl || e.code() == ErrorCode::Certificate {
        return Error::Tls(e.message().to_string());
    }
    match e.class() {
        ErrorClass::Net | ErrorClass::Os | ErrorClass::Http => Error::Offline(e.message().to_string()),
        _ => Error::Git(e.message().to_string()),
    }
}

fn set_timeouts() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        // Fail fast when there is no network instead of hanging the UI.
        let _ = git2::opts::set_server_connect_timeout_in_milliseconds(10_000);
        let _ = git2::opts::set_server_timeout_in_milliseconds(30_000);
        // Ignore ~/.gitconfig and /etc/gitconfig: url.*.insteadOf or a proxy there
        // must not redirect the vault (or the token) somewhere else.
        for level in [ConfigLevel::Global, ConfigLevel::XDG, ConfigLevel::System, ConfigLevel::ProgramData] {
            let _ = git2::opts::set_search_path(level, "");
        }
    });
}

fn fetch_options<'a>(auth: &'a Auth, tried: &'a Cell<bool>) -> FetchOptions<'a> {
    let mut fo = FetchOptions::new();
    fo.remote_callbacks(callbacks(auth, tried));
    let mut proxy = ProxyOptions::new();
    proxy.auto();
    fo.proxy_options(proxy);
    fo.follow_redirects(RemoteRedirect::None);
    fo
}

fn write_info_attributes(repo: &Repository) -> Result<()> {
    let info = repo.path().join("info");
    std::fs::create_dir_all(&info)?;
    store::write_atomic(&info.join("attributes"), INFO_ATTRIBUTES.as_bytes())?;
    Ok(())
}

fn index_entry(path: &str, id: Oid, size: usize) -> git2::IndexEntry {
    git2::IndexEntry {
        ctime: git2::IndexTime::new(0, 0),
        mtime: git2::IndexTime::new(0, 0),
        dev: 0,
        ino: 0,
        mode: u32::from(FileMode::Blob),
        uid: 0,
        gid: 0,
        file_size: size as u32,
        id,
        flags: 0,
        flags_extended: 0,
        path: path.as_bytes().to_vec(),
    }
}

impl Repo {
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn db_path(&self) -> PathBuf {
        self.dir.join(DB_FILE)
    }

    /// Creates an empty repository with `.gitattributes`.
    pub fn init(dir: &Path, branch: &str) -> Result<Repo> {
        std::fs::create_dir_all(dir)?;
        let mut opts = RepositoryInitOptions::new();
        opts.initial_head(branch);
        let repo = Repository::init_opts(dir, &opts)?;
        write_info_attributes(&repo)?;
        store::write_atomic(&dir.join(GITATTRIBUTES), GITATTRIBUTES_CONTENT.as_bytes())?;
        Ok(Repo {
            repo,
            dir: dir.to_path_buf(),
            branch: branch.to_string(),
        })
    }

    pub fn open(dir: &Path, branch: &str) -> Result<Repo> {
        let repo = Repository::open(dir)?;
        write_info_attributes(&repo)?;
        Ok(Repo {
            repo,
            dir: dir.to_path_buf(),
            branch: branch.to_string(),
        })
    }

    /// Clones `url` into `dir`. An empty remote gives an empty repository.
    /// Only our branch is fetched and only `vault.kdbx` is taken from it: the
    /// remote's other files (symlinks, `.gitattributes`, anything) are never
    /// checked out.
    pub fn clone(url: &str, dir: &Path, branch: &str, auth: &Auth) -> Result<Repo> {
        let r = Repo::init(dir, branch)?;
        r.set_remote(url)?;
        if let Some(remote) = r.fetch(auth)? {
            r.fast_forward(remote)?;
        }
        Ok(r)
    }

    pub fn set_remote(&self, url: &str) -> Result<()> {
        match self.repo.find_remote(REMOTE) {
            Ok(r) if r.url().ok() == Some(url) => Ok(()),
            Ok(_) => Ok(self.repo.remote_set_url(REMOTE, url)?),
            Err(_) => {
                self.repo.remote(REMOTE, url)?;
                Ok(())
            }
        }
    }

    pub fn remote_url(&self) -> Option<String> {
        self.repo.find_remote(REMOTE).ok().and_then(|r| r.url().ok().map(String::from))
    }

    fn branch_ref(&self) -> String {
        format!("refs/heads/{}", self.branch)
    }

    fn tracking_ref(&self) -> String {
        format!("refs/remotes/{REMOTE}/{}", self.branch)
    }

    pub fn head(&self) -> Option<Oid> {
        self.repo.refname_to_id(&self.branch_ref()).ok()
    }

    /// Last known position of the remote branch (after the last fetch/push).
    pub fn remote_head(&self) -> Option<Oid> {
        self.repo.refname_to_id(&self.tracking_ref()).ok()
    }

    /// `vault.kdbx` as committed in `commit`.
    pub fn file_at(&self, commit: Oid) -> Result<Option<Vec<u8>>> {
        let commit = self.repo.find_commit(commit)?;
        let tree = commit.tree()?;
        let Some(entry) = tree.get_name(DB_FILE) else {
            return Ok(None);
        };
        if entry.kind() != Some(ObjectType::Blob) || entry.filemode() != i32::from(FileMode::Blob) {
            return Err(Error::Corrupt("vault.kdbx в репозитории — не обычный файл".into()));
        }
        let blob = self.repo.find_blob(entry.id())?;
        if blob.size() > MAX_VAULT_BYTES {
            return Err(Error::Corrupt("vault.kdbx в репозитории слишком большой".into()));
        }
        Ok(Some(blob.content().to_vec()))
    }

    /// Whether the working file differs from what HEAD has.
    pub fn working_file_changed(&self) -> Result<bool> {
        let path = self.db_path();
        if !path.exists() {
            return Ok(false);
        }
        let working = Oid::hash_file(git2::ObjectType::Blob, &path)?;
        let committed = match self.head() {
            Some(h) => {
                let tree = self.repo.find_commit(h)?.tree()?;
                tree.get_name(DB_FILE).map(|e| e.id())
            }
            None => None,
        };
        Ok(Some(working) != committed)
    }

    fn signature(device: &str) -> Result<Signature<'static>> {
        let name = if device.trim().is_empty() { "Sandiq" } else { device.trim() };
        Ok(Signature::now(name, "sandiq@localhost")?)
    }

    /// Commits `bytes` as `vault.kdbx` (and our `.gitattributes`). The blob is
    /// made from these exact bytes, so no git filter or attribute can change
    /// what is committed. With `merge_parent`, creates a merge commit that also
    /// keeps plain files only the other side has (never written to disk).
    pub fn commit(&self, device: &str, message: &str, merge_parent: Option<Oid>, bytes: &[u8]) -> Result<Oid> {
        let mut index = self.repo.index()?;
        index.clear()?;
        // start from what HEAD has (e.g. a README made on github.com stays)
        if let Some(h) = self.head() {
            index.read_tree(&self.repo.find_commit(h)?.tree()?)?;
        }
        // a merge also keeps regular files only the other side has; they are
        // carried in the tree, never written to disk
        if let Some(other) = merge_parent {
            let theirs = self.repo.find_commit(other)?.tree()?;
            for entry in theirs.iter() {
                let name = entry.name().unwrap_or_default();
                if name == DB_FILE || name == GITATTRIBUTES || index.get_path(Path::new(name), 0).is_some() {
                    continue;
                }
                if entry.kind() != Some(ObjectType::Blob) || entry.filemode() != i32::from(FileMode::Blob) {
                    continue;
                }
                let blob = self.repo.find_blob(entry.id())?;
                index.add_frombuffer(&index_entry(name, blob.id(), blob.size()), blob.content())?;
            }
        }
        let vault = self.repo.blob(bytes)?;
        if vault != Oid::hash_object(ObjectType::Blob, bytes)? {
            return Err(Error::Git("blob mismatch".into()));
        }
        index.add_frombuffer(&index_entry(DB_FILE, vault, bytes.len()), bytes)?;
        let attrs = GITATTRIBUTES_CONTENT.as_bytes();
        let attrs_id = self.repo.blob(attrs)?;
        index.add_frombuffer(&index_entry(GITATTRIBUTES, attrs_id, attrs.len()), attrs)?;
        index.write()?;
        let tree = self.repo.find_tree(index.write_tree()?)?;
        // the committed vault is exactly what was verified
        if tree.get_name(DB_FILE).map(|e| e.id()) != Some(vault) {
            return Err(Error::Git("committed vault differs from the verified file".into()));
        }
        let sig = Self::signature(device)?;
        let mut parents: Vec<Commit> = Vec::new();
        if let Some(h) = self.head() {
            parents.push(self.repo.find_commit(h)?);
        }
        if let Some(m) = merge_parent {
            parents.push(self.repo.find_commit(m)?);
        }
        let parent_refs: Vec<&Commit> = parents.iter().collect();
        let oid = self
            .repo
            .commit(Some(&self.branch_ref()), &sig, &sig, message, &tree, &parent_refs)?;
        // keep HEAD on our branch (first commit in a fresh clone)
        if self.repo.head().ok().and_then(|h| h.name().ok().map(String::from)) != Some(self.branch_ref()) {
            self.repo.set_head(&self.branch_ref())?;
        }
        Ok(oid)
    }

    /// Downloads the remote branch. Returns its commit, or None if the remote is empty.
    pub fn fetch(&self, auth: &Auth) -> Result<Option<Oid>> {
        set_timeouts();
        let mut remote = self
            .repo
            .find_remote(REMOTE)
            .map_err(|_| Error::Config("репозиторий для синхронизации не настроен".into()))?;
        let tried = Cell::new(false);
        let mut fo = fetch_options(auth, &tried);
        let refspec = format!("+{}:{}", self.branch_ref(), self.tracking_ref());
        remote
            .fetch(&[refspec.as_str()], Some(&mut fo), None)
            .map_err(|e| map_net_error(e, tried.get()))?;
        Ok(self.remote_head())
    }

    pub fn push(&self, auth: &Auth) -> Result<PushResult> {
        set_timeouts();
        let mut remote = self
            .repo
            .find_remote(REMOTE)
            .map_err(|_| Error::Config("репозиторий для синхронизации не настроен".into()))?;
        let tried = Cell::new(false);
        let rejected = Cell::new(false);
        let result = {
            let mut cb = callbacks(auth, &tried);
            cb.push_update_reference(|_refname, status| {
                if status.is_some() {
                    rejected.set(true);
                }
                Ok(())
            });
            let mut po = PushOptions::new();
            po.remote_callbacks(cb);
            let mut proxy = ProxyOptions::new();
            proxy.auto();
            po.proxy_options(proxy);
            po.follow_redirects(RemoteRedirect::None);
            let refspec = format!("{}:{}", self.branch_ref(), self.branch_ref());
            remote.push(&[refspec.as_str()], Some(&mut po))
        };
        match result {
            Ok(()) if rejected.get() => Ok(PushResult::Rejected),
            Ok(()) => {
                if let Some(h) = self.head() {
                    self.repo
                        .reference(&self.tracking_ref(), h, true, "push")?;
                }
                Ok(PushResult::Pushed)
            }
            Err(e) if e.code() == ErrorCode::NotFastForward
                || e.message().contains("non-fastforwardable")
                || e.message().contains("fetch first") =>
            {
                Ok(PushResult::Rejected)
            }
            Err(e) => Err(map_net_error(e, tried.get())),
        }
    }

    pub fn merge_base(&self, a: Oid, b: Oid) -> Option<Oid> {
        self.repo.merge_base(a, b).ok()
    }

    /// `ancestor` is reachable from `descendant` (or equal).
    pub fn contains(&self, descendant: Oid, ancestor: Oid) -> bool {
        descendant == ancestor || self.repo.graph_descendant_of(descendant, ancestor).unwrap_or(false)
    }

    /// Number of local commits the remote does not have yet.
    pub fn pending_commits(&self) -> usize {
        let Some(head) = self.head() else { return 0 };
        let Ok(mut walk) = self.repo.revwalk() else { return 0 };
        if walk.push(head).is_err() {
            return 0;
        }
        if let Some(r) = self.remote_head() {
            let _ = walk.hide(r);
        }
        walk.count()
    }

    /// Moves our branch to `target` (a descendant of HEAD) and writes its file.
    pub fn fast_forward(&self, target: Oid) -> Result<()> {
        let commit = self.repo.find_commit(target)?;
        let tree = commit.tree()?;
        // only the vault comes from the remote; our .gitattributes stays ours
        if let Some(bytes) = self.file_at(target)? {
            store::write_atomic(&self.db_path(), &bytes)?;
        }
        store::write_atomic(&self.dir.join(GITATTRIBUTES), GITATTRIBUTES_CONTENT.as_bytes())?;
        self.repo.reference(&self.branch_ref(), target, true, "fast-forward")?;
        if self.repo.head().ok().and_then(|h| h.name().ok().map(String::from)) != Some(self.branch_ref()) {
            self.repo.set_head(&self.branch_ref())?;
        }
        let mut index = self.repo.index()?;
        index.read_tree(&tree)?;
        index.write()?;
        Ok(())
    }

    /// Puts the committed file back (after a failed / foreign write).
    pub fn restore_working_file(&self) -> Result<()> {
        if let Some(h) = self.head() {
            if let Some(bytes) = self.file_at(h)? {
                store::write_atomic(&self.db_path(), &bytes)?;
            }
        }
        Ok(())
    }
}
