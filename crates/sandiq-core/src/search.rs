//! Fuzzy search over title, site address, login and tags.
//!
//! Tolerates typos (one edit in short words, two in longer ones), letters typed
//! in the wrong keyboard layout (`пшерги` → `github`, `ghbdtn` → `привет`) and
//! abbreviations (`gh` → `GitHub`, as a subsequence). Nothing is cached on disk.

use keepass::{db::EntryId, Database};

use crate::model::{entry_urls, is_in_trash};

const EN: &str = "`qwertyuiop[]asdfghjkl;'zxcvbnm,.~QWERTYUIOP{}ASDFGHJKL:\"ZXCVBNM<>";
const RU: &str = "ёйцукенгшщзхъфывапролджэячсмитьбюЁЙЦУКЕНГШЩЗХЪФЫВАПРОЛДЖЭЯЧСМИТЬБЮ";

fn map_layout(s: &str, from: &str, to: &str) -> String {
    let from: Vec<char> = from.chars().collect();
    let to: Vec<char> = to.chars().collect();
    s.chars()
        .map(|c| from.iter().position(|f| *f == c).map(|i| to[i]).unwrap_or(c))
        .collect()
}

/// The query as typed plus its ru→en and en→ru keyboard-layout twins.
pub fn layout_variants(query: &str) -> Vec<String> {
    let q = query.trim().to_lowercase();
    let mut v = vec![q.clone()];
    for alt in [map_layout(&q, RU, EN), map_layout(&q, EN, RU)] {
        let alt = alt.to_lowercase();
        if !v.contains(&alt) {
            v.push(alt);
        }
    }
    v
}

/// Restricted Damerau–Levenshtein distance (with transpositions).
fn edit_distance(a: &[char], b: &[char]) -> usize {
    let (n, m) = (a.len(), b.len());
    let mut d = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            d[i][j] = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }
    d[n][m]
}

fn allowed_typos(len: usize) -> usize {
    match len {
        0..=3 => 0,
        4..=6 => 1,
        _ => 2,
    }
}

fn tokens(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect()
}

/// Score of one query word against one text (0 = no match, higher is better).
fn score_word(q: &str, text: &str) -> f64 {
    if q.is_empty() || text.is_empty() {
        return 0.0;
    }
    if text == q {
        return 100.0;
    }
    if text.starts_with(q) {
        return 90.0;
    }
    let toks = tokens(text);
    if toks.iter().any(|t| t == q) {
        return 88.0;
    }
    if toks.iter().any(|t| t.starts_with(q)) {
        return 80.0;
    }
    if text.contains(q) {
        return 70.0;
    }
    let qc: Vec<char> = q.chars().collect();
    // typos against whole tokens and same-length token prefixes
    let max = allowed_typos(qc.len());
    if max > 0 {
        let mut best: Option<usize> = None;
        for t in &toks {
            let tc: Vec<char> = t.chars().collect();
            let mut cands = vec![edit_distance(&qc, &tc)];
            if tc.len() > qc.len() {
                cands.push(edit_distance(&qc, &tc[..qc.len()]));
            }
            let d = *cands.iter().min().unwrap();
            if d <= max {
                best = Some(best.map_or(d, |b: usize| b.min(d)));
            }
        }
        if let Some(d) = best {
            return 60.0 - 10.0 * d as f64;
        }
    }
    // subsequence ("gh" in "github"), compact matches score higher
    let tc: Vec<char> = text.chars().collect();
    let mut pos = 0usize;
    let mut first = None;
    let mut last = 0usize;
    for c in &qc {
        match tc[pos..].iter().position(|x| x == c) {
            Some(i) => {
                let at = pos + i;
                first.get_or_insert(at);
                last = at;
                pos = at + 1;
            }
            None => return 0.0,
        }
    }
    if qc.len() < 2 {
        return 0.0;
    }
    let span = (last - first.unwrap_or(0) + 1) as f64;
    30.0 * (qc.len() as f64 / span)
}

/// Host part of an address, for matching ("https://app.example.uz/login" → "app.example.uz").
fn host_of(url: &str) -> String {
    let u = url.trim().to_lowercase();
    let without_scheme = u.split("://").nth(1).unwrap_or(&u);
    without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .trim_start_matches("www.")
        .to_string()
}

#[derive(Debug, Clone)]
pub struct Hit {
    pub id: EntryId,
    pub score: f64,
}

/// Which entries a search looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Everything outside the recycle bin.
    Active,
    /// Only what is in the recycle bin.
    Trash,
}

/// Searches entries outside the recycle bin. An empty query returns nothing.
pub fn search(db: &Database, query: &str, limit: usize) -> Vec<Hit> {
    search_in(db, query, limit, Scope::Active)
}

