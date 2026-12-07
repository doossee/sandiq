//! Several vaults on one computer: personal, work, a client's project. Each is a
//! complete Sandiq of its own — file, master password, settings, sync, Touch ID —
//! and one of them is current: the app shows it and `sandiq` commands use it.
//!
//! ```text
//! Sandiq/                the first vault ("main") stays where it always was
//!   vaults.toml          the list and the current vault (names only, no secrets)
//!   repo/ config.toml …  main
//!   vaults/work/         every other vault: the same layout inside
//! ```
//!
//! By default a new vault is synced to the same GitHub repository as the current
//! one, in a branch of its own named after the vault (`work`), so it needs no
//! new repository and no new access on GitHub. A vault to share with a team
//! goes to a repository of its own (only that repository is given to them).

use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    config::{Paths, RemoteConfig, Settings},
    error::{Error, Result},
    store,
};

/// The vault in the data folder itself (the only one before vaults existed).
pub const MAIN: &str = "main";
pub const MAIN_NAME: &str = "Основная";
const FILE: &str = "vaults.toml";
const MAX_VAULTS: usize = 64;
const MAX_NAME: usize = 64;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VaultInfo {
    /// Folder name, git branch, `--vault` argument: `[a-z0-9-]`, fixed.
    pub id: String,
    /// What people see; can be renamed.
    pub name: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    current: Option<String>,
    #[serde(default, rename = "vault")]
    vaults: Vec<VaultInfo>,
}

/// The list of vaults in a data folder.
#[derive(Debug)]
pub struct Registry {
    root: PathBuf,
    file: File,
}

impl Registry {
    /// `SANDIQ_HOME` or the platform data folder.
    pub fn from_env() -> Result<Registry> {
        Registry::load(&Paths::from_env()?.home)
    }

    pub fn load(root: &Path) -> Result<Registry> {
        let mut file: File = match fs::read_to_string(root.join(FILE)) {
            Ok(text) => toml::from_str(&text).map_err(|e| Error::Config(format!("{FILE}: {e}")))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => File::default(),
            Err(e) => return Err(e.into()),
        };
        // main is always there and first; nothing unknown or twice
        let mut seen = std::collections::HashSet::new();
        file.vaults.retain(|v| valid_id(&v.id) && seen.insert(v.id.clone()));
        match file.vaults.iter().position(|v| v.id == MAIN) {
            Some(0) => {}
            Some(i) => {
                let m = file.vaults.remove(i);
                file.vaults.insert(0, m);
            }
            None => file.vaults.insert(0, VaultInfo { id: MAIN.into(), name: MAIN_NAME.into() }),
        }
        for v in &mut file.vaults {
            if v.name.trim().is_empty() {
                v.name = v.id.clone();
            }
        }
        if file.current.as_deref().is_some_and(|c| !file.vaults.iter().any(|v| v.id == c)) {
            file.current = None;
        }
        Ok(Registry { root: root.to_path_buf(), file })
    }

