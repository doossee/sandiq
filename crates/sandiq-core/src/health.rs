//! Passwords worth changing: easy to guess, or the same on several accounts.
//! Works on the open vault only: nothing is sent, stored or logged, and the
//! result names entries and reasons, never a password.
//!
//! Rules, not a score: each reason is one the person can check at a glance. A
//! password of unknown origin that breaks no rule is not called strong.

use std::collections::HashMap;

use keepass::{db::EntryId, Database};
use serde::Serialize;

use crate::{
    generator::KNOWN_PARTS,
    model::{entry_urls, is_in_trash},
    urlmatch::parse_entry_url,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Weakness {
    /// Fewer than 8 characters.
    Short,
    /// A well-known password or keyboard walk with little else.
    Common,
    /// The login or the entry's name with little else.
    Personal,
    /// Only digits, one kind of letters, or very few different characters.
    Simple,
}

#[derive(Debug, Clone, Serialize)]
pub struct Problem {
    pub id: String,
    pub weak: Option<Weakness>,
    /// Other accounts with the same password.
    pub same_as: Vec<String>,
}

/// This many characters besides a guessable part make up for it.
const ENOUGH: usize = 8;

/// Why `password` is easy to guess, if it is. `known`: what an attacker
/// already has, the login and the name of the site.
pub fn weakness(password: &str, known: &[&str]) -> Option<Weakness> {
    let lower = password.to_lowercase();
    let chars: Vec<char> = password.chars().collect();
    let n = chars.len();
    if n < ENOUGH {
        return Some(Weakness::Short);
    }
    let little_besides = |part: &str| lower.contains(part) && n.saturating_sub(part.chars().count()) < ENOUGH;
    if KNOWN_PARTS.iter().any(|p| little_besides(p)) {
        return Some(Weakness::Common);
    }
    if known.iter().map(|k| k.trim().to_lowercase()).any(|k| k.chars().count() >= 4 && little_besides(&k)) {
        return Some(Weakness::Personal);
    }
    let mut distinct = chars.clone();
    distinct.sort_unstable();
    distinct.dedup();
    let only = |f: fn(char) -> bool| chars.iter().all(|c| f(*c));
    if distinct.len() < 5
        || (n < 14 && only(|c| c.is_ascii_digit()))
        || (n < 12 && (only(char::is_lowercase) || only(char::is_uppercase)))
    {
        return Some(Weakness::Simple);
    }
    None
}

struct Account<'a> {
    id: EntryId,
    username: String,
    sites: Vec<String>,
    password: &'a str,
}

impl Account<'_> {
    /// Two entries of one account (the sign-in page and the app of one site):
    /// the same password there is as it should be.
    fn same_account(&self, other: &Account) -> bool {
        self.username == other.username && self.sites.iter().any(|s| other.sites.contains(s))
    }
}

