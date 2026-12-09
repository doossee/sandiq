//! Servers that receive an environment. Whenever the environment changes on
//! your computer, its sealed file goes to each server over your own SSH (your
//! keys, `~/.ssh/config`); `sandiq run --watch` there restarts the program with
//! the new variables, or `docker compose up -d` recreates the containers whose
//! variables changed.
//!
//! The servers of an environment are listed in its entry (field «Серверы»,
//! one per line), so every computer with the vault knows them:
//!
//! ```text
//! root@203.0.113.5:/etc/sandiq/myapp-production
//! deploy@app.example.com:/home/deploy/.sandiq/myapp-production port=2222 compose=/srv/myapp
//! ```
//!
//! The server keeps its environment in one folder, readable by its owner only:
//! `key` (the environment's key), `env.kdbx` (the sealed variables) and, with
//! Compose, `compose` (runs `docker compose` with them).
//!
//! The server gets neither the master password nor the vault, and needs no
//! access to GitHub.

use std::collections::BTreeMap;
use std::io::Write;
use std::process::{Command, Stdio};

use keepass::Database;
use serde::Serialize;

use crate::config::Paths;
use crate::error::{Error, Result};
use crate::model::{self, CustomField};
use crate::projects::{self, EnvRef};

/// The field of an environment entry listing its servers.
pub const SERVERS_FIELD: &str = "Серверы";
pub const KEY_FILE: &str = "key";
pub const ENV_FILE: &str = "env.kdbx";
pub const COMPOSE_FILE: &str = "compose";
/// The local record of pushes, in the vault's folder (not synced).
const RECORD_FILE: &str = "servers.json";
/// `SANDIQ_SSH`: another ssh command, e.g. `ssh -i ~/.ssh/deploy` (split on spaces).
pub const SSH_VAR: &str = "SANDIQ_SSH";

/// One server of an environment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Server {
    /// `user@host`, or a `Host` from `~/.ssh/config`
    pub host: String,
    /// the folder with `key` and `env.kdbx` (absolute)
    pub dir: String,
    pub port: Option<u16>,
    /// the folder of `docker-compose.yml`: after a push, `docker compose up -d` there
    pub compose: Option<String>,
    /// sandiq on the server, when it is not on the PATH of an SSH command
    pub bin: Option<String>,
}

impl Server {
    pub fn new(host: &str, dir: &str) -> Result<Server> {
        let s = Server {
            host: host.trim().to_string(),
            dir: dir.trim().trim_end_matches('/').to_string(),
            port: None,
            compose: None,
            bin: None,
        };
        s.check()?;
        Ok(s)
    }

    /// `host:/dir [port=N] [compose=/dir] [bin=/path]`
    pub fn parse(line: &str) -> Result<Server> {
        let mut words = line.split_whitespace();
        let first = words.next().unwrap_or_default();
        let (host, dir) = first
            .find(":/")
            .map(|i| (&first[..i], &first[i + 1..]))
            .ok_or_else(|| Error::Invalid(format!("«{line}»: нужно хост:/папка, например root@203.0.113.5:/etc/sandiq/myapp")))?;
        let mut s = Server::new(host, dir)?;
        for w in words {
            let (k, v) = w
                .split_once('=')
                .ok_or_else(|| Error::Invalid(format!("«{line}»: непонятно «{w}»")))?;
            match k {
                "port" => s.port = Some(v.parse().map_err(|_| Error::Invalid(format!("«{line}»: порт — число")))?),
                "compose" => s.compose = Some(v.trim_end_matches('/').to_string()),
                "bin" => s.bin = Some(v.to_string()),
                _ => return Err(Error::Invalid(format!("«{line}»: непонятно «{k}»"))),
            }
        }
        s.check()?;
        Ok(s)
    }

    pub fn to_line(&self) -> String {
        let mut line = format!("{}:{}", self.host, self.dir);
        if let Some(p) = self.port {
            line.push_str(&format!(" port={p}"));
        }
        if let Some(c) = &self.compose {
            line.push_str(&format!(" compose={c}"));
        }
        if let Some(b) = &self.bin {
            line.push_str(&format!(" bin={b}"));
        }
        line
    }