/// Searches entries in the given scope. An empty query returns nothing.
pub fn search_in(db: &Database, query: &str, limit: usize, scope: Scope) -> Vec<Hit> {
    let variants = layout_variants(query);
    if variants[0].is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<Hit> = Vec::new();
    for entry in db.iter_all_entries() {
        if is_in_trash(db, entry.parent().id()) != (scope == Scope::Trash) {
            continue;
        }
        let title = entry.get_title().unwrap_or_default().to_lowercase();
        let user = entry.get_username().unwrap_or_default().to_lowercase();
        let hosts: Vec<String> = entry_urls(&entry).iter().map(|u| host_of(u)).collect();
        let tags: Vec<String> = entry.tags.iter().map(|t| t.to_lowercase()).collect();

        let mut best = 0.0f64;
        for variant in &variants {
            let words: Vec<&str> = variant.split_whitespace().collect();
            let mut total = 0.0;
            let mut all = true;
            for w in &words {
                let mut s = score_word(w, &title) * 1.0;
                for h in &hosts {
                    s = s.max(score_word(w, h) * 0.95);
                }
                s = s.max(score_word(w, &user) * 0.8);
                for t in &tags {
                    s = s.max(score_word(w, t) * 0.75);
                }
                if s <= 0.0 {
                    all = false;
                    break;
                }
                total += s;
            }
            if all && !words.is_empty() {
                // the as-typed variant is slightly preferred over layout twins
                let penalty = if variant == &variants[0] { 1.0 } else { 0.97 };
                best = best.max(total / words.len() as f64 * penalty);
            }
        }
        if best > 0.0 {
            hits.push(Hit { id: entry.id(), score: best });
        }
    }
    hits.sort_by(|a, b| {
        b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal).then_with(|| {
            let ta = db.entry(a.id).and_then(|e| e.get_title().map(str::to_lowercase));
            let tb = db.entry(b.id).and_then(|e| e.get_title().map(str::to_lowercase));
            ta.cmp(&tb)
        })
    });
    hits.truncate(limit);
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{add_entry, EntryData};

    fn db() -> Database {
        let mut db = Database::new();
        for (title, user, url, tags) in [
            ("GitHub", "octo", "https://github.com/login", vec!["dev"]),
            ("Google", "me@gmail.com", "https://accounts.google.com", vec![]),
            ("Example admin", "admin", "https://app.example.uz", vec!["work"]),
            ("Сбербанк", "ivan", "https://online.sberbank.ru", vec!["банк"]),
            ("Hetzner", "root", "https://console.hetzner.cloud", vec!["servers"]),
        ] {
            let mut d = EntryData::default();
            d.title = title.into();
            d.username = user.into();
            d.password = "x".into();
            d.urls = vec![url.into()];
            d.tags = tags.into_iter().map(String::from).collect();
            add_entry(&mut db, None, &d).unwrap();
        }
        db
    }

    fn top(db: &Database, q: &str) -> Option<String> {
        search(db, q, 5)
            .first()
            .and_then(|h| db.entry(h.id).and_then(|e| e.get_title().map(String::from)))
    }

    #[test]
    fn finds_by_title_url_user_tag() {
        let db = db();
        assert_eq!(top(&db, "git").as_deref(), Some("GitHub"));
        assert_eq!(top(&db, "example.uz").as_deref(), Some("Example admin"));
        assert_eq!(top(&db, "octo").as_deref(), Some("GitHub"));
        assert_eq!(top(&db, "servers").as_deref(), Some("Hetzner"));
        assert_eq!(top(&db, "сбер").as_deref(), Some("Сбербанк"));
    }

    #[test]
    fn tolerates_typos() {
        let db = db();
        assert_eq!(top(&db, "githbu").as_deref(), Some("GitHub"));
        assert_eq!(top(&db, "gogle").as_deref(), Some("Google"));
        assert_eq!(top(&db, "hetzenr").as_deref(), Some("Hetzner"));
    }

    #[test]
    fn wrong_keyboard_layout() {
        let db = db();
        assert_eq!(top(&db, "пшерги").as_deref(), Some("GitHub"));
        assert_eq!(top(&db, "ыиукифтл").as_deref(), Some("Сбербанк"));
        assert_eq!(top(&db, "c,th").as_deref(), Some("Сбербанк"));
        assert_eq!(top(&db, "учфьзду").as_deref(), Some("Example admin"));
    }

    #[test]
    fn trash_is_searched_only_when_asked() {
        let mut db = db();
        let id = search(&db, "hetzner", 1)[0].id;
        crate::model::delete_entry(&mut db, id).unwrap();
        assert!(search(&db, "hetzner", 5).is_empty());
        let hits = search_in(&db, "hetzner", 5, Scope::Trash);
        assert_eq!(hits.len(), 1);
        assert!(search_in(&db, "github", 5, Scope::Trash).is_empty());
    }

    #[test]
    fn abbreviations_and_multiword() {
        let db = db();
        assert_eq!(top(&db, "gh").as_deref(), Some("GitHub"));
        assert_eq!(top(&db, "example admin").as_deref(), Some("Example admin"));
        assert!(search(&db, "zzzz", 5).is_empty());
        assert!(search(&db, "   ", 5).is_empty());
    }
}