/// Entries outside the bin whose password is weak or used on other accounts.
pub fn problems(db: &Database) -> Vec<Problem> {
    let mut out: Vec<Problem> = Vec::new();
    let mut accounts: Vec<Account> = Vec::new();
    // iter_all_entries lends each entry for one step only: ids first
    let ids: Vec<EntryId> = db.iter_all_entries().map(|e| e.id()).collect();
    let entries: Vec<_> = ids.iter().filter_map(|id| db.entry(*id)).collect();
    for e in &entries {
        let password = e.get_password().unwrap_or_default();
        // "{REF:P@I:…}": KeePass takes the password from another entry
        if password.is_empty() || password.starts_with("{REF:") || is_in_trash(db, e.parent().id()) {
            continue;
        }
        let origins: Vec<_> = entry_urls(e).iter().filter_map(|u| parse_entry_url(u)).collect();
        accounts.push(Account {
            id: e.id(),
            username: e.get_username().unwrap_or_default().trim().to_lowercase(),
            sites: origins.into_iter().map(|o| o.site.unwrap_or(o.host)).collect(),
            password,
        });
    }
    let mut by_password: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, a) in accounts.iter().enumerate() {
        by_password.entry(a.password).or_default().push(i);
    }
    for (i, a) in accounts.iter().enumerate() {
        let entry = db.entry(a.id).expect("listed above");
        let login = a.username.split('@').next().unwrap_or_default();
        let mut known = vec![login, entry.get_title().unwrap_or_default()];
        known.extend(a.sites.iter().filter_map(|s| s.split('.').next()));
        let weak = weakness(a.password, &known);
        let same_as: Vec<String> = by_password[a.password]
            .iter()
            .filter(|j| **j != i && !a.same_account(&accounts[**j]))
            .map(|j| accounts[*j].id.uuid().to_string())
            .collect();
        if weak.is_some() || !same_as.is_empty() {
            out.push(Problem { id: a.id.uuid().to_string(), weak, same_as });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        generator::{generate_passphrase, generate_password, PassphraseSpec, PasswordSpec},
        model::{add_entry, delete_entry, EntryData},
    };

    #[test]
    fn easy_passwords_and_why() {
        let known = ["ivan.petrov", "Hetzner"];
        for (p, why) in [
            ("k7#Rq", Weakness::Short),
            ("Password2024!", Weakness::Common),
            ("йцукен12345", Weakness::Common),
            ("hetzner-2024", Weakness::Personal),
            ("Ivan.Petrov1", Weakness::Personal),
            ("4815162342", Weakness::Simple),
            ("tavernplank", Weakness::Simple),
            ("abababababababab", Weakness::Simple),
        ] {
            assert_eq!(weakness(p, &known), Some(why), "{p}");
        }
        // a guessable part does not spoil a password that has enough besides it
        assert_eq!(weakness("qwerty-x8Kd92LqPz", &known), None);
        assert_eq!(weakness("k7#Rq!vZ", &known), None);
    }

    #[test]
    fn generated_passwords_pass() {
        for _ in 0..200 {
            assert_eq!(weakness(&generate_password(&PasswordSpec::default()).unwrap(), &[]), None);
            let p = generate_passphrase(&PassphraseSpec::default()).unwrap();
            assert_eq!(weakness(&p, &[]), None, "{}", *p);
        }
    }

    fn add(db: &mut Database, title: &str, user: &str, url: &str, password: &str) -> String {
        let mut data = EntryData::default();
        data.title = title.into();
        data.username = user.into();
        data.urls = vec![url.into()];
        data.password = password.into();
        add_entry(db, None, &data).unwrap().uuid().to_string()
    }

    #[test]
    fn the_same_password_on_other_accounts() {
        const P: &str = "k7#Rq!vZ2m@Tn9";
        let mut db = Database::new();
        let github = add(&mut db, "GitHub", "octo", "https://github.com/login", P);
        let google = add(&mut db, "Google", "me", "https://accounts.google.com", P);
        // the same account of the same site in two entries
        let gmail = add(&mut db, "Gmail", "Me", "https://mail.google.com", P);
        let second = add(&mut db, "GitHub work", "octo-work", "https://github.com", P);
        add(&mut db, "Other", "me", "https://other.example", "another-Good1-one");
        add(&mut db, "No password", "me", "https://empty.example", "");
        add(&mut db, "Reference", "me", "https://ref.example", "{REF:P@I:00}");
        let deleted = add(&mut db, "Deleted", "x", "https://deleted.example", P);
        delete_entry(&mut db, crate::model::parse_entry_id(&deleted).unwrap()).unwrap();

        let found = problems(&db);
        assert_eq!(found.len(), 4);
        let same = |id: &str| {
            let mut v = found.iter().find(|p| p.id == id).unwrap().same_as.clone();
            v.sort();
            v
        };
        let sorted = |mut v: Vec<String>| {
            v.sort();
            v
        };
        assert_eq!(same(&google), sorted(vec![github.clone(), second.clone()]));
        assert_eq!(same(&github), sorted(vec![google, gmail, second]));
        assert!(found.iter().all(|p| p.weak.is_none()));
    }

    #[test]
    fn two_entries_of_one_account_are_fine() {
        let mut db = Database::new();
        for url in ["https://accounts.google.com", "https://mail.google.com"] {
            add(&mut db, "Google", "me", url, "k7#Rq!vZ2m@Tn9");
        }
        assert!(problems(&db).is_empty());
    }
}