    /// What people call it: the host (and its port).
    pub fn label(&self) -> String {
        match self.port {
            Some(p) => format!("{}:{p}", self.host),
            None => self.host.clone(),
        }
    }

    fn check(&self) -> Result<()> {
        let plain = |s: &str| !s.is_empty() && !s.chars().any(|c| c.is_whitespace() || c.is_control());
        // a host starting with "-" would be read by ssh as an option
        if !plain(&self.host) || self.host.starts_with('-') {
            return Err(Error::Invalid(format!("«{}»: не похоже на адрес сервера (user@host)", self.host)));
        }
        for p in [Some(&self.dir), self.compose.as_ref(), self.bin.as_ref()].into_iter().flatten() {
            if !plain(p) || !p.starts_with('/') {
                return Err(Error::Invalid(format!("«{p}»: нужен полный путь на сервере, без пробелов")));
            }
        }
        Ok(())
    }

    fn bin(&self) -> String {
        self.bin.clone().unwrap_or_else(|| "sandiq".into())
    }

    fn path(&self, name: &str) -> String {
        format!("{}/{name}", self.dir)
    }
}

// ------------------------------------------------------------------ the list in the entry

/// The servers of an environment (none if it has none or does not exist).
pub fn servers(db: &Database, r: &EnvRef) -> Result<Vec<Server>> {
    let Some(id) = projects::find(db, r) else {
        return Ok(Vec::new());
    };
    let e = db.entry(id).expect("found");
    let text = e.get(SERVERS_FIELD).unwrap_or_default().to_string();
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(Server::parse)
        .collect()
}

/// Replaces the servers of an environment (no field when there are none).
pub fn set_servers(db: &mut Database, r: &EnvRef, list: &[Server]) -> Result<()> {
    let id = projects::find(db, r).ok_or_else(|| Error::NotFound(format!("окружение {r}")))?;
    let mut data = model::read_entry(&db.entry(id).expect("found"));
    data.fields.retain(|f| f.name != SERVERS_FIELD);
    if !list.is_empty() {
        data.fields.push(CustomField {
            name: SERVERS_FIELD.to_string(),
            value: list.iter().map(Server::to_line).collect::<Vec<_>>().join("\n"),
            protected: false,
        });
    }
    model::update_entry(db, id, &data)?;
    Ok(())
}

/// Every environment that has servers.
pub fn all(db: &Database) -> Vec<(EnvRef, Vec<Server>)> {
    projects::list(db)
        .into_iter()
        .filter_map(|e| {
            let r = EnvRef::new(&e.project, &e.env).ok()?;
            let list = servers(db, &r).ok()?;
            (!list.is_empty()).then_some((r, list))
        })
        .collect()
}

/// The sealed file a server gets: the environment's variables and its key.
pub fn sealed(db: &Database, r: &EnvRef) -> Result<Vec<u8>> {
    let key = projects::server_key(db, r)
        .ok_or_else(|| Error::Invalid(format!("у {r} нет ключа для серверов — подключите сервер заново: sandiq server add")))?;
    let vars = projects::vars(db, r)?;
    projects::seal(r, &vars, &key)
}

/// The folder a new server keeps the environment in: `/etc/sandiq/…` for
/// root, `~/.sandiq/…` for anyone else.
pub fn default_dir(r: &EnvRef, uid: u32, home: &str) -> String {
    let slug: String = format!("{}-{}", r.project.replace('/', "-"), r.env)
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' { c } else { '-' })
        .collect();
    if uid == 0 {
        format!("/etc/sandiq/{slug}")
    } else {
        format!("{}/.sandiq/{slug}", home.trim_end_matches('/'))
    }
}

// ------------------------------------------------------------------ ssh

/// How to talk to servers: `batch` never asks anything (the app); without it
/// ssh may ask for a password or to trust a new server, on the terminal.
#[derive(Debug, Clone, Copy)]
pub struct Ssh {
    pub batch: bool,
}

