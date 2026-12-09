//! Project secrets: the environment variables of a project, kept in the same
//! database as passwords and synced the same way.
//!
//! One entry per project environment: group `Проекты/<project>`, title
//! `<environment>`, tag `env`, one hidden field per variable. KeePassXC and
//! the app show it as an ordinary entry with custom fields; history keeps
//! every previous version of the variables.
//!
//! A variable whose name KeePass reserves (`URL`, `Notes`, `otp`, …) is stored
//! as `env:URL`; fields whose names are not variable names (added by hand in
//! the app, say «Комментарий») are kept but not exported.

use std::collections::BTreeMap;

use keepass::{db::EntryId, Database};
use serde::Serialize;
use serde_json::Value;

use zeroize::Zeroizing;

use crate::error::{Error, Result};
use crate::key::MasterKey;
use crate::model::{self, CustomField, EntryData};
use crate::store::{self, KdfParams};

pub const PROJECTS_GROUP: &str = "Проекты";
pub const ENV_TAG: &str = "env";
const RESERVED_PREFIX: &str = "env:";

/// `project/environment`; a project may be nested (`clients/acme/production`:
/// project `clients/acme`, environment `production`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvRef {
    pub project: String,
    pub env: String,
}

impl EnvRef {
    pub fn new(project: &str, env: &str) -> Result<Self> {
        let project: Vec<&str> = project.split('/').map(str::trim).filter(|p| !p.is_empty()).collect();
        let env = env.trim();
        if project.is_empty() || env.is_empty() || env.contains('/') {
            return Err(Error::Invalid("укажите проект и окружение, например myapp/production".into()));
        }
        Ok(EnvRef {
            project: project.join("/"),
            env: env.to_string(),
        })
    }

    pub fn parse(s: &str) -> Result<Self> {
        let s = s.trim().trim_matches('/');
        match s.rsplit_once('/') {
            Some((project, env)) => EnvRef::new(project, env),
            None => Err(Error::Invalid(format!(
                "«{s}»: укажите проект и окружение через «/», например {s}/production"
            ))),
        }
    }

    fn group_parts(&self) -> Vec<String> {
        std::iter::once(PROJECTS_GROUP.to_string())
            .chain(self.project.split('/').map(str::to_string))
            .collect()
    }
}

impl std::fmt::Display for EnvRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.project, self.env)
    }
}