    pub fn save(&self) -> Result<()> {
        Paths::new(&self.root).ensure_home()?;
        let text = toml::to_string(&self.file).map_err(|e| Error::Config(e.to_string()))?;
        store::write_atomic(&self.root.join(FILE), text.as_bytes())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn list(&self) -> &[VaultInfo] {
        &self.file.vaults
    }

    /// More than one vault: worth showing which one is in use.
    pub fn several(&self) -> bool {
        self.file.vaults.len() > 1
    }

    pub fn current(&self) -> &VaultInfo {
        let id = self.file.current.as_deref().unwrap_or(MAIN);
        self.file.vaults.iter().find(|v| v.id == id).unwrap_or(&self.file.vaults[0])
    }

    pub fn get(&self, id: &str) -> Option<&VaultInfo> {
        self.file.vaults.iter().find(|v| v.id == id)
    }

    /// A vault by id or by name (any case), as people type it.
    pub fn find(&self, what: &str) -> Result<&VaultInfo> {
        let w = what.trim();
        let lower = w.to_lowercase();
        self.get(w)
            .or_else(|| self.file.vaults.iter().find(|v| v.name.to_lowercase() == lower))
            .or_else(|| self.get(&slug(w)))
            .ok_or_else(|| {
                let names: Vec<String> = self.file.vaults.iter().map(|v| v.id.clone()).collect();
                Error::Invalid(format!("базы «{w}» нет; есть: {}", names.join(", ")))
            })
    }

    pub fn paths(&self, id: &str) -> Paths {
        paths_in(&self.root, id)
    }

    pub fn set_current(&mut self, id: &str) -> Result<()> {
        let id = self.find(id)?.id.clone();
        self.file.current = (id != MAIN).then_some(id);
        Ok(())
    }

    /// Registers a new vault (its folder is created; the vault itself is made
    /// by `Vault::create` / `clone_remote` in `paths(id)`). `id` defaults to
    /// one made from the name.
    pub fn add(&mut self, name: &str, id: Option<&str>) -> Result<VaultInfo> {
        let name = clean_name(name)?;
        if self.file.vaults.len() >= MAX_VAULTS {
            return Err(Error::Invalid(format!("не больше {MAX_VAULTS} баз")));
        }
        if self.file.vaults.iter().any(|v| v.name.to_lowercase() == name.to_lowercase()) {
            return Err(Error::Invalid(format!("база «{name}» уже есть")));
        }
        let id = match id {
            Some(id) => {
                let id = id.trim().to_string();
                if !valid_id(&id) {
                    return Err(Error::Invalid(
                        "короткое имя базы — латинские буквы, цифры и «-», например work".into(),
                    ));
                }
                if self.get(&id).is_some() || self.paths(&id).home.exists() {
                    return Err(Error::Invalid(format!("база «{id}» уже есть")));
                }
                id
            }
            None => self.free_id(&slug(&name)),
        };
        let info = VaultInfo { id: id.clone(), name };
        self.file.vaults.push(info.clone());
        self.paths(&id).ensure_home()?;
        Ok(info)
    }

    fn free_id(&self, base: &str) -> String {
        let base = if base.is_empty() { "vault" } else { base };
        let taken = |id: &str| id == MAIN || self.get(id).is_some() || self.paths(id).home.exists();
        if !taken(base) {
            return base.to_string();
        }
        (2..).map(|n| format!("{base}-{n}")).find(|id| !taken(id)).unwrap()
    }

    pub fn rename(&mut self, id: &str, name: &str) -> Result<()> {
        let name = clean_name(name)?;
        let id = self.find(id)?.id.clone();
        if self.file.vaults.iter().any(|v| v.id != id && v.name.to_lowercase() == name.to_lowercase()) {
            return Err(Error::Invalid(format!("база «{name}» уже есть")));
        }
        if let Some(v) = self.file.vaults.iter_mut().find(|v| v.id == id) {
            v.name = name;
        }
        Ok(())
    }

    /// Forgets a vault on this computer and deletes its folder. Its copy on
    /// GitHub (the branch) stays: the vault can be connected again.
    pub fn remove(&mut self, id: &str) -> Result<VaultInfo> {
        let info = self.find(id)?.clone();
        if info.id == MAIN {
            return Err(Error::Invalid("основную базу убрать нельзя — только переименовать".into()));
        }
        let home = self.paths(&info.id).home;
        if home.exists() {
            fs::remove_dir_all(&home)?;
        }
        self.file.vaults.retain(|v| v.id != info.id);
        if self.file.current.as_deref() == Some(info.id.as_str()) {
            self.file.current = None;
        }
        Ok(info)
    }
}

pub fn paths_in(root: &Path, id: &str) -> Paths {
    if id == MAIN {
        Paths::new(root)
    } else {
        Paths::new(root.join("vaults").join(id))
    }
}

/// Where a new vault is synced by default: the repository of `from` (the
/// current vault), in a branch named after the new vault.
pub fn default_remote(from: &Settings, id: &str) -> Option<RemoteConfig> {
    from.remote.as_ref().map(|r| RemoteConfig { url: r.url.clone(), branch: branch_for(id) })
}

/// The vaults in a repository (its branches, `main` first), for connecting one
/// on another computer. GitHub is asked with the stored token; a local path or
/// `file://` remote (tests, mirrors) is read directly.
pub fn remote_vaults(url: &str) -> Result<Vec<String>> {
    let remote = RemoteConfig { url: url.to_string(), branch: MAIN.into() };
    let mut names = if let Some(slug) = remote.github_slug() {
        let token = crate::github::TokenStore::load()
            .ok_or_else(|| Error::GitHub("войдите в GitHub, чтобы увидеть базы в репозитории".into()))?;
        crate::github::list_branches(&token, &slug)?
    } else if url.starts_with('/') || url.starts_with("file://") {
        let repo = git2::Repository::open(url.trim_start_matches("file://")).map_err(|_| Error::RepoNotFound)?;
        let branches = repo.branches(Some(git2::BranchType::Local))?;
        branches
            .filter_map(|b| b.ok().and_then(|(b, _)| b.name().ok().flatten().map(String::from)))
            .collect()
    } else {
        return Err(Error::Invalid("список баз есть только для GitHub и локальных репозиториев".into()));
    };
    names.retain(|n| valid_id(n));
    names.sort_by_key(|n| (n != MAIN, n.clone()));
    Ok(names)
}

/// The git branch of a vault in a shared repository.
pub fn branch_for(id: &str) -> String {
    if id == MAIN {
        "main".into()
    } else {
        id.to_string()
    }
}

/// Settings for a new vault: the current vault's (device name, timers, the
/// GitHub app), its own remote.
pub fn settings_for_new(from: &Settings, remote: Option<RemoteConfig>) -> Settings {
    let mut s = from.clone();
    s.remote = remote;
    s
}

/// The keychain item of a vault's Touch ID key. Main keeps the name it had.
pub fn keychain_account(id: &str) -> String {
    if id == MAIN {
        "quick-unlock".into()
    } else {
        format!("quick-unlock:{id}")
    }
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 32
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !id.starts_with('-')
        && !id.ends_with('-')
        && !id.contains("--")
}

fn clean_name(name: &str) -> Result<String> {
    let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err(Error::Invalid("укажите название базы".into()));
    }
    if name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
        return Err(Error::Invalid(format!("название базы — до {MAX_NAME} символов")));
    }
    Ok(name)
}