impl Ssh {
    /// Runs a POSIX sh script on the server; returns what it printed.
    pub fn run(&self, host: &str, port: Option<u16>, script: &str, input: Option<&[u8]>) -> Result<String> {
        let (program, extra) = ssh_program();
        let mut cmd = Command::new(&program);
        cmd.args(&extra).args(["-o", "ConnectTimeout=15"]);
        if self.batch {
            cmd.args(["-o", "BatchMode=yes"]);
        }
        if let Some(p) = port {
            cmd.args(["-p", &p.to_string()]);
        }
        // the login shell may be anything: it only starts sh with the script
        cmd.arg(host).arg(format!("sh -c {}", sh_quote(script)));
        cmd.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                Error::Server(format!("нет программы {program}: нужен OpenSSH (ssh)"))
            } else {
                Error::Io(e)
            }
        })?;
        let writer = match (input, child.stdin.take()) {
            (Some(bytes), Some(mut stdin)) => {
                let bytes = bytes.to_vec();
                Some(std::thread::spawn(move || {
                    let _ = stdin.write_all(&bytes);
                }))
            }
            _ => None,
        };
        let out = child.wait_with_output()?;
        if let Some(w) = writer {
            let _ = w.join();
        }
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        if out.status.success() {
            return Ok(stdout);
        }
        let err = String::from_utf8_lossy(&out.stderr);
        let said = err.lines().map(str::trim).filter(|l| !l.is_empty()).next_back().unwrap_or("").to_string();
        let shown = match port {
            Some(p) => format!("{host}:{p}"),
            None => host.to_string(),
        };
        Err(Error::Server(match out.status.code() {
            // ssh itself: no connection, no key, an unknown server
            Some(255) if self.batch && (said.contains("Host key verification") || said.contains("Permission denied")) => {
                format!("{shown}: {said}. Подключитесь один раз из терминала (ssh {host}) и добавьте ключ в ssh-agent — тогда Sandiq сможет отправлять сам")
            }
            Some(255) => format!("не удалось подключиться к {shown}: {said}"),
            _ => format!("{shown}: {}", if said.is_empty() { "команда не выполнилась" } else { &said }),
        }))
    }

    /// Writes a file in the server's folder: whole or not at all, owner only.
    pub fn upload(&self, s: &Server, name: &str, bytes: &[u8]) -> Result<()> {
        let dir = sh_quote(&s.dir);
        let to = sh_quote(&s.path(name));
        // a temporary name of its own ($$): two pushes at once never write into one file
        let script = format!(
            "set -e; umask 077; mkdir -p {dir}; t={dir}/.{name}.$$; trap 'rm -f \"$t\"' EXIT; cat > \"$t\"; mv -f \"$t\" {to}"
        );
        self.run(&s.host, s.port, &script, Some(bytes)).map(drop)
    }

    /// Sends the sealed file; with Compose, recreates the containers whose
    /// variables changed. Returns what the server printed.
    pub fn push(&self, s: &Server, sealed: &[u8]) -> Result<String> {
        self.upload(s, ENV_FILE, sealed)?;
        if s.compose.is_none() {
            return Ok(String::new());
        }
        let script = format!("{} up -d 2>&1", sh_quote(&s.path(COMPOSE_FILE)));
        self.run(&s.host, s.port, &script, None)
    }

    /// What is on the server: its user, home, sandiq and Docker.
    pub fn probe(&self, host: &str, port: Option<u16>) -> Result<Probe> {
        let script = r#"printf 'uid=%s\n' "$(id -u)"
printf 'home=%s\n' "$HOME"
printf 'os=%s\n' "$(uname -sm)"
for b in "$(command -v sandiq 2>/dev/null)" /usr/local/bin/sandiq "$HOME/.local/bin/sandiq"; do
  if [ -n "$b" ] && [ -x "$b" ]; then printf 'bin=%s\n' "$b"; printf 'version=%s\n' "$("$b" --version 2>/dev/null)"; break; fi
done
if command -v docker >/dev/null 2>&1; then echo docker=1; fi
true"#;
        let out = self.run(host, port, script, None)?;
        let mut p = Probe::default();
        for line in out.lines() {
            match line.split_once('=') {
                Some(("uid", v)) => p.uid = v.trim().parse().unwrap_or(u32::MAX),
                Some(("home", v)) => p.home = v.trim().to_string(),
                Some(("os", v)) => p.os = v.trim().to_string(),
                Some(("bin", v)) => p.bin = Some(v.trim().to_string()),
                Some(("version", v)) => p.version = v.split_whitespace().last().map(str::to_string),
                Some(("docker", _)) => p.docker = true,
                _ => {}
            }
        }
        Ok(p)
    }

    /// Installs this version of the `sandiq` command on the server (checked
    /// against the release's checksums) and returns where it is.
    pub fn install(&self, host: &str, port: Option<u16>) -> Result<String> {
        let version = env!("CARGO_PKG_VERSION");
        let url = format!("https://github.com/doossee/sandiq/releases/download/v{version}/install.sh");
        let script = format!(
            "set -e; export SANDIQ_VERSION={version}
if command -v curl >/dev/null 2>&1; then curl -fsSL {url} | sh
elif command -v wget >/dev/null 2>&1; then wget -qO- {url} | sh
else echo 'на сервере нет ни curl, ни wget' >&2; exit 1; fi",
            url = sh_quote(&url)
        );
        self.run(host, port, &script, None)?;
        self.probe(host, port)?
            .bin
            .ok_or_else(|| Error::Server(format!("{host}: sandiq поставился, но не найден")))
    }

    /// Checks that the server opens its file with its key; returns the names
    /// of the variables it sees (never their values).
    pub fn verify(&self, s: &Server) -> Result<Vec<String>> {
        let script = format!(
            "SANDIQ_KEY_FILE={} {} env show --file {}",
            sh_quote(&s.path(KEY_FILE)),
            sh_quote(&s.bin()),
            sh_quote(&s.path(ENV_FILE))
        );
        let out = self.run(&s.host, s.port, &script, None)?;
        Ok(out
            .lines()
            .filter_map(|l| l.split_once('=').map(|(k, _)| k.trim().to_string()))
            .filter(|k| projects::is_var_name(k))
            .collect())
    }

    /// `compose` in the server's folder: `docker compose` with the variables,
    /// for the pushes and for running it by hand.
    pub fn install_compose_script(&self, s: &Server) -> Result<()> {
        let Some(dir) = &s.compose else { return Ok(()) };
        let script = format!(
            "#!/bin/sh\n\
             # docker compose with the variables of Sandiq: {env} up -d, {env} logs …\n\
             cd {dir} || exit 1\n\
             SANDIQ_KEY_FILE={key} exec {bin} run --file {file} -- docker compose \"$@\"\n",
            env = s.path(COMPOSE_FILE),
            dir = sh_quote(dir),
            key = sh_quote(&s.path(KEY_FILE)),
            bin = sh_quote(&s.bin()),
            file = sh_quote(&s.path(ENV_FILE)),
        );
        self.upload(s, COMPOSE_FILE, script.as_bytes())?;
        self.run(&s.host, s.port, &format!("chmod 700 {}", sh_quote(&s.path(COMPOSE_FILE))), None)
            .map(drop)
    }
}