/// A POSIX environment variable name: `[A-Za-z_][A-Za-z0-9_]*`.
pub fn is_var_name(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn stored_name(var: &str) -> String {
    if model::is_reserved_field(var) {
        format!("{RESERVED_PREFIX}{var}")
    } else {
        var.to_string()
    }
}

fn var_name(field: &str) -> Option<&str> {
    match field.strip_prefix(RESERVED_PREFIX) {
        Some(v) if is_var_name(v) => Some(v),
        Some(_) => None,
        None => (is_var_name(field) && !model::is_reserved_field(field)).then_some(field),
    }
}

/// The entry of an environment (outside the recycle bin).
pub fn find(db: &Database, r: &EnvRef) -> Option<EntryId> {
    let parts = r.group_parts();
    db.iter_all_entries()
        .find(|e| {
            let parent = e.parent().id();
            e.get_title() == Some(r.env.as_str())
                && model::group_path(db, parent) == parts
                && !model::is_in_trash(db, parent)
        })
        .map(|e| e.id())
}

/// The environment an entry is: an entry under `Проекты/<project>/`.
pub fn ref_of(db: &Database, id: EntryId) -> Option<EnvRef> {
    let e = db.entry(id)?;
    let parent = e.parent().id();
    let path = model::group_path(db, parent);
    if path.len() < 2 || path[0] != PROJECTS_GROUP || model::is_in_trash(db, parent) {
        return None;
    }
    let r = EnvRef::new(&path[1..].join("/"), e.get_title()?).ok()?;
    (find(db, &r) == Some(id)).then_some(r)
}

/// One environment in [list].
#[derive(Debug, Clone, Serialize)]
pub struct EnvSummary {
    pub project: String,
    pub env: String,
    pub vars: usize,
    pub id: String,
}

/// Every environment: entries anywhere under `Проекты/<project>/`.
pub fn list(db: &Database) -> Vec<EnvSummary> {
    let mut v: Vec<EnvSummary> = db
        .iter_all_entries()
        .filter_map(|e| {
            let parent = e.parent().id();
            let path = model::group_path(db, parent);
            if path.len() < 2 || path[0] != PROJECTS_GROUP || model::is_in_trash(db, parent) {
                return None;
            }
            let vars = e.fields.keys().filter(|k| var_name(k).is_some()).count();
            Some(EnvSummary {
                project: path[1..].join("/"),
                env: e.get_title().unwrap_or_default().to_string(),
                vars,
                id: e.id().uuid().to_string(),
            })
        })
        .collect();
    v.sort_by_key(|e| (e.project.to_lowercase(), e.env.to_lowercase()));
    v
}

/// The variables of an environment entry, sorted by name.
pub fn vars_of(db: &Database, id: EntryId) -> Result<Vec<(String, String)>> {
    let e = db.entry(id).ok_or_else(|| Error::NotFound("окружение".into()))?;
    let mut v: Vec<(String, String)> = e
        .fields
        .iter()
        .filter_map(|(k, val)| var_name(k).map(|n| (n.to_string(), val.get().to_string())))
        .collect();
    v.sort();
    Ok(v)
}

/// The variables of `r`.
pub fn vars(db: &Database, r: &EnvRef) -> Result<Vec<(String, String)>> {
    let id = find(db, r).ok_or_else(|| Error::NotFound(format!("окружение {r}")))?;
    vars_of(db, id)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Add new variables and change existing ones; keep the rest.
    Merge,
    /// The environment ends up with exactly these variables.
    Replace,
}

/// What [set] or [unset] changed. Names only, never values.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct Changes {
    pub created: bool,
    pub added: Vec<String>,
    pub changed: Vec<String>,
    pub removed: Vec<String>,
    pub unchanged: usize,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        !self.created && self.added.is_empty() && self.changed.is_empty() && self.removed.is_empty()
    }
}

/// Writes variables into an environment, creating it if needed. The previous
/// version goes to the entry's history.
pub fn set(db: &mut Database, r: &EnvRef, vars: &[(String, String)], mode: Mode) -> Result<Changes> {
    for (k, _) in vars {
        if !is_var_name(k) {
            return Err(Error::Invalid(format!(
                "«{k}» — не имя переменной: только латинские буквы, цифры и _, не с цифры"
            )));
        }
    }
    let wanted: BTreeMap<&str, &str> = vars.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let existing = find(db, r);
    let mut data = match existing {
        Some(id) => model::read_entry(&db.entry(id).expect("found")),
        None => {
            let mut d = EntryData::default();
            d.title = r.env.clone();
            d.tags = vec![ENV_TAG.to_string()];
            d
        }
    };
    let mut changes = Changes {
        created: existing.is_none(),
        ..Changes::default()
    };
    let mut fields: Vec<CustomField> = Vec::new();
    for f in std::mem::take(&mut data.fields) {
        let Some(name) = var_name(&f.name).map(str::to_string) else {
            fields.push(f); // not a variable: kept as it is
            continue;
        };
        match wanted.get(name.as_str()) {
            Some(v) if *v == f.value => {
                changes.unchanged += 1;
                fields.push(f);
            }
            Some(v) => {
                changes.changed.push(name.clone());
                fields.push(CustomField {
                    name: f.name.clone(),
                    value: v.to_string(),
                    protected: f.protected,
                });
            }
            None if mode == Mode::Replace => changes.removed.push(name),
            None => fields.push(f),
        }
    }
    for (k, v) in &wanted {
        let known = changes.changed.iter().any(|c| c == k)
            || fields.iter().any(|f| var_name(&f.name) == Some(*k));
        if !known {
            changes.added.push(k.to_string());
            fields.push(CustomField {
                name: stored_name(k),
                value: v.to_string(),
                protected: true,
            });
        }
    }
    if changes.is_empty() {
        return Ok(changes);
    }
    data.fields = fields;
    match existing {
        Some(id) => {
            model::update_entry(db, id, &data)?;
        }
        None => {
            let group = model::ensure_group_path(db, &r.group_parts().join("/"));
            model::add_entry(db, Some(group), &data)?;
        }
    }
    Ok(changes)
}

