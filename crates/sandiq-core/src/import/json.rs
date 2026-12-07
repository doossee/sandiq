//! JSON exports: Bitwarden, Proton Pass, Enpass, Keeper, 1Password (1PUX).

use std::collections::HashMap;

use serde_json::Value;

use super::{looks_secret, Notes, Raw, Source};
use crate::error::{Error, Result};

pub(super) fn read(text: &str, notes: &mut Notes) -> Result<(Source, Vec<Raw>)> {
    let v: Value = serde_json::from_str(text).map_err(|_| Error::Invalid("файл JSON повреждён".into()))?;
    if v.get("accounts").is_some() {
        return Ok((Source::OnePassword, onepux(&v, &mut |_| None, notes)));
    }
    if v.get("vaults").is_some_and(Value::is_object) {
        return Ok((Source::ProtonPass, proton(&v, notes)?));
    }
    if v.get("records").is_some_and(Value::is_array) {
        return Ok((Source::Keeper, keeper(&v)));
    }
    if let Some(items) = v.get("items").and_then(Value::as_array) {
        let first = items.first();
        let enpass = first.is_some_and(|i| i.get("template_type").is_some() || i.get("category").is_some_and(Value::is_string));
        if enpass {
            return Ok((Source::Enpass, enpass_items(&v, notes)));
        }
        return Ok((Source::Bitwarden, bitwarden(&v, notes)?));
    }
    if v.get("encrypted").is_some() {
        return Ok((Source::Bitwarden, bitwarden(&v, notes)?));
    }
    Err(Error::Invalid("не удалось понять, из какой программы этот файл JSON".into()))
}

