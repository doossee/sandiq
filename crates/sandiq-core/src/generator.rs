//! Password and passphrase generator, and the master password strength rule.
//!
//! Randomness comes from the operating system (`getrandom`), with rejection
//! sampling so every character / word is equally likely.

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::error::{Error, Result};

const LOWER: &str = "abcdefghijklmnopqrstuvwxyz";
const UPPER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const DIGITS: &str = "0123456789";
const SYMBOLS: &str = "!#$%&()*+,-./:;<=>?@[]^_{|}~";
const AMBIGUOUS: &str = "Il1O0o|`'\"";

static WORDLIST_RAW: &str = include_str!("../data/eff_large_wordlist.txt");

/// EFF large wordlist (7776 words), without the four hyphenated ones.
/// © Electronic Frontier Foundation, CC BY 3.0 US — see NOTICE.md.
pub fn wordlist() -> Vec<&'static str> {
    WORDLIST_RAW
        .lines()
        .map(str::trim)
        .filter(|w| !w.is_empty() && !w.contains('-'))
        .collect()
}

/// Uniform random number in `0..n` (n > 0).
pub fn random_below(n: u32) -> u32 {
    assert!(n > 0);
    let zone = u32::MAX - (u32::MAX % n);
    loop {
        let mut buf = [0u8; 4];
        getrandom::fill(&mut buf).expect("OS random number generator");
        let v = u32::from_le_bytes(buf);
        if v < zone {
            return v % n;
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PasswordSpec {
    pub length: usize,
    pub lower: bool,
    pub upper: bool,
    pub digits: bool,
    pub symbols: bool,
    /// Leave out characters that are easy to confuse (I l 1 O 0 …).
    pub exclude_ambiguous: bool,
}

impl Default for PasswordSpec {
    fn default() -> Self {
        PasswordSpec {
            length: 20,
            lower: true,
            upper: true,
            digits: true,
            symbols: true,
            exclude_ambiguous: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PassphraseSpec {
    pub words: usize,
    pub separator: String,
    pub capitalize: bool,
    /// Append one random digit to a random word.
    pub add_digit: bool,
}

impl Default for PassphraseSpec {
    fn default() -> Self {
        PassphraseSpec {
            words: 5,
            separator: "-".into(),
            capitalize: false,
            add_digit: false,
        }
    }
}

fn classes(spec: &PasswordSpec) -> Vec<Vec<char>> {
    let mut sets = Vec::new();
    for (on, chars) in [
        (spec.lower, LOWER),
        (spec.upper, UPPER),
        (spec.digits, DIGITS),
        (spec.symbols, SYMBOLS),
    ] {
        if on {
            let set: Vec<char> = chars
                .chars()
                .filter(|c| !(spec.exclude_ambiguous && AMBIGUOUS.contains(*c)))
                .collect();
            sets.push(set);
        }
    }
    sets
}

/// A random password with at least one character from every chosen set.
pub fn generate_password(spec: &PasswordSpec) -> Result<Zeroizing<String>> {
    let sets = classes(spec);
    if sets.is_empty() {
        return Err(Error::Invalid("не выбран ни один набор символов".into()));
    }
    if spec.length < sets.len() || spec.length > 512 {
        return Err(Error::Invalid(format!("длина должна быть от {} до 512", sets.len())));
    }
    let all: Vec<char> = sets.iter().flatten().copied().collect();
    loop {
        let chars: Vec<char> = (0..spec.length)
            .map(|_| all[random_below(all.len() as u32) as usize])
            .collect();
        // Rejection keeps the distribution uniform over valid passwords.
        if sets.iter().all(|set| chars.iter().any(|c| set.contains(c))) {
            return Ok(Zeroizing::new(chars.into_iter().collect()));
        }
    }
}

pub fn password_entropy_bits(spec: &PasswordSpec) -> f64 {
    let n: usize = classes(spec).iter().map(Vec::len).sum();
    if n == 0 {
        return 0.0;
    }
    spec.length as f64 * (n as f64).log2()
}

/// Random words from the EFF list, e.g. `plank-oxidize-sushi-rumble-tavern`.
pub fn generate_passphrase(spec: &PassphraseSpec) -> Result<Zeroizing<String>> {
    if spec.words < 3 || spec.words > 40 {
        return Err(Error::Invalid("слов должно быть от 3 до 40".into()));
    }
    let list = wordlist();
    let mut words: Vec<String> = (0..spec.words)
        .map(|_| list[random_below(list.len() as u32) as usize].to_string())
        .collect();
    if spec.capitalize {
        for w in words.iter_mut() {
            let mut c = w.chars();
            if let Some(first) = c.next() {
                *w = first.to_uppercase().collect::<String>() + c.as_str();
            }
        }
    }
    if spec.add_digit {
        let i = random_below(words.len() as u32) as usize;
        let d = random_below(10);
        words[i].push_str(&d.to_string());
    }
    Ok(Zeroizing::new(words.join(&spec.separator)))
}

pub fn passphrase_entropy_bits(spec: &PassphraseSpec) -> f64 {
    let mut bits = spec.words as f64 * (wordlist().len() as f64).log2();
    if spec.add_digit {
        bits += (10.0f64).log2() + (spec.words as f64).log2();
    }
    bits
}

/// Parts of well-known passwords, lower case.
pub(crate) const KNOWN_PARTS: [&str; 16] = [
    "password", "passw0rd", "qwerty", "asdf", "zxcv", "1q2w", "qazwsx", "12345", "abc123", "letmein",
    "iloveyou", "admin", "welcome", "пароль", "йцукен", "фыва",
];

/// The master password rule from the spec: at least 5 words or 16 characters,
/// and not obviously guessable (repeats, runs, a single repeated chunk).
pub fn check_master_password(password: &str) -> Result<()> {
    let chars: Vec<char> = password.chars().collect();
    let words: Vec<String> = password
        .split(|c: char| c.is_whitespace() || "-_.,;:+/".contains(c))
        .filter(|w| w.chars().count() >= 3)
        .map(|w| w.to_lowercase())
        .collect();
    let distinct_words = {
        let mut w = words.clone();
        w.sort();
        w.dedup();
        w.len()
    };
    let enough_words = distinct_words >= 5;
    let enough_chars = chars.len() >= 16;
    if !enough_words && !enough_chars {
        return Err(Error::WeakPassword(
            "нужно не меньше 5 случайных слов или 16 символов".into(),
        ));
    }
    let mut distinct = chars.clone();
    distinct.sort();
    distinct.dedup();
    if distinct.len() < 8 {
        return Err(Error::WeakPassword("слишком мало разных символов".into()));
    }
    // well-known passwords and keyboard walks, in Latin and Russian layouts
    let lower = password.to_lowercase();
    if chars.len() < 28 {
        if let Some(found) = KNOWN_PARTS.iter().find(|c| lower.contains(*c)) {
            return Err(Error::WeakPassword(format!("в пароле известное сочетание «{found}»")));
        }
    }
    // a passphrase: enough real words, not "one two three four five"
    let tokens: Vec<&str> = password.split(|c: char| c.is_whitespace() || "-_.,;:+/".contains(c)).filter(|t| !t.is_empty()).collect();
    if tokens.len() >= 3 && chars.len() < 24 {
        let mut long: Vec<String> = tokens
            .iter()
            .filter(|t| t.chars().count() >= 4)
            .filter(|t| {
                let mut c: Vec<char> = t.chars().collect();
                c.sort();
                c.dedup();
                c.len() >= 2
            })
            .map(|t| t.to_lowercase())
            .collect();
        long.sort();
        long.dedup();
        if long.len() < 5 {
            return Err(Error::WeakPassword("нужно не меньше 5 разных слов длиной от 4 букв".into()));
        }
    }
    // a short chunk repeated: "abcdabcdabcdabcd"
    for period in 1..=chars.len() / 3 {
        if chars.len().is_multiple_of(period) && chars.chunks(period).all(|c| c == &chars[..period]) {
            return Err(Error::WeakPassword("пароль состоит из повторов".into()));
        }
    }
    // long runs like "abcdefghijklmnop" / "1234567890123456"
    let mut run = 1usize;
    let mut longest = 1usize;
    for w in chars.windows(2) {
        let d = w[1] as i64 - w[0] as i64;
        if d == 1 || d == -1 {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 1;
        }
    }
    if longest * 2 > chars.len() {
        return Err(Error::WeakPassword("пароль — последовательность символов".into()));
    }
    Ok(())
}

#[cfg(test)]
mod master_password_rule {
    use super::check_master_password;

    #[test]
    fn weak_examples_from_the_audit_are_refused() {
        for weak in [
            "Password12345678",
            "qwertyuiopasdfgh",
            "aaaaaaaaaaabcdef",
            "1q2w3e4r5t6y7u8i",
            "password password1",
            "one two three four five",
            "aaa bbb ccc ddd eee",
            "йцукенгшщзхъфыва",
        ] {
            assert!(check_master_password(weak).is_err(), "{weak}");
        }
        for strong in [
            "plank oxidize sushi rumble tavern",
            "correct horse battery staple tavern",
            "k7#Rq!vZ2m@Tn9$xWp4L",
            "velvet-anchor-cobalt-meadow-thimble",
        ] {
            assert!(check_master_password(strong).is_ok(), "{strong}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_has_every_class() {
        for _ in 0..200 {
            let p = generate_password(&PasswordSpec {
                length: 8,
                ..Default::default()
            })
            .unwrap();
            assert_eq!(p.chars().count(), 8);
            assert!(p.chars().any(|c| c.is_ascii_lowercase()));
            assert!(p.chars().any(|c| c.is_ascii_uppercase()));
            assert!(p.chars().any(|c| c.is_ascii_digit()));
            assert!(p.chars().any(|c| SYMBOLS.contains(c)));
            assert!(!p.chars().any(|c| AMBIGUOUS.contains(c)));
        }
    }

    #[test]
    fn password_spec_errors() {
        assert!(generate_password(&PasswordSpec {
            lower: false,
            upper: false,
            digits: false,
            symbols: false,
            ..Default::default()
        })
        .is_err());
        assert!(generate_password(&PasswordSpec {
            length: 2,
            ..Default::default()
        })
        .is_err());
    }

    #[test]
    fn passphrase_shape() {
        let p = generate_passphrase(&PassphraseSpec::default()).unwrap();
        let words: Vec<&str> = p.split('-').collect();
        assert_eq!(words.len(), 5);
        let list = wordlist();
        assert_eq!(list.len(), 7772);
        assert!(words.iter().all(|w| list.contains(w)));
        assert!(passphrase_entropy_bits(&PassphraseSpec::default()) > 64.0);
    }

    #[test]
    fn random_is_roughly_uniform() {
        let mut counts = [0u32; 6];
        for _ in 0..60_000 {
            counts[random_below(6) as usize] += 1;
        }
        for c in counts {
            assert!((9_000..11_000).contains(&c), "{counts:?}");
        }
    }

    #[test]
    fn master_password_rule() {
        assert!(check_master_password("correct horse battery staple tavern").is_ok());
        assert!(check_master_password("plank-oxidize-sushi-rumble-tavern").is_ok());
        assert!(check_master_password("Tr0ub4dor&3xkcd!Zq").is_ok());
        assert!(check_master_password("short pass").is_err());
        assert!(check_master_password("aaaaaaaaaaaaaaaaaaaa").is_err());
        assert!(check_master_password("abcdabcdabcdabcd").is_err());
        assert!(check_master_password("abcdefghijklmnopqrs").is_err());
        assert!(check_master_password("one two three").is_err());
    }
}