/// Removes variables from an environment.
pub fn unset(db: &mut Database, r: &EnvRef, names: &[String]) -> Result<Changes> {
    let id = find(db, r).ok_or_else(|| Error::NotFound(format!("окружение {r}")))?;
    let mut data = model::read_entry(&db.entry(id).expect("found"));
    let mut changes = Changes::default();
    data.fields.retain(|f| match var_name(&f.name) {
        Some(n) if names.iter().any(|x| x == n) => {
            changes.removed.push(n.to_string());
            false
        }
        _ => true,
    });
    for n in names {
        if !changes.removed.contains(n) {
            return Err(Error::NotFound(format!("переменная {n} в {r}")));
        }
    }
    model::update_entry(db, id, &data)?;
    Ok(changes)
}

// ------------------------------------------------------------------ .env files

/// Reads a `.env` file: `KEY=value`, `export KEY=value`, `# comments`,
/// `'literal'`, `"with \n escapes"` and backquotes, values over several lines
/// in quotes, `KEY=value # comment`. `${VAR}` is kept as written. A later
/// duplicate wins. Errors name the line, never its value.
pub fn parse_dotenv(text: &str) -> Result<Vec<(String, String)>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    let mut line = 1;
    let mut out: Vec<(String, String)> = Vec::new();
    let err = |line: usize, what: &str| Error::Invalid(format!(".env, строка {line}: {what}"));
    let is_blank = |c: char| c == ' ' || c == '\t' || c == '\r';
    while i < chars.len() {
        let c = chars[i];
        if c == '\n' {
            line += 1;
            i += 1;
            continue;
        }
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '#' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        let start_line = line;
        let mut key = String::new();
        while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == '.' || chars[i] == '-') {
            key.push(chars[i]);
            i += 1;
        }
        if key == "export" && i < chars.len() && is_blank(chars[i]) {
            while i < chars.len() && is_blank(chars[i]) {
                i += 1;
            }
            key.clear();
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == '.' || chars[i] == '-') {
                key.push(chars[i]);
                i += 1;
            }
        }
        while i < chars.len() && is_blank(chars[i]) {
            i += 1;
        }
        if key.is_empty() || i >= chars.len() || chars[i] != '=' {
            return Err(err(start_line, "ожидается ИМЯ=значение"));
        }
        if !is_var_name(&key) {
            return Err(err(start_line, &format!("«{key}» — не имя переменной")));
        }
        i += 1; // '='
        while i < chars.len() && is_blank(chars[i]) {
            i += 1;
        }
        let mut value = String::new();
        match chars.get(i) {
            Some(&q @ ('"' | '\'' | '`')) => {
                i += 1;
                let mut closed = false;
                while i < chars.len() {
                    let c = chars[i];
                    if c == q {
                        closed = true;
                        i += 1;
                        break;
                    }
                    if c == '\n' {
                        line += 1;
                    }
                    if c == '\r' && chars.get(i + 1) == Some(&'\n') {
                        i += 1;
                        continue;
                    }
                    if q == '"' && c == '\\' && i + 1 < chars.len() {
                        let n = chars[i + 1];
                        match n {
                            'n' => value.push('\n'),
                            'r' => value.push('\r'),
                            't' => value.push('\t'),
                            '"' | '\\' | '$' => value.push(n),
                            _ => {
                                value.push('\\');
                                value.push(n);
                            }
                        }
                        i += 2;
                        continue;
                    }
                    value.push(c);
                    i += 1;
                }
                if !closed {
                    return Err(err(start_line, "кавычка не закрыта"));
                }
                // the rest of the line may only be a comment
                while i < chars.len() && chars[i] != '\n' {
                    if !is_blank(chars[i]) && chars[i] != '#' {
                        return Err(err(line, "лишние символы после кавычки"));
                    }
                    if chars[i] == '#' {
                        while i < chars.len() && chars[i] != '\n' {
                            i += 1;
                        }
                        break;
                    }
                    i += 1;
                }
            }
            _ => {
                while i < chars.len() && chars[i] != '\n' {
                    let c = chars[i];
                    if c == '#' && value.ends_with([' ', '\t']) {
                        while i < chars.len() && chars[i] != '\n' {
                            i += 1;
                        }
                        break;
                    }
                    value.push(c);
                    i += 1;
                }
                let trimmed = value.trim_end().len();
                value.truncate(trimmed);
            }
        }
        match out.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = value,
            None => out.push((key, value)),
        }
    }
    Ok(out)
}

