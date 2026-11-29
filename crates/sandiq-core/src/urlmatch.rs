//! Which entries belong to a web page (for browser autofill).
//!
//! Rules:
//! 1. Exact host match first (`app.example.uz` ↔ `app.example.uz`).
//! 2. Then the same registrable domain by the Public Suffix List
//!    (`app.example.uz` ↔ `example.uz`, `accounts.google.com` ↔ `google.com`).
//!    Hosts under a public suffix never match each other across owners:
//!    `alice.github.io` ≠ `bob.github.io`, `example.uz.evil.com` ≠ `example.uz`.
//! 3. IP addresses, `localhost` and single-label hosts match only exactly,
//!    including the port.
//! 4. Only `http` and `https` pages; `http` pages are flagged as insecure so the
//!    caller asks for confirmation.

use std::net::IpAddr;

use keepass::{db::EntryId, Database};
use serde::Serialize;
use url::{Host, Url};

use crate::model::{entry_urls, is_in_trash};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    pub scheme: String,
    pub host: String,
    pub port: Option<u16>,
    /// Registrable domain (eTLD+1), None for IPs, localhost and the like.
    pub site: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchKind {
    ExactHost,
    SameSite,
}

#[derive(Debug, Clone, Serialize)]
pub struct UrlMatch {
    #[serde(serialize_with = "ser_id")]
    pub id: EntryId,
    pub kind: MatchKind,
}

fn ser_id<S: serde::Serializer>(id: &EntryId, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&id.uuid().to_string())
}

fn site_of(host: &Host<&str>) -> Option<String> {
    match host {
        Host::Domain(d) => {
            let d = d.trim_end_matches('.').to_ascii_lowercase();
            if !d.contains('.') {
                return None;
            }
            let domain = psl::domain_str(&d)?;
            Some(domain.to_string())
        }
        _ => None,
    }
}

fn origin_of(url: &Url) -> Option<Origin> {
    let scheme = url.scheme().to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let host = url.host()?;
    let host_str = match &host {
        Host::Domain(d) => d.trim_end_matches('.').to_ascii_lowercase(),
        Host::Ipv4(ip) => ip.to_string(),
        Host::Ipv6(ip) => ip.to_string(),
    };
    Some(Origin {
        scheme,
        site: site_of(&host),
        host: host_str,
        port: url.port(),
    })
}

/// Parses the address of the page the browser is on.
pub fn parse_page(url: &str) -> Option<Origin> {
    origin_of(&Url::parse(url.trim()).ok()?)
}

/// Parses an address stored in an entry; a missing scheme means https.
pub fn parse_entry_url(s: &str) -> Option<Origin> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let with_scheme = if s.contains("://") {
        s.to_string()
    } else {
        format!("https://{s}")
    };
    origin_of(&Url::parse(&with_scheme).ok()?)
}

fn is_ip_or_local(o: &Origin) -> bool {
    o.host.parse::<IpAddr>().is_ok() || o.site.is_none()
}

/// How a stored address relates to the page, if at all.
pub fn match_kind(page: &Origin, stored: &Origin) -> Option<MatchKind> {
    if page.host == stored.host {
        if is_ip_or_local(page) {
            // ports matter on IPs / localhost (different services)
            let pp = page.port.or(default_port(&page.scheme));
            let sp = stored.port.or(default_port(&stored.scheme));
            if stored.port.is_some() && pp != sp {
                return None;
            }
        }
        return Some(MatchKind::ExactHost);
    }
    match (&page.site, &stored.site) {
        (Some(a), Some(b)) if a == b => Some(MatchKind::SameSite),
        _ => None,
    }
}

fn default_port(scheme: &str) -> Option<u16> {
    match scheme {
        "http" => Some(80),
        "https" => Some(443),
        _ => None,
    }
}

