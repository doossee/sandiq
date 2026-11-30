//! Which entries belong to a web page (for browser autofill).
//!
//! Rules:
//! 1. Exact host match first (`app.example.uz` ↔ `app.example.uz`).
//! 2. Then the same registrable domain by the Public Suffix List
//!    (`app.example.uz` ↔ `example.uz`, `accounts.google.com` ↔ `google.com`).
//!    Hosts under a public suffix never match each other across owners:
//!    `alice.github.io` ≠ `bob.github.io`, `example.uz.evil.com` ≠ `example.uz`.
//! 3. IP addresses, `localhost` and single-label hosts match only exactly,
//!    including the port (a stored address without a port means the default
//!    port of its scheme, or of the page when no scheme was stored).
//! 4. Only `http` and `https` pages; `http` pages are flagged as insecure so the
//!    caller asks for confirmation. An address stored with `https://` is never
//!    offered on an `http` page (a downgrade).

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
    /// Whether the scheme was written out (entry addresses may omit it).
    pub explicit_scheme: bool,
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
    /// Host of the stored address that matched (shown for same-site matches).
    pub host: String,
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
        explicit_scheme: true,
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
    let explicit = s.contains("://");
    let with_scheme = if explicit { s.to_string() } else { format!("https://{s}") };
    let mut o = origin_of(&Url::parse(&with_scheme).ok()?)?;
    o.explicit_scheme = explicit;
    Some(o)
}

fn is_ip_or_local(o: &Origin) -> bool {
    o.host.parse::<IpAddr>().is_ok() || o.site.is_none()
}

/// How a stored address relates to the page, if at all.
pub fn match_kind(page: &Origin, stored: &Origin) -> Option<MatchKind> {
    if stored.explicit_scheme && stored.scheme == "https" && page.scheme == "http" {
        // stored for https: never hand it to a page without TLS
        return None;
    }
    if page.host == stored.host {
        if is_ip_or_local(page) {
            // ports matter on IPs / localhost (different services, maybe
            // different users)
            let pp = page.port.or(default_port(&page.scheme));
            let sp = match (stored.port, stored.explicit_scheme) {
                (Some(p), _) => Some(p),
                (None, true) => default_port(&stored.scheme),
                (None, false) => default_port(&page.scheme),
            };
            if pp != sp {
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
            .filter_map(|o| match_kind(&page, &o).map(|k| (k, o.host)))
            .min();
        if let Some((kind, host)) = best {
            out.push(UrlMatch { id: entry.id(), kind, host });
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

/// Whether a frame may be filled given the origins of all its ancestors
/// (`location.ancestorOrigins`): each one must be on the top page's site too,
/// so a foreign page in between cannot cover the frame.
pub fn frame_chain_allowed(top_url: &str, frame_url: &str, ancestors: &[String]) -> bool {
    frame_allowed(top_url, frame_url) && ancestors.iter().all(|a| frame_allowed(top_url, a))
}

/// The origin of a page as `scheme://host[:port]` (for new entries).
pub fn origin_string(page_url: &str) -> Option<String> {
    let url = Url::parse(page_url.trim()).ok()?;
    parse_page(page_url)?;
    Some(url.origin().ascii_serialization())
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
        assert_eq!(kind("http://192.168.1.1/", "192.168.1.1"), Some(MatchKind::ExactHost));
        assert_eq!(kind("http://192.168.1.2/", "http://192.168.1.1"), None);
        assert_eq!(kind("http://localhost:3000/", "http://localhost:8080"), None);
        assert_eq!(kind("http://localhost:3000/", "http://localhost:3000"), Some(MatchKind::ExactHost));
        // a stored address without a port is not "any port"
        assert_eq!(kind("http://localhost:3000/", "localhost"), None);
        assert_eq!(kind("http://localhost:3000/", "http://localhost"), None);
        assert_eq!(kind("http://localhost:3000/", "http://localhost:80"), None);
        assert_eq!(kind("http://127.0.0.1:9999/", "http://127.0.0.1"), None);
        assert_eq!(kind("http://localhost/", "localhost"), Some(MatchKind::ExactHost));
        assert!(!frame_allowed("http://localhost:3000/", "http://localhost/"));
    }

    #[test]
    fn https_entries_are_not_downgraded() {
        assert_eq!(kind("http://good.com/", "https://good.com"), None);
        assert_eq!(kind("http://app.good.com/", "https://good.com"), None);
        // no scheme stored: allowed (the page still needs the http confirmation)
        assert_eq!(kind("http://good.com/", "good.com"), Some(MatchKind::ExactHost));
        assert_eq!(kind("http://good.com/", "http://good.com"), Some(MatchKind::ExactHost));
        assert_eq!(kind("https://good.com/", "http://good.com"), Some(MatchKind::ExactHost));
    }

    #[test]
    fn frame_chains() {
        let top = "https://good.com/";
        let inner = "https://good.com/login";
        assert!(frame_chain_allowed(top, inner, &[]));
        assert!(frame_chain_allowed(top, inner, &["https://good.com".into()]));
        assert!(!frame_chain_allowed(top, inner, &["https://evil.com".into(), "https://good.com".into()]));
        assert!(!frame_chain_allowed(top, inner, &["null".into()]));
    }

    #[test]
    fn origin_strings() {
        assert_eq!(origin_string("http://localhost:3000/x?y").as_deref(), Some("http://localhost:3000"));
        assert_eq!(origin_string("https://Example.com/a").as_deref(), Some("https://example.com"));
        assert_eq!(origin_string("http://[::1]:8080/").as_deref(), Some("http://[::1]:8080"));
        assert_eq!(origin_string("file:///etc/passwd"), None);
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