/// Output formats of [render].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// `.env`: `KEY=value`, quoted where needed.
    Dotenv,
    /// `export KEY='value'` for `eval` in sh/bash/zsh.
    Shell,
    /// `{"KEY": "value"}`.
    Json,
    /// `docker run --env-file`: `KEY=value` exactly, one line each.
    Docker,
    /// GitHub Actions `$GITHUB_ENV`: `KEY=value`, multi-line values as heredoc.
    GithubEnv,
}

pub fn render(vars: &[(String, String)], format: Format) -> Result<String> {
    let mut out = String::new();
    match format {
        Format::Json => {
            let map: serde_json::Map<String, Value> =
                vars.iter().map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect();
            out = serde_json::to_string_pretty(&Value::Object(map)).expect("strings serialize");
            out.push('\n');
        }
        Format::Dotenv => {
            for (k, v) in vars {
                out.push_str(&format!("{k}={}\n", dotenv_quote(v)));
            }
        }
        Format::Shell => {
            for (k, v) in vars {
                out.push_str(&format!("export {k}='{}'\n", v.replace('\'', r"'\''")));
            }
        }
        Format::Docker => {
            for (k, v) in vars {
                if v.contains(['\n', '\r']) {
                    return Err(Error::Invalid(format!(
                        "{k}: в значении перенос строки, а --env-file Docker такие не понимает — выберите формат dotenv или json"
                    )));
                }
                out.push_str(&format!("{k}={v}\n"));
            }
        }
        Format::GithubEnv => {
            for (k, v) in vars {
                if v.contains(['\n', '\r']) {
                    let mut delim = String::from("SANDIQ_EOF");
                    while v.contains(&delim) {
                        delim.push('_');
                    }
                    out.push_str(&format!("{k}<<{delim}\n{v}\n{delim}\n"));
                } else {
                    out.push_str(&format!("{k}={v}\n"));
                }
            }
        }
    }
    Ok(out)
}

fn dotenv_quote(v: &str) -> String {
    let plain = v
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "_-./:@%+,=".contains(c));
    if plain {
        return v.to_string();
    }
    if !v.contains(['\'', '\n', '\r']) {
        return format!("'{v}'");
    }
    let mut s = String::from("\"");
    for c in v.chars() {
        match c {
            '\\' => s.push_str("\\\\"),
            '"' => s.push_str("\\\""),
            '\n' => s.push_str("\\n"),
            '\r' => s.push_str("\\r"),
            '$' => s.push_str("\\$"),
            c => s.push(c),
        }
    }
    s.push('"');
    s
}

// ------------------------------------------------------------------ sealed files (servers, CI)
//
// A server gets neither the master password nor the whole database: it gets
// one environment in a small KDBX 4 file of its own, opened by a random
// 256-bit key (KeePassXC opens it too, with the key as the password). The key
// is kept in the environment's entry, so sealing again keeps the same key and
// the server's secret stays valid; the file itself may live in the project's
// git repository.

/// The field of an environment entry that keeps its server key.
pub const SERVER_KEY_FIELD: &str = "Ключ для серверов";
const SERVER_KEY_PREFIX: &str = "sandiq_";

/// A new server key: `sandiq_` and 256 random bits in base32.
pub fn new_server_key() -> Zeroizing<String> {
    let mut bytes = Zeroizing::new([0u8; 32]);
    getrandom::fill(&mut bytes[..]).expect("OS random number generator");
    let encoded = Zeroizing::new(base32::encode(base32::Alphabet::Rfc4648Lower { padding: false }, &bytes[..]));
    Zeroizing::new(format!("{SERVER_KEY_PREFIX}{}", encoded.as_str()))
}

/// The server key of an environment, if it has one.
pub fn server_key(db: &Database, r: &EnvRef) -> Option<Zeroizing<String>> {
    let id = find(db, r)?;
    let e = db.entry(id)?;
    let v = e.get(SERVER_KEY_FIELD)?.trim();
    (!v.is_empty()).then(|| Zeroizing::new(v.to_string()))
}