/// Entries (outside the recycle bin) for a page, exact host matches first.
pub fn entries_for_page(db: &Database, page_url: &str) -> Vec<UrlMatch> {
    let Some(page) = parse_page(page_url) else {
        return Vec::new();
    };
    let mut out: Vec<UrlMatch> = Vec::new();
    for entry in db.iter_all_entries() {
        if is_in_trash(db, entry.parent().id()) {
            continue;
        }
        let best = entry_urls(&entry)
            .iter()
            .filter_map(|u| parse_entry_url(u))
            .filter_map(|o| match_kind(&page, &o))
            .min();
        if let Some(kind) = best {
            out.push(UrlMatch { id: entry.id(), kind });
        }
    }
    out.sort_by(|a, b| {
        a.kind.cmp(&b.kind).then_with(|| {
            let ta = db.entry(a.id).and_then(|e| e.get_title().map(str::to_lowercase));
            let tb = db.entry(b.id).and_then(|e| e.get_title().map(str::to_lowercase));
            ta.cmp(&tb)
        })
    });
    out
}

/// Whether a frame may be filled: it must be on the same site as the top page.
pub fn frame_allowed(top_url: &str, frame_url: &str) -> bool {
    match (parse_page(top_url), parse_page(frame_url)) {
        (Some(top), Some(frame)) => match_kind(&top, &frame).is_some() && top.scheme == frame.scheme,
        _ => false,
    }
}

/// Whether the page is served without TLS (fill only after confirmation).
pub fn is_insecure(page_url: &str) -> bool {
    parse_page(page_url).map(|o| o.scheme == "http").unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(page: &str, stored: &str) -> Option<MatchKind> {
        match_kind(&parse_page(page).unwrap(), &parse_entry_url(stored).unwrap())
    }

    #[test]
    fn exact_and_same_site() {
        assert_eq!(kind("https://github.com/login", "https://github.com"), Some(MatchKind::ExactHost));
        assert_eq!(kind("https://app.example.uz/x", "example.uz"), Some(MatchKind::SameSite));
        assert_eq!(kind("https://app.example.uz/x", "https://app.example.uz"), Some(MatchKind::ExactHost));
        assert_eq!(kind("https://accounts.google.com/signin", "google.com"), Some(MatchKind::SameSite));
        assert_eq!(kind("https://GitHub.com./", "github.com"), Some(MatchKind::ExactHost));
    }

    #[test]
    fn lookalikes_do_not_match() {
        assert_eq!(kind("https://example.uz.evil.com/login", "example.uz"), None);
        assert_eq!(kind("https://evil-example.uz/login", "example.uz"), None);
        assert_eq!(kind("https://example.uz.evil.com/", "https://app.example.uz"), None);
        assert_eq!(kind("https://githubb.com/", "github.com"), None);
        assert_eq!(kind("https://github.com.evil.io/", "github.com"), None);
        // public suffixes: different owners
        assert_eq!(kind("https://alice.github.io/", "https://bob.github.io"), None);
        assert_eq!(kind("https://a.co.uk/", "https://b.co.uk"), None);
        assert_eq!(kind("https://shop.example.co.uk/", "example.co.uk"), Some(MatchKind::SameSite));
    }

    #[test]
    fn ips_and_localhost_need_exact_host_and_port() {
        assert_eq!(kind("http://192.168.1.1/", "http://192.168.1.1"), Some(MatchKind::ExactHost));
        assert_eq!(kind("http://192.168.1.2/", "http://192.168.1.1"), None);
        assert_eq!(kind("http://localhost:3000/", "http://localhost:8080"), None);
        assert_eq!(kind("http://localhost:3000/", "http://localhost:3000"), Some(MatchKind::ExactHost));
    }

    #[test]
    fn idn_hosts() {
        assert_eq!(kind("https://почта.пример.рф/", "пример.рф"), Some(MatchKind::SameSite));
        assert_eq!(kind("https://пример.рф.evil.com/", "пример.рф"), None);
    }

    #[test]
    fn frames_and_schemes() {
        assert!(frame_allowed("https://app.example.uz/", "https://auth.example.uz/frame"));
        assert!(!frame_allowed("https://app.example.uz/", "https://evil.com/frame"));
        assert!(!frame_allowed("https://app.example.uz/", "http://app.example.uz/frame"));
        assert!(is_insecure("http://example.com"));
        assert!(!is_insecure("https://example.com"));
        assert!(parse_page("file:///etc/passwd").is_none());
        assert!(parse_page("javascript:alert(1)").is_none());
        assert!(parse_entry_url("cmd://firefox").is_none());
    }
}