/// What [Ssh::probe] found on a server.
#[derive(Debug, Clone, Default)]
pub struct Probe {
    pub uid: u32,
    pub home: String,
    pub os: String,
    pub bin: Option<String>,
    /// the version of its sandiq
    pub version: Option<String>,
    pub docker: bool,
}

fn ssh_program() -> (String, Vec<String>) {
    let custom = std::env::var(SSH_VAR).unwrap_or_default();
    let mut words = custom.split_whitespace().map(str::to_string);
    match words.next() {
        Some(p) => (p, words.collect()),
        None => ("ssh".into(), Vec::new()),
    }
}

/// One word for sh, whatever it contains.
pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Whether `version` (`0.5.0`) is at least `min`.
pub fn version_at_least(version: &str, min: &str) -> bool {
    let parse = |v: &str| -> Vec<u64> { v.trim_start_matches('v').split('.').map(|p| p.parse().unwrap_or(0)).collect() };
    parse(version) >= parse(min)
}

// ------------------------------------------------------------------ the record of pushes

/// The last push to one server, kept on this computer.
#[derive(Debug, Clone, Serialize, serde::Deserialize)]
pub struct Pushed {
    /// RFC 3339
    pub at: String,
    /// why it failed; none: it went through
    pub error: Option<String>,
}