/// A string, number or boolean as text; "" for anything else.
fn s(v: &Value, key: &str) -> String {
    v.get(key).map(text).unwrap_or_default()
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

fn arr<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

fn path(name: &str) -> Vec<String> {
    name.split('/').map(str::trim).filter(|p| !p.is_empty()).map(str::to_string).collect()
}

/// Copies the listed keys of `obj` into custom fields: (key, label, hidden).
fn copy_fields(r: &mut Raw, obj: &Value, table: &[(&str, &str, bool)]) {
    for (key, label, hidden) in table {
        r.field(label, &s(obj, key), *hidden);
    }
}

const CARD: &[(&str, &str, bool)] = &[
    ("cardholderName", "Владелец карты", false),
    ("brand", "Платёжная система", false),
    ("number", "Номер карты", true),
    ("code", "CVV", true),
];

const IDENTITY: &[(&str, &str, bool)] = &[
    ("title", "Обращение", false),
    ("firstName", "Имя", false),
    ("middleName", "Отчество", false),
    ("lastName", "Фамилия", false),
    ("company", "Компания", false),
    ("email", "E-mail", false),
    ("phone", "Телефон", false),
    ("address1", "Адрес", false),
    ("address2", "Адрес (2)", false),
    ("address3", "Адрес (3)", false),
    ("city", "Город", false),
    ("state", "Регион", false),
    ("postalCode", "Индекс", false),
    ("country", "Страна", false),
    ("ssn", "Номер соцстрахования", true),
    ("passportNumber", "Номер паспорта", true),
    ("licenseNumber", "Номер водительского удостоверения", true),
];

// ------------------------------------------------------------------ Bitwarden

fn bitwarden(v: &Value, notes: &mut Notes) -> Result<Vec<Raw>> {
    if v.get("encrypted").and_then(Value::as_bool) == Some(true) || v.get("passwordProtected").and_then(Value::as_bool) == Some(true) {
        return Err(Error::Invalid(
            "файл Bitwarden зашифрован. Выгрузите заново: «Инструменты → Экспорт хранилища», формат «.json» (без «зашифрованного»)".into(),
        ));
    }
    let names = |key: &str| -> HashMap<String, String> {
        arr(v, key).iter().map(|f| (s(f, "id"), s(f, "name"))).collect()
    };
    let folders = names("folders");
    let collections = names("collections");
    let mut out = Vec::new();
    for item in arr(v, "items") {
        if item.get("deletedDate").is_some_and(|d| !d.is_null()) {
            notes.trashed += 1;
            continue;
        }
        let mut r = Raw {
            title: s(item, "name"),
            notes: s(item, "notes"),
            ..Raw::default()
        };
        if let Some(name) = item.get("folderId").and_then(Value::as_str).and_then(|id| folders.get(id)) {
            r.group = path(name);
        } else if let Some(name) = arr(item, "collectionIds")
            .first()
            .and_then(Value::as_str)
            .and_then(|id| collections.get(id))
        {
            r.group = path(name);
        }
        match item.get("type").and_then(Value::as_i64) {
            Some(1) => {
                let login = &item["login"];
                r.username = s(login, "username");
                r.password = s(login, "password");
                r.otp.push(s(login, "totp"));
                r.urls.extend(arr(login, "uris").iter().map(|u| s(u, "uri")));
                r.passkey = !arr(login, "fido2Credentials").is_empty();
            }
            Some(3) => {
                let card = &item["card"];
                copy_fields(&mut r, card, CARD);
                let (m, y) = (s(card, "expMonth"), s(card, "expYear"));
                if !m.is_empty() || !y.is_empty() {
                    r.field("Срок действия", &format!("{m:0>2}/{y}"), false);
                }
            }
            Some(4) => {
                let id = &item["identity"];
                r.username = s(id, "username");
                copy_fields(&mut r, id, IDENTITY);
            }
            Some(5) => {
                let key = &item["sshKey"];
                r.field("Закрытый ключ", &s(key, "privateKey"), true);
                r.field("Открытый ключ", &s(key, "publicKey"), false);
                r.field("Отпечаток", &s(key, "keyFingerprint"), false);
            }
            _ => {}
        }
        for f in arr(item, "fields") {
            // 0 text, 1 hidden, 2 checkbox, 3 linked to another field (no value of its own)
            match f.get("type").and_then(Value::as_i64) {
                Some(3) => {}
                t => r.field(&s(f, "name"), &s(f, "value"), t == Some(1)),
            }
        }
        out.push(r);
    }
    Ok(out)
}

// ------------------------------------------------------------------ Proton Pass

fn proton(v: &Value, notes: &mut Notes) -> Result<Vec<Raw>> {
    if v.get("encrypted").and_then(Value::as_bool) == Some(true) {
        return Err(Error::Invalid("экспорт Proton Pass зашифрован PGP — выгрузите его без шифрования".into()));
    }
    let vaults = v["vaults"].as_object().expect("checked by the caller");
    let several = vaults.len() > 1;
    let mut out = Vec::new();
    for vault in vaults.values() {
        let vault_name = s(vault, "name");
        for item in arr(vault, "items") {
            // 1 active, 2 trashed
            if item.get("state").and_then(Value::as_i64) == Some(2) {
                notes.trashed += 1;
                continue;
            }
            let data = &item["data"];
            let meta = &data["metadata"];
            let content = &data["content"];
            let mut r = Raw {
                title: s(meta, "name"),
                notes: s(meta, "note"),
                ..Raw::default()
            };
            if several && !vault_name.is_empty() {
                r.group = vec![vault_name.clone()];
            }
            let mut handled: &[&str] = &[];
            match s(data, "type").as_str() {
                "login" => {
                    r.username = s(content, "itemUsername");
                    if r.username.is_empty() {
                        r.username = s(content, "username");
                    }
                    r.email = s(content, "itemEmail");
                    r.password = s(content, "password");
                    r.urls.extend(arr(content, "urls").iter().map(text));
                    r.otp.push(s(content, "totpUri"));
                    r.passkey = !arr(content, "passkeys").is_empty();
                    handled = &["itemUsername", "username", "itemEmail", "password", "urls", "totpUri", "passkeys"];
                }
                "alias" => r.username = s(item, "aliasEmail"),
                "creditCard" => {
                    copy_fields(
                        &mut r,
                        content,
                        &[
                            ("cardholderName", "Владелец карты", false),
                            ("number", "Номер карты", true),
                            ("verificationNumber", "CVV", true),
                            ("expirationDate", "Срок действия", false),
                            ("pin", "PIN", true),
                        ],
                    );
                    handled = &["cardholderName", "number", "verificationNumber", "expirationDate", "pin", "cardType"];
                }
                "wifi" => {
                    r.password = s(content, "password");
                    r.field("Сеть (SSID)", &s(content, "ssid"), false);
                    handled = &["password", "ssid", "security"];
                }
                "sshKey" => {
                    r.field("Закрытый ключ", &s(content, "privateKey"), true);
                    r.field("Открытый ключ", &s(content, "publicKey"), false);
                    handled = &["privateKey", "publicKey"];
                }
                _ => {}
            }
            // identity and newer kinds: every other text value of the content
            if let Some(obj) = content.as_object() {
                for (k, val) in obj {
                    if handled.contains(&k.as_str()) {
                        continue;
                    }
                    match val {
                        Value::String(t) => r.field(k, t, looks_secret(k)),
                        Value::Array(fields) => proton_fields(&mut r, fields),
                        _ => {}
                    }
                }
            }
            proton_fields(&mut r, arr(data, "extraFields"));
            for section in arr(content, "sections") {
                proton_fields(&mut r, arr(section, "sectionFields"));
            }
            out.push(r);
        }
    }
    Ok(out)
}

fn proton_fields(r: &mut Raw, fields: &[Value]) {
    for f in fields {
        let name = s(f, "fieldName");
        let data = &f["data"];
        match s(f, "type").as_str() {
            "totp" => r.otp.push(s(data, "totpUri")),
            "hidden" => r.field(&name, &s(data, "content"), true),
            _ => r.field(&name, &s(data, "content"), false),
        }
    }
}

// ------------------------------------------------------------------ Enpass

fn enpass_items(v: &Value, notes: &mut Notes) -> Vec<Raw> {
    let folders: HashMap<String, (String, String)> = arr(v, "folders")
        .iter()
        .map(|f| (s(f, "uuid"), (s(f, "title"), s(f, "parent_uuid"))))
        .collect();
    let folder_path = |uuid: &str| -> Vec<String> {
        let mut path = Vec::new();
        let mut cur = uuid.to_string();
        while let Some((title, parent)) = folders.get(&cur) {
            if path.len() > 32 {
                break;
            }
            path.insert(0, title.clone());
            cur = parent.clone();
        }
        path
    };
    let mut out = Vec::new();
    for item in arr(v, "items") {
        if item.get("trashed").and_then(Value::as_i64) == Some(1) {
            notes.trashed += 1;
            continue;
        }
        let mut r = Raw {
            title: s(item, "title"),
            notes: s(item, "note"),
            ..Raw::default()
        };
        if let Some(f) = arr(item, "folders").first().and_then(Value::as_str) {
            r.group = folder_path(f);
        }
        if item.get("archived").and_then(Value::as_i64) == Some(1) {
            r.group.push("Архив".into());
        }
        for f in arr(item, "fields") {
            if f.get("deleted").and_then(Value::as_i64) == Some(1) {
                continue;
            }
            let value = s(f, "value");
            if value.trim().is_empty() {
                continue;
            }
            let kind = s(f, "type");
            let label = s(f, "label");
            let hidden = f.get("sensitive").and_then(Value::as_i64) == Some(1);
            match kind.as_str() {
                "username" if r.username.is_empty() => r.username = value,
                "email" if r.email.is_empty() => r.email = value,
                "password" if r.password.is_empty() => r.password = value,
                "url" => r.urls.push(value),
                "totp" => r.otp.push(value),
                "section" => {}
                k if k.starts_with('.') => {}
                _ => r.field(if label.is_empty() { &kind } else { &label }, &value, hidden || kind == "password"),
            }
        }
        notes.attachments_skipped += arr(item, "attachments").len();
        out.push(r);
    }
    out
}

// ------------------------------------------------------------------ Keeper

fn keeper(v: &Value) -> Vec<Raw> {
    let mut out = Vec::new();
    for rec in arr(v, "records") {
        let mut r = Raw {
            title: s(rec, "title"),
            username: s(rec, "login"),
            password: s(rec, "password"),
            notes: s(rec, "notes"),
            ..Raw::default()
        };
        r.urls.push(s(rec, "login_url"));
        if let Some(f) = arr(rec, "folders").first() {
            let shared = s(f, "shared_folder");
            let folder = s(f, "folder");
            let mut p: Vec<String> = Vec::new();
            for part in [shared, folder] {
                p.extend(part.split(['\\', '/']).map(str::trim).filter(|x| !x.is_empty()).map(str::to_string));
            }
            r.group = p;
        }
        if let Some(custom) = rec.get("custom_fields").and_then(Value::as_object) {
            for (key, val) in custom {
                let (kind, name) = keeper_name(key);
                if kind == "oneTimeCode" {
                    r.otp.push(text(val));
                    continue;
                }
                let hidden = matches!(kind.as_str(), "secret" | "pinCode" | "password") || looks_secret(&name);
                match val {
                    Value::Object(o) => {
                        for (k, x) in o {
                            r.field(&format!("{name} {k}"), &text(x), hidden || looks_secret(k));
                        }
                    }
                    Value::Array(a) => {
                        let joined: Vec<String> = a.iter().map(text).filter(|t| !t.is_empty()).collect();
                        r.field(&name, &joined.join(", "), hidden);
                    }
                    x => r.field(&name, &text(x), hidden),
                }
            }
        }
        out.push(r);
    }
    out
}

/// "$text:Security question::1" → ("text", "Security question"); "Plain" → ("", "Plain").
fn keeper_name(key: &str) -> (String, String) {
    let key = key.split("::").next().unwrap_or(key);
    match key.strip_prefix('$') {
        Some(rest) => match rest.split_once(':') {
            Some((kind, label)) => (kind.to_string(), label.to_string()),
            None => (rest.to_string(), rest.to_string()),
        },
        None => (String::new(), key.to_string()),
    }
}

// ------------------------------------------------------------------ 1Password (1PUX)

/// `export.data` of a `.1pux` archive. `file` returns a document by its id.
pub(super) fn onepux(v: &Value, file: &mut dyn FnMut(&str) -> Option<Vec<u8>>, notes: &mut Notes) -> Vec<Raw> {
    let vault_count: usize = arr(v, "accounts").iter().map(|a| arr(a, "vaults").len()).sum();
    let mut out = Vec::new();
    for account in arr(v, "accounts") {
        for vault in arr(account, "vaults") {
            let vault_name = s(&vault["attrs"], "name");
            for item in arr(vault, "items") {
                let state = s(item, "state");
                if state == "deleted" || state == "trashed" {
                    notes.trashed += 1;
                    continue;
                }
                let ov = &item["overview"];
                let d = &item["details"];
                let mut r = Raw {
                    title: s(ov, "title"),
                    notes: s(d, "notesPlain"),
                    password: s(d, "password"),
                    ..Raw::default()
                };
                if vault_count > 1 && !vault_name.is_empty() {
                    r.group.push(vault_name.clone());
                }
                if state == "archived" {
                    r.group.push("Архив".into());
                }
                r.urls.push(s(ov, "url"));
                r.urls.extend(arr(ov, "urls").iter().map(|u| s(u, "url")));
                r.tags.extend(arr(ov, "tags").iter().map(text));
                for lf in arr(d, "loginFields") {
                    match s(lf, "designation").as_str() {
                        "username" if r.username.is_empty() => r.username = s(lf, "value"),
                        "password" if r.password.is_empty() => r.password = s(lf, "value"),
                        _ => {}
                    }
                }
                for section in arr(d, "sections") {
                    for f in arr(section, "fields") {
                        onepux_field(&mut r, f, file, notes);
                    }
                }
                if let Some(doc) = d.get("documentAttributes") {
                    attach(&mut r, &s(doc, "documentId"), &s(doc, "fileName"), file, notes);
                }
                if d.get("passkey").is_some_and(|p| !p.is_null()) {
                    r.passkey = true;
                }
                out.push(r);
            }
        }
    }
    out
}

fn attach(r: &mut Raw, id: &str, name: &str, file: &mut dyn FnMut(&str) -> Option<Vec<u8>>, notes: &mut Notes) {
    if id.is_empty() {
        return;
    }
    match file(id) {
        Some(bytes) => r.attachments.push((name.to_string(), bytes)),
        None => notes.attachments_skipped += 1,
    }
}

fn onepux_field(r: &mut Raw, f: &Value, file: &mut dyn FnMut(&str) -> Option<Vec<u8>>, notes: &mut Notes) {
    let id = s(f, "id");
    let title = s(f, "title");
    let name = if title.is_empty() { id.clone() } else { title };
    let lname = name.to_lowercase();
    let Some((kind, val)) = f.get("value").and_then(Value::as_object).and_then(|o| o.iter().next()) else {
        return;
    };
    let is = |names: &[&str]| names.contains(&id.as_str()) || names.contains(&lname.as_str());
    match kind.as_str() {
        "totp" => r.otp.push(text(val)),
        "concealed" if r.password.is_empty() && is(&["password", "пароль"]) => r.password = text(val),
        "concealed" | "creditCardNumber" => r.field(&name, &text(val), true),
        "string" if r.username.is_empty() && is(&["username", "имя пользователя"]) => r.username = text(val),
        "url" if is(&["url", "website", "веб-сайт"]) => r.urls.push(text(val)),
        "email" => {
            let addr = match val {
                Value::Object(_) => s(val, "email_address"),
                x => text(x),
            };
            r.field(if name.is_empty() { "E-mail" } else { &name }, &addr, false);
        }
        "date" => {
            if let Some(d) = val.as_i64().and_then(|t| chrono::DateTime::from_timestamp(t, 0)) {
                r.field(&name, &d.format("%Y-%m-%d").to_string(), false);
            }
        }
        "monthYear" => {
            if let Some(n) = val.as_i64() {
                r.field(&name, &format!("{:02}/{}", n % 100, n / 100), false);
            }
        }
        "address" => {
            let parts: Vec<String> = ["street", "city", "state", "zip", "country"]
                .iter()
                .map(|k| s(val, k))
                .filter(|p| !p.trim().is_empty())
                .collect();
            r.field(&name, &parts.join(", "), false);
        }
        "sshKey" => {
            r.field(if name.is_empty() { "Закрытый ключ" } else { &name }, &s(val, "privateKey"), true);
            r.field("Открытый ключ", &s(&val["metadata"], "publicKey"), false);
        }
        "file" => attach(r, &s(val, "documentId"), &s(val, "fileName"), file, notes),
        "reference" => {}
        _ => {
            let t = text(val);
            r.field(&name, &t, looks_secret(&name));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Item, Notes};
    use super::*;

    fn import(text: &str) -> (Source, Vec<Item>, Notes) {
        let mut notes = Notes::default();
        let (source, raws) = read(text, &mut notes).unwrap();
        let items = raws.into_iter().filter_map(|r| r.finish(&mut notes)).collect();
        (source, items, notes)
    }

    fn field<'a>(item: &'a Item, name: &str) -> &'a crate::model::CustomField {
        item.data.fields.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("no field {name}"))
    }

    #[test]
    fn bitwarden_json() {
        let (s, items, notes) = import(
            r#"{"encrypted":false,
                "folders":[{"id":"f1","name":"Work/Dev"}],
                "items":[
                  {"id":"1","folderId":"f1","type":1,"name":"GitHub","notes":"n",
                   "fields":[{"name":"PIN","value":"1234","type":1},{"name":"Linked","value":null,"type":3},{"name":"Remember","value":"true","type":2}],
                   "login":{"uris":[{"match":null,"uri":"https://github.com"}],"username":"octo","password":"pw","totp":"otpauth://totp/GitHub?secret=JBSWY3DPEHPK3PXP",
                            "fido2Credentials":[{"credentialId":"x"}]}},
                  {"id":"2","folderId":null,"type":2,"name":"Wi-Fi","notes":"SSID home","secureNote":{"type":0}},
                  {"id":"3","type":3,"name":"Visa","card":{"cardholderName":"Me","brand":"Visa","number":"4111","expMonth":"7","expYear":"2030","code":"123"}},
                  {"id":"4","type":4,"name":"Я","identity":{"firstName":"Иван","lastName":"Петров","passportNumber":"12 34","username":"ivan"}},
                  {"id":"5","type":5,"name":"Server","sshKey":{"privateKey":"-----BEGIN OPENSSH PRIVATE KEY-----","publicKey":"ssh-ed25519 AAA","keyFingerprint":"SHA256:x"}},
                  {"id":"6","type":1,"name":"Old","deletedDate":"2024-01-01T00:00:00Z","login":{"username":"x","password":"y"}}
                ]}"#,
        );
        assert_eq!(s, Source::Bitwarden);
        assert_eq!(items.len(), 5);
        assert_eq!(notes.trashed, 1);
        assert_eq!(notes.passkeys, 1);
        let gh = &items[0];
        assert_eq!(gh.group, vec!["Work", "Dev"]);
        assert_eq!((gh.data.username.as_str(), gh.data.password.as_str()), ("octo", "pw"));
        assert!(field(gh, "PIN").protected);
        assert_eq!(field(gh, "Remember").value, "true");
        assert_eq!(gh.data.fields.len(), 2);
        assert!(gh.data.otp.contains("JBSWY3DPEHPK3PXP"));
        assert_eq!(items[1].data.notes, "SSID home");
        assert_eq!(field(&items[2], "Срок действия").value, "07/2030");
        assert!(field(&items[2], "CVV").protected);
        assert_eq!(items[3].data.username, "ivan");
        assert!(field(&items[3], "Номер паспорта").protected);
        assert!(field(&items[4], "Закрытый ключ").protected);
    }

    #[test]
    fn bitwarden_encrypted_is_refused() {
        let mut notes = Notes::default();
        let err = read(r#"{"encrypted":true,"encKeyValidation_DO_NOT_EDIT":"2.x","data":"2.y"}"#, &mut notes).unwrap_err();
        assert!(err.to_string().contains("зашифрован"));
        let err = read(r#"{"encrypted":true,"passwordProtected":true,"salt":"x","data":"y"}"#, &mut notes).unwrap_err();
        assert!(err.to_string().contains("зашифрован"));
    }

    #[test]
    fn proton_json() {
        let (s, items, notes) = import(
            r#"{"version":"1.20","userId":"u","encrypted":false,"vaults":{
                "a":{"name":"Personal","items":[
                  {"itemId":"1","state":1,"data":{"metadata":{"name":"GitHub","note":"n"},"type":"login",
                    "extraFields":[{"fieldName":"PIN","type":"hidden","data":{"content":"1234"}},{"fieldName":"Backup","type":"totp","data":{"totpUri":"otpauth://totp/x?secret=GEZDGNBVGY3TQOJQ"}}],
                    "content":{"itemEmail":"me@x.com","itemUsername":"","password":"pw","urls":["https://github.com"],"totpUri":"otpauth://totp/GitHub?secret=JBSWY3DPEHPK3PXP","passkeys":[]}}},
                  {"itemId":"2","state":2,"data":{"metadata":{"name":"Trashed"},"type":"login","content":{"password":"x"}}}
                ]},
                "b":{"name":"Work","items":[
                  {"itemId":"3","state":1,"data":{"metadata":{"name":"Card"},"type":"creditCard","extraFields":[],
                    "content":{"cardholderName":"Me","cardType":0,"number":"4111","verificationNumber":"123","expirationDate":"2030-07","pin":""}}},
                  {"itemId":"4","state":1,"data":{"metadata":{"name":"Me"},"type":"identity","extraFields":[],
                    "content":{"fullName":"Ivan","email":"i@x.com","extraPersonalDetails":[{"fieldName":"Nick","type":"text","data":{"content":"iv"}}]}}}
                ]}}}"#,
        );
        assert_eq!(s, Source::ProtonPass);
        assert_eq!(items.len(), 3);
        assert_eq!(notes.trashed, 1);
        let gh = &items[0];
        assert_eq!(gh.group, vec!["Personal"]);
        assert_eq!(gh.data.username, "me@x.com");
        assert!(gh.data.otp.contains("JBSWY3DPEHPK3PXP"));
        assert!(field(gh, "PIN").protected);
        assert!(field(gh, "Код 2FA").protected, "a second 2FA secret is kept as a field");
        assert!(field(&items[1], "Номер карты").protected);
        assert_eq!(field(&items[2], "fullName").value, "Ivan");
        assert_eq!(field(&items[2], "Nick").value, "iv");
    }

    #[test]
    fn enpass_json() {
        let (s, items, notes) = import(
            r#"{"folders":[{"uuid":"p","title":"Work","parent_uuid":""},{"uuid":"c","title":"Dev","parent_uuid":"p"}],
                "items":[
                  {"uuid":"1","title":"GitHub","category":"login","template_type":"login.default","note":"n","folders":["c"],"archived":0,"trashed":0,
                   "fields":[
                     {"label":"Username","type":"username","value":"octo","sensitive":0,"deleted":0},
                     {"label":"E-mail","type":"email","value":"o@x.com","sensitive":0,"deleted":0},
                     {"label":"Password","type":"password","value":"pw","sensitive":1,"deleted":0},
                     {"label":"Website","type":"url","value":"https://github.com","sensitive":0,"deleted":0},
                     {"label":"One-time code","type":"totp","value":"JBSWY3DPEHPK3PXP","sensitive":1,"deleted":0},
                     {"label":"Security","type":"section","value":"","sensitive":0,"deleted":0},
                     {"label":"PIN","type":"pin","value":"1234","sensitive":1,"deleted":0},
                     {"label":"Old","type":"text","value":"gone","sensitive":0,"deleted":1}],
                   "attachments":[{"name":"a.pdf"}]},
                  {"uuid":"2","title":"Old","category":"login","fields":[],"trashed":1}
                ]}"#,
        );
        assert_eq!(s, Source::Enpass);
        assert_eq!(items.len(), 1);
        let gh = &items[0];
        assert_eq!(gh.group, vec!["Work", "Dev"]);
        assert_eq!(gh.data.username, "octo");
        assert_eq!(field(gh, "E-mail").value, "o@x.com");
        assert!(field(gh, "PIN").protected);
        assert!(gh.data.otp.contains("JBSWY3DPEHPK3PXP"));
        assert_eq!((notes.trashed, notes.attachments_skipped), (1, 1));
    }

    #[test]
    fn keeper_json() {
        let (s, items, _) = import(
            r#"{"shared_folders":[],"records":[
                {"uid":"1","title":"GitHub","login":"octo","password":"pw","login_url":"https://github.com","notes":"n","$type":"login",
                 "custom_fields":{"$oneTimeCode::1":"otpauth://totp/GitHub?secret=JBSWY3DPEHPK3PXP","$text:Security question::1":"cat","$pinCode::1":"1234",
                                  "$name::1":{"first":"Ivan","last":"P"}},
                 "folders":[{"shared_folder":"Team","folder":"Dev\\Tools"}]}]}"#,
        );
        assert_eq!(s, Source::Keeper);
        let gh = &items[0];
        assert_eq!(gh.group, vec!["Team", "Dev", "Tools"]);
        assert!(gh.data.otp.contains("JBSWY3DPEHPK3PXP"));
        assert_eq!(field(gh, "Security question").value, "cat");
        assert!(field(gh, "pinCode").protected);
        assert_eq!(field(gh, "name first").value, "Ivan");
    }

    #[test]
    fn onepassword_1pux() {
        let data: Value = serde_json::from_str(
            r#"{"accounts":[{"attrs":{"name":"Me"},"vaults":[
                {"attrs":{"name":"Personal"},"items":[
                  {"uuid":"1","state":"active","categoryUuid":"001",
                   "overview":{"title":"GitHub","url":"https://github.com","urls":[{"label":"","url":"https://gist.github.com"}],"tags":["dev"]},
                   "details":{"loginFields":[{"value":"octo","name":"username","fieldType":"T","designation":"username"},
                                             {"value":"pw","name":"password","fieldType":"P","designation":"password"}],
                              "notesPlain":"n",
                              "sections":[{"title":"","fields":[
                                {"title":"one-time password","id":"TOTP_1","value":{"totp":"otpauth://totp/GitHub?secret=JBSWY3DPEHPK3PXP"}},
                                {"title":"PIN","id":"p","value":{"concealed":"1234"}},
                                {"title":"expires","id":"e","value":{"monthYear":203007}},
                                {"title":"backup","id":"f","value":{"file":{"fileName":"codes.txt","documentId":"doc1","decryptedSize":5}}}]}]}},
                  {"uuid":"2","state":"archived","categoryUuid":"102","overview":{"title":"DB"},
                   "details":{"sections":[{"title":"","fields":[
                     {"title":"server","id":"hostname","value":{"string":"db.local"}},
                     {"title":"username","id":"username","value":{"string":"admin"}},
                     {"title":"password","id":"password","value":{"concealed":"dbpw"}}]}]}}
                ]},
                {"attrs":{"name":"Shared"},"items":[]}
              ]}]}"#,
        )
        .unwrap();
        let mut notes = Notes::default();
        let mut files = |id: &str| (id == "doc1").then(|| b"12345".to_vec());
        let raws = onepux(&data, &mut files, &mut notes);
        let items: Vec<Item> = raws.into_iter().filter_map(|r| r.finish(&mut notes)).collect();
        let gh = &items[0];
        assert_eq!(gh.group, vec!["Personal"]);
        assert_eq!(gh.data.urls, vec!["https://github.com", "https://gist.github.com"]);
        assert_eq!(gh.data.tags, vec!["dev"]);
        assert!(gh.data.otp.contains("JBSWY3DPEHPK3PXP"));
        assert!(field(gh, "PIN").protected);
        assert_eq!(field(gh, "expires").value, "07/2030");
        assert_eq!(gh.attachments, vec![("codes.txt".to_string(), b"12345".to_vec())]);
        let db = &items[1];
        assert_eq!(db.group, vec!["Personal", "Архив"]);
        assert_eq!((db.data.username.as_str(), db.data.password.as_str()), ("admin", "dbpw"));
        assert_eq!(field(db, "server").value, "db.local");
    }

    #[test]
    fn unknown_json_is_refused() {
        let mut notes = Notes::default();
        assert!(read(r#"{"hello":"world"}"#, &mut notes).is_err());
        assert!(read(r#"{"#, &mut notes).is_err());
    }
}