/// Stores the server key of an environment (the previous one goes to history).
pub fn set_server_key(db: &mut Database, r: &EnvRef, key: &str) -> Result<()> {
    let id = find(db, r).ok_or_else(|| Error::NotFound(format!("окружение {r}")))?;
    let mut data = model::read_entry(&db.entry(id).expect("found"));
    data.fields.retain(|f| f.name != SERVER_KEY_FIELD);
    data.fields.push(CustomField {
        name: SERVER_KEY_FIELD.to_string(),
        value: key.to_string(),
        protected: true,
    });
    model::update_entry(db, id, &data)?;
    Ok(())
}

/// A sealed file with the variables of `r`, opened by `key`.
pub fn seal(r: &EnvRef, vars: &[(String, String)], key: &str) -> Result<Vec<u8>> {
    let mut db = Database::with_config(store::new_database_config(KdfParams::default()));
    db.meta.database_name = Some(format!("Sandiq: {r}"));
    set(&mut db, r, vars, Mode::Replace)?;
    store::encrypt(&mut db, &MasterKey::from_password(key.trim()))
}

/// The environments of a sealed file and their variables, merged in order
/// (a file normally has one).
pub fn open_sealed(bytes: &[u8], key: &str) -> Result<(Vec<String>, BTreeMap<String, String>)> {
    let db = store::decrypt(bytes, &MasterKey::from_password(key.trim())).map_err(|e| match e {
        Error::WrongKeyOrCorrupt => Error::Invalid("ключ не подходит к этому файлу (или файл повреждён)".into()),
        e => e,
    })?;
    let mut names = Vec::new();
    let mut vars = BTreeMap::new();
    for env in list(&db) {
        names.push(format!("{}/{}", env.project, env.env));
        let id = model::parse_entry_id(&env.id).expect("own id");
        vars.extend(vars_of(&db, id)?);
    }
    if names.is_empty() {
        return Err(Error::NotFound("окружение в этом файле".into()));
    }
    Ok((names, vars))
}

// ------------------------------------------------------------------ JSON (HashiCorp Vault)

/// Variables from JSON: the output of `vault kv get -format=json` (KV v1 and
/// v2), or a flat object `{"KEY": "value"}`. Numbers and booleans become
/// text, nested objects JSON.
pub fn vars_from_json(text: &str) -> Result<Vec<(String, String)>> {
    let v: Value = serde_json::from_str(text).map_err(|_| Error::Invalid("файл JSON повреждён".into()))?;
    let data = &v["data"];
    let obj = if data["data"].is_object() && data.get("metadata").is_some() {
        &data["data"] // KV v2
    } else if data.is_object() && v.get("request_id").is_some() {
        data // KV v1
    } else {
        &v
    };
    vars_from_object(obj)
}