/// An id from a name: "Работа" → "rabota", "Client ACME" → "client-acme".
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        let piece = match c {
            'a'..='z' | '0'..='9' => {
                out.push(c);
                continue;
            }
            'а' => "a", 'б' => "b", 'в' => "v", 'г' => "g", 'д' => "d", 'е' | 'ё' | 'э' => "e",
            'ж' => "zh", 'з' => "z", 'и' | 'й' => "i", 'к' => "k", 'л' => "l", 'м' => "m",
            'н' => "n", 'о' => "o", 'п' => "p", 'р' => "r", 'с' => "s", 'т' => "t", 'у' => "u",
            'ф' => "f", 'х' => "h", 'ц' => "ts", 'ч' => "ch", 'ш' => "sh", 'щ' => "sch",
            'ы' => "y", 'ю' => "yu", 'я' => "ya", 'ъ' | 'ь' => "",
            _ => "-",
        };
        out.push_str(piece);
    }
    let mut id = String::new();
    for part in out.split('-').filter(|p| !p.is_empty()) {
        if id.len() + part.len() + 1 > 32 {
            break;
        }
        if !id.is_empty() {
            id.push('-');
        }
        id.push_str(part);
    }
    if id == MAIN {
        id.push_str("-2");
    }
    id
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        // no file: just main, in the data folder itself
        let mut r = Registry::load(root).unwrap();
        assert_eq!(r.list().len(), 1);
        assert_eq!(r.current().id, MAIN);
        assert_eq!(r.paths(MAIN).home, root);
        assert!(!r.several());

        let work = r.add("Работа", None).unwrap();
        assert_eq!(work, VaultInfo { id: "rabota".into(), name: "Работа".into() });
        assert_eq!(r.paths("rabota").home, root.join("vaults/rabota"));
        assert!(root.join("vaults/rabota").is_dir());
        assert!(r.add("работа", None).is_err(), "same name");
        assert_eq!(r.add("Client ACME!", Some("acme")).unwrap().id, "acme");
        assert!(r.add("x", Some("Bad Id")).is_err());
        assert!(r.add("y", Some("acme")).is_err());
        assert_eq!(r.add("main", None).unwrap().id, "main-2");
        r.set_current("работа").unwrap();
        r.save().unwrap();

        let mut r = Registry::load(root).unwrap();
        assert_eq!(r.current().id, "rabota");
        assert_eq!(r.find("ACME").unwrap().id, "acme"); // by id, any case → by slug
        assert_eq!(r.find("client acme!").unwrap().id, "acme"); // by name
        assert!(r.find("nope").unwrap_err().to_string().contains("есть: main, rabota, acme"));
        r.rename("rabota", "  Работа   и проекты ").unwrap();
        assert_eq!(r.get("rabota").unwrap().name, "Работа и проекты");
        assert!(r.rename("acme", "основная").is_err());
        assert!(r.remove(MAIN).is_err());
        r.remove("rabota").unwrap();
        assert!(!root.join("vaults/rabota").exists());
        assert_eq!(r.current().id, MAIN);
        r.rename(MAIN, "Личная").unwrap();
        r.save().unwrap();
        let r = Registry::load(root).unwrap();
        assert_eq!(r.list().iter().map(|v| v.name.as_str()).collect::<Vec<_>>(), ["Личная", "Client ACME!", "main"]);
    }

    #[test]
    fn broken_file_entries_are_dropped() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(FILE),
            "current = \"gone\"\n[[vault]]\nid = \"work\"\nname = \"\"\n[[vault]]\nid = \"../x\"\nname = \"x\"\n[[vault]]\nid = \"main\"\nname = \"Моя\"\n[[vault]]\nid = \"work\"\nname = \"again\"\n",
        )
        .unwrap();
        let r = Registry::load(dir.path()).unwrap();
        assert_eq!(
            r.list(),
            [
                VaultInfo { id: "main".into(), name: "Моя".into() },
                VaultInfo { id: "work".into(), name: "work".into() }
            ]
        );
        assert_eq!(r.current().id, MAIN);
    }

    #[test]
    fn slugs() {
        assert_eq!(slug("Работа"), "rabota");
        assert_eq!(slug("Семья и дети"), "semya-i-deti");
        assert_eq!(slug("Client ACME, Inc."), "client-acme-inc");
        assert_eq!(slug("日本"), "");
        assert_eq!(slug("Main"), "main-2");
        assert!(slug(&"очень длинное название ".repeat(5)).len() <= 32);
        for s in ["Работа", "Client ACME, Inc.", "x"] {
            assert!(valid_id(&slug(s)), "{s}");
        }
        assert!(!valid_id("a--b") && !valid_id("-a") && !valid_id("A") && !valid_id("a/b") && !valid_id(""));
        assert_eq!(keychain_account(MAIN), "quick-unlock");
        assert_eq!(keychain_account("work"), "quick-unlock:work");
        assert_eq!(branch_for("work"), "work");
    }
}