type Record = BTreeMap<String, BTreeMap<String, Pushed>>;

/// The last push of every environment to each of its servers.
pub fn record(paths: &Paths) -> Record {
    std::fs::read(paths.home.join(RECORD_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn note_push(paths: &Paths, r: &EnvRef, s: &Server, result: &Result<String>) {
    let mut all = record(paths);
    all.entry(r.to_string()).or_default().insert(
        s.label(),
        Pushed {
            at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            error: result.as_ref().err().map(|e| e.to_string()),
        },
    );
    if let Ok(bytes) = serde_json::to_vec_pretty(&all) {
        let _ = crate::store::write_atomic(&paths.home.join(RECORD_FILE), &bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines() {
        let s = Server::parse("root@203.0.113.5:/etc/sandiq/shop-production").unwrap();
        assert_eq!(s.host, "root@203.0.113.5");
        assert_eq!(s.dir, "/etc/sandiq/shop-production");
        assert_eq!(s.to_line(), "root@203.0.113.5:/etc/sandiq/shop-production");
        let line = "deploy@[2001:db8::1]:/home/deploy/.sandiq/x port=2222 compose=/srv/shop bin=/opt/sandiq";
        let s = Server::parse(line).unwrap();
        assert_eq!(s.host, "deploy@[2001:db8::1]");
        assert_eq!((s.port, s.compose.as_deref(), s.bin.as_deref()), (Some(2222), Some("/srv/shop"), Some("/opt/sandiq")));
        assert_eq!(s.to_line(), line);
        assert_eq!(s.label(), "deploy@[2001:db8::1]:2222");
        for bad in ["host", "host:relative", "-oProxyCommand=x:/tmp", "h:/a port=x", "h:/a what=1", "h:/a compose=rel"] {
            assert!(Server::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn helpers() {
        let r = EnvRef::parse("clients/acme/production").unwrap();
        assert_eq!(default_dir(&r, 0, "/root"), "/etc/sandiq/clients-acme-production");
        assert_eq!(default_dir(&r, 1000, "/home/deploy/"), "/home/deploy/.sandiq/clients-acme-production");
        assert_eq!(sh_quote("it's"), r"'it'\''s'");
        assert!(version_at_least("0.5.0", "0.5.0") && version_at_least("0.10.1", "0.5.0"));
        assert!(!version_at_least("0.4.1", "0.5.0"));
    }

    #[test]
    fn stored_in_the_entry() {
        let mut db = Database::new();
        let r = EnvRef::parse("shop/production").unwrap();
        projects::set(&mut db, &r, &[("A".into(), "1".into())], projects::Mode::Merge).unwrap();
        assert!(servers(&db, &r).unwrap().is_empty());
        let list = vec![
            Server::new("root@a", "/etc/sandiq/shop-production").unwrap(),
            Server::parse("b:/srv/x compose=/srv/shop").unwrap(),
        ];
        set_servers(&mut db, &r, &list).unwrap();
        assert_eq!(servers(&db, &r).unwrap(), list);
        assert_eq!(all(&db).len(), 1);
        // not a variable
        assert_eq!(projects::vars(&db, &r).unwrap(), vec![("A".to_string(), "1".to_string())]);
        set_servers(&mut db, &r, &[]).unwrap();
        assert!(all(&db).is_empty());
    }
}