pub(crate) fn vars_from_object(obj: &Value) -> Result<Vec<(String, String)>> {
    let obj = obj
        .as_object()
        .ok_or_else(|| Error::Invalid("ожидается объект {\"ИМЯ\": \"значение\"}".into()))?;
    let mut out = Vec::new();
    for (k, v) in obj {
        let value = match v {
            Value::String(s) => s.clone(),
            Value::Null => String::new(),
            // numbers, booleans; nested objects and arrays as JSON
            _ => v.to_string(),
        };
        out.push((k.clone(), value));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kv(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn sealed_files() {
        KdfParams::insecure_for_tests();
        let key = new_server_key();
        assert!(key.starts_with("sandiq_") && key.len() == 7 + 52, "{}", key.as_str());
        assert_ne!(key.as_str(), new_server_key().as_str());

        let r = EnvRef::parse("shop/production").unwrap();
        let vars = kv(&[("DB_URL", "postgres://p"), ("URL", "https://shop"), ("MULTI", "a\nb")]);
        let bytes = seal(&r, &vars, &key).unwrap();
        let (names, got) = open_sealed(&bytes, &format!("  {}\n", key.as_str())).unwrap();
        assert_eq!(names, vec!["shop/production"]);
        assert_eq!(got.into_iter().collect::<Vec<_>>(), {
            let mut v = vars.clone();
            v.sort();
            v
        });
        let e = open_sealed(&bytes, &new_server_key()).unwrap_err().to_string();
        assert!(e.contains("ключ не подходит"), "{e}");

        // the key lives in the environment's entry, apart from the variables
        let mut db = Database::with_config(store::new_database_config(KdfParams::insecure_for_tests()));
        set(&mut db, &r, &vars, Mode::Merge).unwrap();
        assert!(server_key(&db, &r).is_none());
        set_server_key(&mut db, &r, &key).unwrap();
        assert_eq!(server_key(&db, &r).unwrap().as_str(), key.as_str());
        assert_eq!(super::vars(&db, &r).unwrap().len(), 3);
        let c = set(&mut db, &r, &kv(&[("A", "1")]), Mode::Replace).unwrap();
        assert_eq!(c.removed.len(), 3);
        assert_eq!(server_key(&db, &r).unwrap().as_str(), key.as_str());
        assert!(set_server_key(&mut db, &EnvRef::parse("x/y").unwrap(), "k").is_err());
    }

    #[test]
    fn refs() {
        let r = EnvRef::parse("myapp/production").unwrap();
        assert_eq!((r.project.as_str(), r.env.as_str()), ("myapp", "production"));
        let r = EnvRef::parse("/clients/acme/staging/").unwrap();
        assert_eq!((r.project.as_str(), r.env.as_str()), ("clients/acme", "staging"));
        assert_eq!(r.to_string(), "clients/acme/staging");
        assert!(EnvRef::parse("myapp").is_err());
        assert!(EnvRef::new("", "prod").is_err());
    }

    #[test]
    fn dotenv_parsing() {
        let text = "\u{feff}# comment\n\
            export A=1\n\
            B = two words  \n\
            C='single $X #not comment'\n\
            D=\"line1\\nline2 \\\"q\\\" \\$HOME\"\r\n\
            E=\"multi\nline\" # comment\n\
            F=abc#def\n\
            G=value # comment\n\
            H=\n\
            URL=https://example.com/?a=1&b=2\n\
            A=override\n\
            I=`back`\n";
        let v = parse_dotenv(text).unwrap();
        assert_eq!(
            v,
            kv(&[
                ("A", "override"),
                ("B", "two words"),
                ("C", "single $X #not comment"),
                ("D", "line1\nline2 \"q\" $HOME"),
                ("E", "multi\nline"),
                ("F", "abc#def"),
                ("G", "value"),
                ("H", ""),
                ("URL", "https://example.com/?a=1&b=2"),
                ("I", "back"),
            ])
        );
        for bad in ["NOEQUALS\n", "1BAD=x\n", "A=\"open\n", "A='x' trailing\n", "my.key=1\n"] {
            let e = parse_dotenv(bad).unwrap_err().to_string();
            assert!(e.contains("строка 1"), "{bad:?}: {e}");
        }
        assert!(parse_dotenv("A=1\n\nB=\"x\ny\"\nC\n").unwrap_err().to_string().contains("строка 5"));
    }

    #[test]
    fn render_round_trips() {
        let vars = kv(&[
            ("PLAIN", "abc-1.2:3@x/y"),
            ("SPACE", "a b $c"),
            ("QUOTE", "it's \"x\""),
            ("MULTI", "-----BEGIN KEY-----\nabc\n-----END KEY-----"),
            ("EMPTY", ""),
        ]);
        let dotenv = render(&vars, Format::Dotenv).unwrap();
        assert!(dotenv.contains("PLAIN=abc-1.2:3@x/y\n"));
        assert!(dotenv.contains("SPACE='a b $c'\n"));
        assert_eq!(parse_dotenv(&dotenv).unwrap(), vars);

        let shell = render(&vars, Format::Shell).unwrap();
        assert!(shell.contains("export QUOTE='it'\\''s \"x\"'\n"));

        let json: Value = serde_json::from_str(&render(&vars, Format::Json).unwrap()).unwrap();
        assert_eq!(json["MULTI"], "-----BEGIN KEY-----\nabc\n-----END KEY-----");

        assert!(render(&vars, Format::Docker).is_err());
        assert_eq!(render(&kv(&[("A", "x y")]), Format::Docker).unwrap(), "A=x y\n");

        let gh = render(&vars, Format::GithubEnv).unwrap();
        assert!(gh.contains("MULTI<<SANDIQ_EOF\n-----BEGIN KEY-----\nabc\n-----END KEY-----\nSANDIQ_EOF\n"));
        let tricky = render(&kv(&[("X", "a\nSANDIQ_EOF")]), Format::GithubEnv).unwrap();
        assert!(tricky.starts_with("X<<SANDIQ_EOF_\n"));
    }

    #[test]
    fn vault_json() {
        let v2 = r#"{"request_id":"r","data":{"data":{"DB_URL":"postgres://x","PORT":5432,"DEBUG":false,"OBJ":{"a":1}},"metadata":{"version":3}}}"#;
        assert_eq!(
            vars_from_json(v2).unwrap(),
            kv(&[("DB_URL", "postgres://x"), ("DEBUG", "false"), ("OBJ", "{\"a\":1}"), ("PORT", "5432")])
        );
        let v1 = r#"{"request_id":"r","lease_duration":0,"data":{"TOKEN":"t"}}"#;
        assert_eq!(vars_from_json(v1).unwrap(), kv(&[("TOKEN", "t")]));
        assert_eq!(vars_from_json(r#"{"A":"1"}"#).unwrap(), kv(&[("A", "1")]));
        assert!(vars_from_json("[1]").is_err());
    }

    #[test]
    fn environments_in_the_database() {
        let mut db = Database::new();
        let prod = EnvRef::parse("myapp/production").unwrap();
        let c = set(&mut db, &prod, &kv(&[("DB_URL", "postgres://a"), ("URL", "https://app"), ("PORT", "80")]), Mode::Merge).unwrap();
        assert!(c.created);
        assert_eq!(c.added.len(), 3);
        let id = find(&db, &prod).unwrap();
        let e = db.entry(id).unwrap();
        assert!(e.get("env:URL").is_some(), "reserved names are prefixed");
        assert!(e.tags.contains(&"env".to_string()));
        assert_eq!(model::group_path(&db, e.parent().id()), vec!["Проекты", "myapp"]);
        assert_eq!(
            vars(&db, &prod).unwrap(),
            kv(&[("DB_URL", "postgres://a"), ("PORT", "80"), ("URL", "https://app")])
        );

        // a field added by hand that is not a variable is kept and not exported
        let mut d = model::read_entry(&db.entry(id).unwrap());
        d.fields.push(CustomField { name: "Комментарий".into(), value: "x".into(), protected: false });
        model::update_entry(&mut db, id, &d).unwrap();

        let c = set(&mut db, &prod, &kv(&[("PORT", "8080"), ("NEW", "1")]), Mode::Merge).unwrap();
        assert_eq!((c.added.clone(), c.changed.clone(), c.removed.len(), c.unchanged), (vec!["NEW".to_string()], vec!["PORT".to_string()], 0, 0));
        assert_eq!(vars(&db, &prod).unwrap().len(), 4);

        let c = set(&mut db, &prod, &kv(&[("PORT", "8080")]), Mode::Replace).unwrap();
        assert_eq!(c.removed, vec!["DB_URL", "NEW", "URL"]);
        assert_eq!(c.unchanged, 1);
        assert_eq!(vars(&db, &prod).unwrap(), kv(&[("PORT", "8080")]));
        assert!(model::read_entry(&db.entry(id).unwrap()).fields.iter().any(|f| f.name == "Комментарий"));

        let same = set(&mut db, &prod, &kv(&[("PORT", "8080")]), Mode::Merge).unwrap();
        assert!(same.is_empty());
        let history = model::history_of(&db, id).unwrap().len();
        assert_eq!(history, 3, "every change but the no-op is in history");

        unset(&mut db, &prod, &["PORT".to_string()]).unwrap();
        assert!(vars(&db, &prod).unwrap().is_empty());
        assert!(unset(&mut db, &prod, &["NOPE".to_string()]).is_err());

        set(&mut db, &EnvRef::parse("clients/acme/dev").unwrap(), &kv(&[("A", "1")]), Mode::Merge).unwrap();
        let all = list(&db);
        assert_eq!(
            all.iter().map(|e| format!("{}/{}:{}", e.project, e.env, e.vars)).collect::<Vec<_>>(),
            vec!["clients/acme/dev:1", "myapp/production:0"]
        );
        assert!(set(&mut db, &prod, &kv(&[("BAD NAME", "1")]), Mode::Merge).is_err());
    }
}
