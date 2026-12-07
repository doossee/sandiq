//! CSV exports: browsers and password managers, recognised by their columns.

use std::collections::HashSet;

use super::{looks_secret, Notes, Raw, Source};
use crate::error::{Error, Result};

/// Splits CSV text into rows (RFC 4180, leniently: `,`, `;` or tab, quoted
/// fields with line breaks and `""`, CRLF or LF). Blank lines are dropped.
pub(super) fn rows(text: &str) -> Vec<Vec<String>> {
    let delim = delimiter(text);
    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut quoted = false; // inside quotes
    let mut was_quoted = false; // this field started with a quote
    let mut chars = text.chars().peekable();
    let end_row = |row: &mut Vec<String>, rows: &mut Vec<Vec<String>>| {
        let r = std::mem::take(row);
        if !(r.len() == 1 && r[0].is_empty()) {
            rows.push(r);
        }
    };
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    field.push('"');
                    chars.next();
                }
                '"' => quoted = false,
                '\r' if chars.peek() == Some(&'\n') => {}
                _ => field.push(c),
            }
            continue;
        }
        match c {
            '"' if field.is_empty() && !was_quoted => {
                quoted = true;
                was_quoted = true;
            }
            '\u{feff}' if rows.is_empty() && row.is_empty() && field.is_empty() => {}
            c if c == delim => {
                row.push(std::mem::take(&mut field));
                was_quoted = false;
            }
            '\r' | '\n' => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut field));
                was_quoted = false;
                end_row(&mut row, &mut rows);
            }
            _ => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() || was_quoted {
        row.push(field);
        end_row(&mut row, &mut rows);
    }
    rows
}

/// `,` unless the header line has more `;` (Excel in many locales) or tabs.
fn delimiter(text: &str) -> char {
    let header = text.lines().next().unwrap_or("");
    let count = |d: char| {
        let mut n = 0;
        let mut q = false;
        for c in header.chars() {
            if c == '"' {
                q = !q;
            } else if c == d && !q {
                n += 1;
            }
        }
        n
    };
    let (comma, semi, tab) = (count(','), count(';'), count('\t'));
    if tab > comma && tab >= semi {
        '\t'
    } else if semi > comma {
        ';'
    } else {
        ','
    }
}

/// "Login_URI" → "loginuri", "E-mail" → "email", "Имя пользователя" → "имяпользователя".
fn norm(h: &str) -> String {
    h.trim().chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Title,
    Url,
    Username,
    Email,
    Password,
    Notes,
    Otp,
    Group,
    Vault,
    Tags,
    Type,
    /// Bitwarden: custom fields as "name: value" lines
    Fields,
    Archived,
    Ignore,
    /// anything else: kept as a custom field
    Field,
}

fn role(h: &str) -> Role {
    match h {
        "title" | "name" | "itemname" | "accountname" | "entry" | "entryname" | "название" | "имя" | "наименование"
        | "заголовок" => Role::Title,
        "url" | "uri" | "urls" | "loginuri" | "loginurl" | "website" | "websiteaddress" | "web" | "site" | "link"
        | "additionalurls" | "сайт" | "адрес" | "адрессайта" | "ссылка" | "вебсайт" => Role::Url,
        "username" | "user" | "login" | "loginname" | "loginusername" | "userid" | "логин" | "пользователь"
        | "имяпользователя" => Role::Username,
        "email" | "emailaddress" | "mail" | "почта" | "электроннаяпочта" => Role::Email,
        "password" | "pass" | "pwd" | "passwd" | "loginpassword" | "пароль" => Role::Password,
        "notes" | "note" | "comment" | "comments" | "extra" | "description" | "заметки" | "заметка" | "примечание"
        | "примечания" | "комментарий" | "описание" => Role::Notes,
        "otpauth" | "totp" | "otp" | "otpsecret" | "otpurl" | "logintotp" | "2fa" | "mfa" | "onetimepassword"
        | "onetimecode" | "authenticator" | "authenticatorkey" | "totpsecret" | "twofactorsecret" => Role::Otp,
        "group" | "folder" | "grouping" | "category" | "path" | "folderpath" | "collections" | "collection" | "папка"
        | "группа" | "категория" => Role::Group,
        "vault" => Role::Vault,
        "tags" | "tag" | "labels" | "label" | "метки" | "теги" => Role::Tags,
        "type" => Role::Type,
        "fields" | "customfields" => Role::Fields,
        "archived" => Role::Archived,
        "favorite" | "favourite" | "fav" | "reprompt" | "httprealm" | "formactionorigin" | "guid" | "timecreated"
        | "timelastused" | "timepasswordchanged" | "icon" | "lastmodified" | "created" | "createtime"
        | "modifytime" | "createdat" | "updatedat" | "modifiedat" | "lastused" | "matchurl" | "rffieldsv2" | "id"
        | "uuid" | "passwordhistory" | "pinned" => Role::Ignore,
        _ => Role::Field,
    }
}

