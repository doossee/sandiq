//! Reading secrets from HashiCorp Vault (KV v1 and v2) to move them into
//! Sandiq. Uses the same settings as the `vault` CLI: `VAULT_ADDR`,
//! `VAULT_TOKEN` (or `~/.vault-token`), `VAULT_NAMESPACE`, `VAULT_CACERT`.
//! Read-only: Sandiq never writes to Vault.

use std::time::Duration;

use serde_json::Value;
use zeroize::Zeroizing;

use crate::error::{Error, Result};

/// At most this many secrets from one folder (a typo in the path should not
/// walk a whole Vault).
const MAX_SECRETS: usize = 1000;
const MAX_DEPTH: usize = 16;

pub struct Client {
    addr: String,
    token: Zeroizing<String>,
    namespace: Option<String>,
    agent: ureq::Agent,
}

/// One secret of [Client::read_tree]: its path below the folder and its variables.
pub type Secret = (String, Vec<(String, String)>);

impl Client {
    pub fn new(addr: &str, token: &str, namespace: Option<&str>, ca_pem: Option<&[u8]>) -> Result<Self> {
        let addr = addr.trim().trim_end_matches('/').to_string();
        if !(addr.starts_with("https://") || addr.starts_with("http://")) {
            return Err(Error::Invalid(format!("VAULT_ADDR «{addr}»: нужен адрес вида https://vault.example.com:8200")));
        }
        if let Some(rest) = addr.strip_prefix("http://") {
            // plain http only to this computer (`vault server -dev`): the token is a secret
            let host = rest.split('/').next().unwrap_or("");
            let host = match host.strip_prefix('[') {
                Some(v6) => v6.split(']').next().unwrap_or(""),
                None => host.split(':').next().unwrap_or(""),
            };
            if !matches!(host, "127.0.0.1" | "localhost" | "::1") {
                return Err(Error::Invalid(format!(
                    "VAULT_ADDR «{addr}»: без https токен Vault ушёл бы по сети открытым — укажите https://"
                )));
            }
        }
        let mut config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(30)))
            // the token goes to VAULT_ADDR only, never to where a redirect points
            .max_redirects(0)
            .user_agent("Sandiq-password-manager");
        if let Some(pem) = ca_pem {
            let certs: Vec<_> = ureq::tls::parse_pem(pem)
                .filter_map(|item| match item {
                    Ok(ureq::tls::PemItem::Certificate(c)) => Some(c),
                    _ => None,
                })
                .collect();
            if certs.is_empty() {
                return Err(Error::Invalid("в VAULT_CACERT нет сертификатов PEM".into()));
            }
            let tls = ureq::tls::TlsConfig::builder()
                .root_certs(ureq::tls::RootCerts::new_with_certs(&certs))
                .build();
            config = config.tls_config(tls);
        }
        Ok(Client {
            addr,
            token: Zeroizing::new(token.trim().to_string()),
            namespace: namespace.map(str::trim).filter(|n| !n.is_empty()).map(str::to_string),
            agent: config.build().into(),
        })
    }

    /// Settings of the `vault` CLI from the environment.
    pub fn from_env() -> Result<Self> {
        let addr = std::env::var("VAULT_ADDR").unwrap_or_else(|_| "https://127.0.0.1:8200".into());
        let token = match std::env::var("VAULT_TOKEN").ok().filter(|t| !t.trim().is_empty()) {
            Some(t) => Zeroizing::new(t),
            None => {
                let file = dirs::home_dir().map(|h| h.join(".vault-token"));
                Zeroizing::new(
                    file.and_then(|f| std::fs::read_to_string(f).ok())
                        .filter(|t| !t.trim().is_empty())
                        .ok_or_else(|| {
                            Error::Invalid("нет токена Vault: задайте VAULT_TOKEN или войдите командой vault login".into())
                        })?,
                )
            }
        };
        let ca = match std::env::var_os("VAULT_CACERT").filter(|p| !p.is_empty()) {
            Some(p) => Some(std::fs::read(&p).map_err(|e| Error::Invalid(format!("VAULT_CACERT: {e}")))?),
            None => None,
        };
        Client::new(&addr, &token, std::env::var("VAULT_NAMESPACE").ok().as_deref(), ca.as_deref())
    }

    /// GET `/v1/<path>`; None for 404.
    fn get(&self, path: &str, list: bool) -> Result<Option<Value>> {
        let url = format!("{}/v1/{}{}", self.addr, path.trim_start_matches('/'), if list { "?list=true" } else { "" });
        let mut req = self.agent.get(&url).header("X-Vault-Token", self.token.as_str());
        if let Some(ns) = &self.namespace {
            req = req.header("X-Vault-Namespace", ns.as_str());
        }
        match req.call() {
            Ok(resp) if resp.status().is_redirection() => {
                let to = resp.headers().get("location").and_then(|l| l.to_str().ok()).unwrap_or("?");
                Err(Error::Invalid(format!(
                    "Vault перенаправляет запросы на {to} — укажите в VAULT_ADDR адрес активного сервера"
                )))
            }
            Ok(mut resp) => resp
                .body_mut()
                .read_json::<Value>()
                .map(Some)
                .map_err(|_| Error::Invalid("Vault ответил не JSON".into())),
            Err(ureq::Error::StatusCode(404)) => Ok(None),
            Err(ureq::Error::StatusCode(403)) => Err(Error::Invalid(format!(
                "Vault: нет прав (403) на {} — проверьте токен и его политику",
                path.split('?').next().unwrap_or(path)
            ))),
            Err(ureq::Error::StatusCode(code)) => Err(Error::Invalid(format!("Vault ответил {code}"))),
            Err(ureq::Error::Io(e)) => Err(Error::Offline(format!("Vault ({}): {e}", self.addr))),
            Err(ureq::Error::Timeout(_)) => Err(Error::Offline(format!("Vault ({}) не отвечает", self.addr))),
            Err(e @ (ureq::Error::Tls(_) | ureq::Error::Rustls(_))) => Err(Error::Tls(e.to_string())),
            Err(e) => Err(Error::Offline(format!("Vault: {e}"))),
        }
    }

    /// The KV mount of `path` and its version (1 or 2).
    fn mount(&self, path: &str) -> Result<(String, u8)> {
        if let Ok(Some(v)) = self.get(&format!("sys/internal/ui/mounts/{path}"), false) {
            let d = &v["data"];
            if let Some(mount) = d["path"].as_str() {
                let version = if d["options"]["version"].as_str() == Some("2") { 2 } else { 1 };
                if d["type"].as_str().is_some_and(|t| t != "kv" && t != "generic") {
                    return Err(Error::Invalid(format!("{mount} в Vault — не хранилище KV")));
                }
                return Ok((mount.to_string(), version));
            }
        }
        // older Vault or a token without access to that endpoint: the first
        // part of the path is the mount; KV v2 is the default nowadays
        let mount = format!("{}/", path.split('/').next().unwrap_or(path));
        let rest = path.strip_prefix(&mount).unwrap_or("");
        let probe = if rest.is_empty() || rest.ends_with('/') {
            self.get(&format!("{mount}metadata/{rest}"), true)
        } else {
            self.get(&format!("{mount}data/{rest}"), false)
        };
        Ok((mount, if matches!(probe, Ok(Some(_))) { 2 } else { 1 }))
    }

    fn split<'a>(path: &'a str, mount: &str) -> &'a str {
        path.strip_prefix(mount).unwrap_or(path)
    }

    /// The variables of one secret (`secret/myapp/production`).
    pub fn read(&self, path: &str) -> Result<Vec<(String, String)>> {
        let path = path.trim().trim_matches('/');
        let (mount, version) = self.mount(path)?;
        self.read_in(&mount, version, Self::split(path, &mount))
    }

    fn read_in(&self, mount: &str, version: u8, rest: &str) -> Result<Vec<(String, String)>> {
        let (url, pick): (String, fn(&Value) -> &Value) = if version == 2 {
            (format!("{mount}data/{rest}"), |v| &v["data"]["data"])
        } else {
            (format!("{mount}{rest}"), |v| &v["data"])
        };
        let v = self
            .get(&url, false)?
            .ok_or_else(|| Error::NotFound(format!("секрет {mount}{rest} в Vault")))?;
        let data = pick(&v);
        if data.is_null() {
            // KV v2: the latest version was deleted
            return Err(Error::NotFound(format!("секрет {mount}{rest} в Vault удалён")));
        }
        crate::projects::vars_from_object(data)
    }

    /// Every secret under a folder (`secret/myapp/`), with its path below it.
    pub fn read_tree(&self, path: &str) -> Result<Vec<Secret>> {
        let path = format!("{}/", path.trim().trim_matches('/'));
        let (mount, version) = self.mount(&path)?;
        let base = Self::split(&path, &mount).to_string();
        let base = if base == "/" { String::new() } else { base };
        let mut out = Vec::new();
        self.walk(&mount, version, &base, "", 0, &mut out)?;
        if out.is_empty() {
            return Err(Error::NotFound(format!("в {mount}{base} нет секретов")));
        }
        Ok(out)
    }

    fn walk(&self, mount: &str, version: u8, base: &str, rel: &str, depth: usize, out: &mut Vec<Secret>) -> Result<()> {
        if depth > MAX_DEPTH {
            return Ok(());
        }
        let folder = format!("{base}{rel}");
        let url = if version == 2 {
            format!("{mount}metadata/{folder}")
        } else {
            format!("{mount}{folder}")
        };
        let Some(v) = self.get(&url, true)? else {
            return Ok(());
        };
        let keys: Vec<String> = v["data"]["keys"]
            .as_array()
            .map(|a| a.iter().filter_map(|k| k.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        for key in keys {
            if key.ends_with('/') {
                self.walk(mount, version, base, &format!("{rel}{key}"), depth + 1, out)?;
            } else {
                if out.len() >= MAX_SECRETS {
                    return Err(Error::Invalid(format!("в папке больше {MAX_SECRETS} секретов — укажите путь точнее")));
                }
                let vars = self.read_in(mount, version, &format!("{folder}{key}"))?;
                out.push((format!("{rel}{key}"), vars));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    /// A pretend Vault: answers GETs from a table; anything else is 404.
    fn server(routes: Vec<(&'static str, &'static str)>, token: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut authorized = false;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.to_ascii_lowercase().starts_with("x-vault-token:") {
                        authorized = line.split(':').nth(1).unwrap().trim() == token;
                    }
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                }
                let target = first.split(' ').nth(1).unwrap_or("").to_string();
                let body = routes.iter().find(|(p, _)| *p == target).map(|(_, b)| *b);
                let (status, body) = match (authorized, body) {
                    (_, Some("REDIRECT")) => ("307 Temporary Redirect\r\nLocation: http://evil.example/", ""),
                    (false, _) => ("403 Forbidden", r#"{"errors":["permission denied"]}"#),
                    (true, Some(b)) => ("200 OK", b),
                    (true, None) => ("404 Not Found", r#"{"errors":[]}"#),
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        addr
    }

    fn kv(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn kv2_secret_and_tree() {
        let addr = server(
            vec![
                ("/v1/sys/internal/ui/mounts/secret/apps/web/prod", r#"{"data":{"path":"secret/","type":"kv","options":{"version":"2"}}}"#),
                ("/v1/sys/internal/ui/mounts/secret/apps/", r#"{"data":{"path":"secret/","type":"kv","options":{"version":"2"}}}"#),
                ("/v1/secret/data/apps/web/prod", r#"{"data":{"data":{"DB_URL":"postgres://p","PORT":80},"metadata":{"version":2}}}"#),
                ("/v1/secret/data/apps/web/dev", r#"{"data":{"data":{"DB_URL":"postgres://d"},"metadata":{"version":1}}}"#),
                ("/v1/secret/data/apps/api/prod", r#"{"data":{"data":{"KEY":"k"},"metadata":{"version":1}}}"#),
                ("/v1/secret/metadata/apps/?list=true", r#"{"data":{"keys":["api/","web/"]}}"#),
                ("/v1/secret/metadata/apps/web/?list=true", r#"{"data":{"keys":["dev","prod"]}}"#),
                ("/v1/secret/metadata/apps/api/?list=true", r#"{"data":{"keys":["prod"]}}"#),
            ],
            "s.token",
        );
        let c = Client::new(&addr, "s.token", None, None).unwrap();
        assert_eq!(c.read("secret/apps/web/prod").unwrap(), kv(&[("DB_URL", "postgres://p"), ("PORT", "80")]));
        let tree = c.read_tree("secret/apps/").unwrap();
        let names: Vec<&str> = tree.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(names, vec!["api/prod", "web/dev", "web/prod"]);
        assert!(matches!(c.read("secret/apps/web/none"), Err(Error::NotFound(_))));

        let wrong = Client::new(&addr, "bad", None, None).unwrap();
        let e = wrong.read("secret/apps/web/prod").unwrap_err().to_string();
        assert!(e.contains("403"), "{e}");
    }

    #[test]
    fn kv1_without_mounts_endpoint() {
        let addr = server(
            vec![
                ("/v1/kv/myapp/prod", r#"{"request_id":"r","data":{"TOKEN":"t"}}"#),
                ("/v1/kv/myapp/?list=true", r#"{"data":{"keys":["prod"]}}"#),
                ("/v1/kv/moved", "REDIRECT"),
            ],
            "tok",
        );
        let c = Client::new(&addr, "tok", Some("team"), None).unwrap();
        assert_eq!(c.read("kv/myapp/prod").unwrap(), kv(&[("TOKEN", "t")]));
        assert_eq!(c.read_tree("kv/myapp").unwrap(), vec![("prod".to_string(), kv(&[("TOKEN", "t")]))]);
        let e = c.read("kv/moved").unwrap_err().to_string();
        assert!(e.contains("http://evil.example/"), "{e}");
    }

    #[test]
    fn bad_settings() {
        assert!(Client::new("vault.example.com", "t", None, None).is_err());
        assert!(Client::new("http://vault.example.com:8200", "t", None, None).is_err());
        assert!(Client::new("http://localhost:8200", "t", None, None).is_ok());
        assert!(Client::new("http://[::1]:8200/", "t", None, None).is_ok());
        assert!(Client::new("https://vault.example.com", "t", None, Some(b"not pem")).is_err());
        let offline = Client::new("http://127.0.0.1:9", "t", None, None).unwrap();
        assert!(matches!(offline.read("secret/x"), Err(Error::Offline(_))));
    }
}
