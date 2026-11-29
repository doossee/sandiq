//! The git repository that carries `vault.kdbx` (libgit2, no `git` binary needed).
//!
//! Only two files are ever written by Sandiq: `vault.kdbx` and `.gitattributes`
//! (`*.kdbx binary`). Commit messages are `<device> <time>` and nothing else.

use std::{
    cell::Cell,
    path::{Path, PathBuf},
};

use git2::{
    build::RepoBuilder, Commit, Cred, ErrorClass, ErrorCode, FetchOptions, IndexAddOption, Oid, ProxyOptions,
    PushOptions, RemoteCallbacks, Repository, RepositoryInitOptions, Signature,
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
    cb.credentials(move |_url, _user, _allowed| {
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
        return Error::GitHub("нет доступа к репозиторию: войдите в GitHub заново".into());
    }
    if msg.contains("not found") && msg.contains("repository") || msg.contains("404") {
        return Error::GitHub("репозиторий не найден или нет доступа".into());
    }
    match e.class() {
        ErrorClass::Net | ErrorClass::Ssl | ErrorClass::Os | ErrorClass::Http => Error::Offline(e.message().to_string()),
        _ => Error::Git(e.message().to_string()),
    }
}

fn set_timeouts() {
    // Fail fast when there is no network instead of hanging the UI.
    unsafe {
        let _ = git2::opts::set_server_connect_timeout_in_milliseconds(10_000);
        let _ = git2::opts::set_server_timeout_in_milliseconds(30_000);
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
        store::write_atomic(&dir.join(GITATTRIBUTES), GITATTRIBUTES_CONTENT.as_bytes())?;
        Ok(Repo {
            repo,
            dir: dir.to_path_buf(),
            branch: branch.to_string(),
        })
    }

    pub fn open(dir: &Path, branch: &str) -> Result<Repo> {
        let repo = Repository::open(dir)?;
        Ok(Repo {
            repo,
            dir: dir.to_path_buf(),
            branch: branch.to_string(),
        })
    }

    /// Clones `url` into `dir`. An empty remote gives an empty repository.
    pub fn clone(url: &str, dir: &Path, branch: &str, auth: &Auth) -> Result<Repo> {
        set_timeouts();
        let tried = Cell::new(false);
        let mut fo = FetchOptions::new();
        fo.remote_callbacks(callbacks(auth, &tried));
        let mut proxy = ProxyOptions::new();
        proxy.auto();
        fo.proxy_options(proxy);
        let mut builder = RepoBuilder::new();
        builder.fetch_options(fo);
        let repo = builder.clone(url, dir).map_err(|e| map_net_error(e, tried.get()))?;
        let mut r = Repo {
            repo,
            dir: dir.to_path_buf(),
            branch: branch.to_string(),
        };
        if r.head().is_none() {
            match r.remote_head() {
                // the remote's default branch is not ours: check ours out
                Some(remote) => r.fast_forward(remote)?,
                // empty remote: make HEAD point at our branch
                None => r.repo.set_head(&format!("refs/heads/{branch}"))?,
            }
        }
        if !dir.join(GITATTRIBUTES).exists() {
            store::write_atomic(&dir.join(GITATTRIBUTES), GITATTRIBUTES_CONTENT.as_bytes())?;
        }
        r.branch = branch.to_string();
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
        let blob = self.repo.find_blob(entry.id())?;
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

    /// Commits the working `vault.kdbx` (and `.gitattributes`). With
    /// `merge_parent`, creates a merge commit whose tree also keeps files that
    /// only the other branch has (e.g. a README created on github.com).
    pub fn commit(&self, device: &str, message: &str, merge_parent: Option<Oid>) -> Result<Oid> {
        let mut index = self.repo.index()?;
        if let Some(other) = merge_parent {
            let theirs = self.repo.find_commit(other)?.tree()?;
            let ours = self.head().map(|h| self.repo.find_commit(h).and_then(|c| c.tree())).transpose()?;
            index.clear()?;
            if let Some(ours) = &ours {
                index.read_tree(ours)?;
            }
            for entry in theirs.iter() {
                let name = entry.name().unwrap_or_default().to_string();
                let in_ours = ours.as_ref().map(|t| t.get_name(&name).is_some()).unwrap_or(false);
                if !in_ours && name != DB_FILE {
                    let obj = entry.to_object(&self.repo)?;
                    if let Some(blob) = obj.as_blob() {
                        index.add_frombuffer(
                            &git2::IndexEntry {
                                ctime: git2::IndexTime::new(0, 0),
                                mtime: git2::IndexTime::new(0, 0),
                                dev: 0,
                                ino: 0,
                                mode: entry.filemode() as u32,
                                uid: 0,
                                gid: 0,
                                file_size: blob.size() as u32,
                                id: blob.id(),
                                flags: 0,
                                flags_extended: 0,
                                path: name.clone().into_bytes(),
                            },
                            blob.content(),
                        )?;
                    }
                }
            }
        }
        index.add_all([DB_FILE, GITATTRIBUTES].iter(), IndexAddOption::DEFAULT, None)?;
        index.write()?;
        let tree = self.repo.find_tree(index.write_tree()?)?;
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
        let mut fo = FetchOptions::new();
        fo.remote_callbacks(callbacks(auth, &tried));
        let mut proxy = ProxyOptions::new();
        proxy.auto();
        fo.proxy_options(proxy);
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
        for name in [DB_FILE, GITATTRIBUTES] {
            if let Some(entry) = tree.get_name(name) {
                let blob = self.repo.find_blob(entry.id())?;
                store::write_atomic(&self.dir.join(name), blob.content())?;
            }
        }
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