fn detect(h: &HashSet<String>) -> Source {
    let has = |names: &[&str]| names.iter().all(|n| h.contains(*n));
    if has(&["httprealm", "formactionorigin"]) {
        Source::Firefox
    } else if has(&["loginuri", "loginusername", "loginpassword"]) {
        Source::Bitwarden
    } else if has(&["grouping", "extra", "name", "url"]) {
        Source::LastPass
    } else if has(&["username2", "title"]) || has(&["otpsecret", "category", "title"]) || has(&["otpurl", "category", "title"]) {
        Source::Dashlane
    } else if has(&["vault", "email", "totp", "type", "name"]) {
        Source::ProtonPass
    } else if has(&["matchurl", "pwd"]) {
        Source::RoboForm
    } else if has(&["cardholdername", "cardnumber"]) {
        Source::NordPass
    } else if has(&["group", "title", "username", "password", "url", "notes"]) {
        Source::KeePassXc
    } else if has(&["otpauth", "archived", "tags"]) {
        Source::OnePassword
    } else if has(&["title", "url", "username", "password", "otpauth"]) {
        Source::Apple
    } else if has(&["name", "url", "username", "password"]) && h.len() <= 5 {
        Source::Browser
    } else {
        Source::Csv
    }
}

pub(super) fn read(text: &str, notes: &mut Notes) -> Result<(Source, Vec<Raw>)> {
    let rows = rows(text);
    let Some((header, body)) = rows.split_first() else {
        return Err(Error::Invalid("файл пустой".into()));
    };
    let normalized: Vec<String> = header.iter().map(|h| norm(h)).collect();
    let set: HashSet<String> = normalized.iter().cloned().collect();
    let source = detect(&set);

    // the first column of a role wins; later ones become custom fields
    // (several address and 2FA columns are all kept)
    let mut roles: Vec<Role> = Vec::new();
    for n in &normalized {
        let r = role(n);
        let r = match r {
            Role::Url | Role::Otp | Role::Ignore | Role::Field => r,
            _ if roles.contains(&r) => Role::Field,
            _ => r,
        };
        roles.push(r);
    }
    let known = roles
        .iter()
        .any(|r| matches!(r, Role::Password | Role::Username | Role::Url | Role::Notes | Role::Otp));
    if !known {
        return Err(Error::Invalid(
            "в первой строке файла нет понятных столбцов (например, url, username, password)".into(),
        ));
    }

    let vaults: HashSet<&str> = match roles.iter().position(|r| *r == Role::Vault) {
        Some(i) => body
            .iter()
            .filter_map(|row| row.get(i).map(|v| v.trim()))
            .filter(|v| !v.is_empty())
            .collect(),
        None => HashSet::new(),
    };

    let mut out = Vec::new();
    for row in body {
        if row.iter().all(|f| f.trim().is_empty()) {
            continue;
        }
        let mut r = Raw::default();
        let mut kind = String::new();
        let mut vault = String::new();
        let mut archived = false;
        for (i, role) in roles.iter().enumerate() {
            let Some(v) = row.get(i) else { break };
            if v.trim().is_empty() {
                continue;
            }
            match role {
                Role::Title => r.title = v.clone(),
                Role::Url => r.urls.extend(split_urls(v)),
                Role::Username => r.username = v.clone(),
                Role::Email => r.email = v.clone(),
                Role::Password => r.password = v.clone(),
                Role::Notes => r.notes = v.clone(),
                Role::Otp => r.otp.push(v.clone()),
                Role::Group => r.group = split_group(v, source),
                Role::Vault => vault = v.trim().to_string(),
                Role::Tags => r.tags.extend(v.split([',', ';']).map(|t| t.trim().to_string())),
                Role::Type => kind = v.trim().to_lowercase(),
                Role::Fields => bitwarden_fields(&mut r, v),
                Role::Archived => archived = matches!(v.trim().to_lowercase().as_str(), "true" | "1" | "yes" | "да"),
                Role::Ignore => {}
                Role::Field => {
                    let name = header[i].trim().trim_start_matches('\u{feff}');
                    if !name.is_empty() {
                        r.field(name, v, looks_secret(name));
                    }
                }
            }
        }
        match source {
            Source::Firefox if r.urls.iter().any(|u| u.starts_with("chrome://")) => continue,
            Source::NordPass if kind == "folder" => continue,
            Source::KeePassXc => {
                // KeePassXC writes the root group first ("Root/Work"); skip its recycle bin
                if !r.group.is_empty() {
                    r.group.remove(0);
                }
                if r.group.first().is_some_and(|g| g == "Recycle Bin" || g == "Корзина") {
                    notes.trashed += 1;
                    continue;
                }
            }
            _ => {}
        }
        if vaults.len() > 1 && !vault.is_empty() {
            r.group.insert(0, vault);
        }
        if archived {
            r.group.push("Архив".into());
        }
        out.push(r);
    }
    Ok((source, out))
}

/// One address, or several separated by commas or line breaks (Bitwarden) —
/// split only when every part looks like an address.
fn split_urls(v: &str) -> Vec<String> {
    let parts: Vec<&str> = v.split([',', '\n']).map(str::trim).filter(|p| !p.is_empty()).collect();
    let looks_like_url = |p: &str| !p.contains(' ') && (p.contains("://") || p.contains('.'));
    if parts.len() > 1 && parts.iter().all(|p| looks_like_url(p)) {
        parts.into_iter().map(str::to_string).collect()
    } else {
        vec![v.trim().to_string()]
    }
}

/// "Work/Servers" (LastPass and Keeper: "Work\Servers").
fn split_group(v: &str, source: Source) -> Vec<String> {
    let sep: &[char] = if source == Source::LastPass { &['\\', '/'] } else { &['/'] };
    v.split(sep).map(str::trim).filter(|p| !p.is_empty()).map(str::to_string).collect()
}

/// Bitwarden CSV `fields`: one "name: value" per line.
fn bitwarden_fields(r: &mut Raw, v: &str) {
    for line in v.lines() {
        match line.split_once(": ") {
            Some((name, value)) => r.field(name, value, looks_secret(name)),
            None => r.field("Поле", line, false),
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

    fn field<'a>(item: &'a Item, name: &str) -> Option<&'a crate::model::CustomField> {
        item.data.fields.iter().find(|f| f.name == name)
    }

    #[test]
    fn tokenizer() {
        let t = "a,\"b,1\",\"c \"\"q\"\"\"\r\n\"multi\r\nline\",,x\n\n";
        assert_eq!(
            rows(t),
            vec![vec!["a", "b,1", "c \"q\""], vec!["multi\nline", "", "x"]]
        );
        assert_eq!(rows("\u{feff}h1;h2\n1;2"), vec![vec!["h1", "h2"], vec!["1", "2"]]);
        assert_eq!(rows("a\tb\n1\t2"), vec![vec!["a", "b"], vec!["1", "2"]]);
        assert_eq!(rows("a,\"\"\n"), vec![vec!["a", ""]]);
    }

    #[test]
    fn apple() {
        let (s, items, _) = import(
            "Title,URL,Username,Password,Notes,OTPAuth\n\
             github.com (octo),https://github.com/,octo,pw1,note,otpauth://totp/GitHub:octo?secret=JBSWY3DPEHPK3PXP&issuer=GitHub\n",
        );
        assert_eq!(s, Source::Apple);
        let d = &items[0].data;
        assert_eq!((d.title.as_str(), d.username.as_str(), d.password.as_str()), ("github.com (octo)", "octo", "pw1"));
        assert_eq!(d.notes, "note");
        assert!(d.otp.starts_with("otpauth://totp/GitHub"));
    }

    #[test]
    fn chrome_and_firefox() {
        let (s, items, _) = import(
            "name,url,username,password,note\n\
             accounts.google.com,https://accounts.google.com/signin,me@gmail.com,pw,\n\
             ,android://abc@com.example.app/,me,pw2,\n",
        );
        assert_eq!(s, Source::Browser);
        assert_eq!(items[0].data.title, "accounts.google.com");
        assert_eq!(items[1].data.title, "com.example.app");

        let (s, items, _) = import(
            "\"url\",\"username\",\"password\",\"httpRealm\",\"formActionOrigin\",\"guid\",\"timeCreated\",\"timeLastUsed\",\"timePasswordChanged\"\n\
             \"https://www.example.com\",\"me\",\"pw\",,\"https://www.example.com\",\"{1}\",\"1\",\"1\",\"1\"\n\
             \"chrome://FirefoxAccounts\",\"x\",\"y\",\"Firefox Accounts credentials\",,\"{2}\",\"1\",\"1\",\"1\"\n",
        );
        assert_eq!(s, Source::Firefox);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].data.title, "example.com");
        assert!(items[0].data.fields.is_empty(), "timestamps and guids are not fields");
    }

    #[test]
    fn bitwarden_csv() {
        let (s, items, _) = import(
            "folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\n\
             Work/Dev,1,login,GitHub,,\"PIN: 1234\nRecovery: abc\",0,\"https://github.com,https://gist.github.com\",octo,pw,JBSWY3DPEHPK3PXP\n\
             ,,note,Wi-Fi,\"SSID: home\",,0,,,,\n",
        );
        assert_eq!(s, Source::Bitwarden);
        let gh = &items[0];
        assert_eq!(gh.group, vec!["Work", "Dev"]);
        assert_eq!(gh.data.urls, vec!["https://github.com", "https://gist.github.com"]);
        assert!(field(gh, "PIN").unwrap().protected);
        assert_eq!(field(gh, "Recovery").unwrap().value, "abc");
        assert!(gh.data.otp.contains("secret=JBSWY3DPEHPK3PXP"));
        assert_eq!(items[1].data.notes, "SSID: home");
    }

    #[test]
    fn lastpass() {
        let (s, items, _) = import(
            "url,username,password,totp,extra,name,grouping,fav\n\
             https://example.com,me,pw,,some notes,Example,Work\\Sites,0\n\
             http://sn,,,,\"NoteType:Server\nHostname:db\",DB server,Work,0\n",
        );
        assert_eq!(s, Source::LastPass);
        assert_eq!(items[0].group, vec!["Work", "Sites"]);
        assert_eq!(items[0].data.notes, "some notes");
        assert!(items[1].data.urls.is_empty());
        assert!(items[1].data.notes.contains("Hostname:db"));
    }

    #[test]
    fn onepassword_csv() {
        let (s, items, _) = import(
            "Title,Url,Username,Password,OTPAuth,Favorite,Archived,Tags,Notes\n\
             GitHub,https://github.com,octo,pw,,false,true,\"dev,work\",\n",
        );
        assert_eq!(s, Source::OnePassword);
        assert_eq!(items[0].group, vec!["Архив"]);
        assert_eq!(items[0].data.tags, vec!["dev", "work"]);
    }

    #[test]
    fn dashlane_proton_keepassxc_nordpass_roboform() {
        let (s, items, _) = import(
            "username,username2,username3,title,password,note,url,category,otpSecret\n\
             me,alt,,Example,pw,,example.com,Social,\n",
        );
        assert_eq!(s, Source::Dashlane);
        assert_eq!(items[0].group, vec!["Social"]);
        assert_eq!(items[0].data.urls, vec!["https://example.com"]);
        assert_eq!(field(&items[0], "username2").unwrap().value, "alt");

        let (s, items, _) = import(
            "type,name,url,email,username,password,note,totp,createTime,modifyTime,vault\n\
             login,A,https://a.com,a@x.com,,pw,,,1,1,Personal\n\
             login,B,https://b.com,b@x.com,bee,pw,,,1,1,Work\n",
        );
        assert_eq!(s, Source::ProtonPass);
        assert_eq!(items[0].data.username, "a@x.com");
        assert_eq!(items[0].group, vec!["Personal"]);
        assert_eq!(items[1].data.username, "bee");
        assert_eq!(field(&items[1], "E-mail").unwrap().value, "b@x.com");

        let (s, items, notes) = import(
            "\"Group\",\"Title\",\"Username\",\"Password\",\"URL\",\"Notes\",\"TOTP\",\"Icon\",\"Last Modified\",\"Created\"\n\
             \"Root/Work\",\"VPN\",\"me\",\"pw\",\"\",\"\",\"\",\"0\",\"2024\",\"2024\"\n\
             \"Root/Recycle Bin\",\"Old\",\"me\",\"pw\",\"\",\"\",\"\",\"0\",\"2024\",\"2024\"\n",
        );
        assert_eq!(s, Source::KeePassXc);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].group, vec!["Work"]);
        assert_eq!(notes.trashed, 1);

        let (s, items, _) = import(
            "name,url,username,password,note,cardholdername,cardnumber,cvc,expirydate,zipcode,folder,full_name,phone_number,email,address1,address2,city,country,state,type\n\
             Work,,,,,,,,,,,,,,,,,,,folder\n\
             Visa,,,,,Me,4111111111111111,123,12/30,,Work,,,,,,,,,credit_card\n",
        );
        assert_eq!(s, Source::NordPass);
        assert_eq!(items.len(), 1);
        assert!(field(&items[0], "cardnumber").unwrap().protected);
        assert!(field(&items[0], "cvc").unwrap().protected);
        assert!(!field(&items[0], "cardholdername").unwrap().protected);

        let (s, items, _) = import("Name,Url,MatchUrl,Login,Pwd,Note,Folder,RfFieldsV2\nMail,https://mail.example,,me,pw,,/Personal/Mail,\n");
        assert_eq!(s, Source::RoboForm);
        assert_eq!(items[0].group, vec!["Personal", "Mail"]);
        assert_eq!(items[0].data.password, "pw");
    }

    #[test]
    fn generic_russian_excel() {
        let (s, items, _) = import("Название;Сайт;Логин;Пароль;Заметки;Секретный вопрос\nПочта;mail.ru;me;pw;;кличка\n");
        assert_eq!(s, Source::Csv);
        let d = &items[0].data;
        assert_eq!((d.title.as_str(), d.username.as_str()), ("Почта", "me"));
        assert_eq!(d.urls, vec!["https://mail.ru"]);
        assert!(field(&items[0], "Секретный вопрос").unwrap().protected);
    }

    #[test]
    fn unknown_columns_are_refused() {
        let mut notes = Notes::default();
        assert!(read("a,b,c\n1,2,3\n", &mut notes).is_err());
    }
}
