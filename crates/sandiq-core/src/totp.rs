//! TOTP (RFC 6238) codes from the secret stored in an entry.
//!
//! Reads the `otp` field (`otpauth://totp/...`, as KeePassXC 2.6+ and KeePassDX
//! write it) and the older KeePassXC pair `TOTP Seed` / `TOTP Settings`.

use hmac::{Hmac, KeyInit, Mac};
use keepass::db::Entry;
use url::Url;
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::error::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Algorithm {
    Sha1,
    Sha256,
    Sha512,
}

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct Totp {
    secret: Vec<u8>,
    #[zeroize(skip)]
    pub algorithm: Algorithm,
    pub digits: u32,
    pub period: u64,
}

impl std::fmt::Debug for Totp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Totp")
            .field("algorithm", &self.algorithm)
            .field("digits", &self.digits)
            .field("period", &self.period)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Code {
    pub code: String,
    /// Seconds until the code changes.
    pub remaining: u64,
    pub period: u64,
}

/// Decodes base32 leniently: any case, spaces, dashes and missing padding.
pub fn decode_base32(s: &str) -> Option<Vec<u8>> {
    let cleaned: String = s
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-' && *c != '=')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if cleaned.is_empty() {
        return None;
    }
    base32::decode(base32::Alphabet::Rfc4648 { padding: false }, &cleaned)
}

impl Totp {
    pub fn new(secret_base32: &str, algorithm: Algorithm, digits: u32, period: u64) -> Result<Self> {
        let secret = decode_base32(secret_base32).ok_or_else(|| Error::Totp("секрет не в формате base32".into()))?;
        if !(6..=10).contains(&digits) {
            return Err(Error::Totp("число цифр должно быть от 6 до 10".into()));
        }
        if period == 0 || period > 3600 {
            return Err(Error::Totp("неверный период".into()));
        }
        Ok(Totp {
            secret,
            algorithm,
            digits,
            period,
        })
    }

    /// Parses an `otpauth://totp/...` URI, or a bare base32 secret (30 s, 6 digits, SHA-1).
    pub fn parse(s: &str) -> Result<Self> {
        let s = s.trim();
        if !s.to_ascii_lowercase().starts_with("otpauth://") {
            return Totp::new(s, Algorithm::Sha1, 6, 30);
        }
        let url = Url::parse(s).map_err(|_| Error::Totp("неверная ссылка otpauth://".into()))?;
        if url.host_str().map(|h| h.to_ascii_lowercase()) != Some("totp".into()) {
            return Err(Error::Totp("поддерживается только TOTP".into()));
        }
        let mut secret = None;
        let mut algorithm = Algorithm::Sha1;
        let mut digits = 6;
        let mut period = 30;
        for (k, v) in url.query_pairs() {
            match k.to_ascii_lowercase().as_str() {
                "secret" => secret = Some(v.to_string()),
                "algorithm" => {
                    algorithm = match v.to_ascii_uppercase().as_str() {
                        "SHA1" => Algorithm::Sha1,
                        "SHA256" => Algorithm::Sha256,
                        "SHA512" => Algorithm::Sha512,
                        _ => return Err(Error::Totp("неизвестный алгоритм".into())),
                    }
                }
                "digits" => digits = v.parse().map_err(|_| Error::Totp("неверное число цифр".into()))?,
                "period" => period = v.parse().map_err(|_| Error::Totp("неверный период".into()))?,
                _ => {}
            }
        }
        let secret = secret.ok_or_else(|| Error::Totp("в ссылке нет secret".into()))?;
        Totp::new(&secret, algorithm, digits, period)
    }

    /// KeePassXC before 2.6: `TOTP Seed` + `TOTP Settings` ("30;6", "30;8", "30;S" for Steam).
    fn from_legacy(seed: &str, settings: Option<&str>) -> Result<Self> {
        let mut period = 30;
        let mut digits = 6;
        if let Some(settings) = settings {
            let mut parts = settings.split(';');
            if let Some(p) = parts.next() {
                period = p.trim().parse().unwrap_or(30);
            }
            if let Some(d) = parts.next() {
                if d.trim() == "S" {
                    return Err(Error::Totp("коды Steam не поддерживаются".into()));
                }
                digits = d.trim().parse().unwrap_or(6);
            }
        }
        Totp::new(seed, Algorithm::Sha1, digits, period)
    }

    pub fn code_at(&self, unix_time: u64) -> Code {
        let counter = unix_time / self.period;
        let msg = counter.to_be_bytes();
        let hash: Vec<u8> = match self.algorithm {
            Algorithm::Sha1 => hmac_digest::<Hmac<sha1::Sha1>>(&self.secret, &msg),
            Algorithm::Sha256 => hmac_digest::<Hmac<sha2::Sha256>>(&self.secret, &msg),
            Algorithm::Sha512 => hmac_digest::<Hmac<sha2::Sha512>>(&self.secret, &msg),
        };
        let offset = (hash[hash.len() - 1] & 0x0f) as usize;
        let bin = ((hash[offset] as u32 & 0x7f) << 24)
            | ((hash[offset + 1] as u32) << 16)
            | ((hash[offset + 2] as u32) << 8)
            | (hash[offset + 3] as u32);
        let modulus = 10u64.pow(self.digits);
        let value = bin as u64 % modulus;
        Code {
            code: format!("{:0width$}", value, width = self.digits as usize),
            remaining: self.period - (unix_time % self.period),
            period: self.period,
        }
    }

    pub fn code_now(&self) -> Code {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        self.code_at(now)
    }
}

fn hmac_digest<M: Mac + KeyInit>(key: &[u8], msg: &[u8]) -> Vec<u8> {
    let mut mac = <M as KeyInit>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(msg);
    mac.finalize().into_bytes().to_vec()
}

/// The TOTP settings of an entry as an `otpauth://` URI, if it has any.
pub fn otp_uri_of(entry: &Entry) -> Option<String> {
    if let Some(v) = entry.get(crate::model::FIELD_OTP) {
        if !v.trim().is_empty() {
            return Some(v.trim().to_string());
        }
    }
    let seed = entry.get("TOTP Seed")?;
    let totp = Totp::from_legacy(seed, entry.get("TOTP Settings")).ok()?;
    Some(format!(
        "otpauth://totp/{}?secret={}&period={}&digits={}",
        urlencode(entry.get_title().unwrap_or("entry")),
        base32::encode(base32::Alphabet::Rfc4648 { padding: false }, &totp.secret),
        totp.period,
        totp.digits
    ))
}

/// A 2FA secret ready for the `otp` field: an `otpauth://totp/` URI stays as
/// it is, a bare base32 secret becomes `otpauth://totp/<label>?secret=…`
/// (30 s, 6 digits, SHA-1 — what authenticator apps assume).
pub fn uri_for(s: &str, label: &str) -> Result<String> {
    let s = s.trim();
    Totp::parse(s)?;
    if s.to_ascii_lowercase().starts_with("otpauth://") {
        return Ok(s.to_string());
    }
    let secret: String = s
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-' && *c != '=')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let label = if label.trim().is_empty() { "Sandiq" } else { label.trim() };
    Ok(format!("otpauth://totp/{}?secret={secret}", urlencode(label)))
}

fn urlencode(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

pub fn totp_of(entry: &Entry) -> Result<Totp> {
    let uri = otp_uri_of(entry).ok_or_else(|| Error::Totp("у записи нет 2FA".into()))?;
    Totp::parse(&uri)
}

#[cfg(test)]
mod tests {
    use super::*;

    // RFC 6238 appendix B test vectors (seed "12345678901234567890" etc.)
    #[test]
    fn rfc6238_vectors() {
        let sha1 = base32::encode(base32::Alphabet::Rfc4648 { padding: false }, b"12345678901234567890");
        let sha256 = base32::encode(
            base32::Alphabet::Rfc4648 { padding: false },
            b"12345678901234567890123456789012",
        );
        let sha512 = base32::encode(
            base32::Alphabet::Rfc4648 { padding: false },
            b"1234567890123456789012345678901234567890123456789012345678901234",
        );
        let t1 = Totp::new(&sha1, Algorithm::Sha1, 8, 30).unwrap();
        let t256 = Totp::new(&sha256, Algorithm::Sha256, 8, 30).unwrap();
        let t512 = Totp::new(&sha512, Algorithm::Sha512, 8, 30).unwrap();
        for (time, c1, c256, c512) in [
            (59u64, "94287082", "46119246", "90693936"),
            (1111111109, "07081804", "68084774", "25091201"),
            (1234567890, "89005924", "91819424", "93441116"),
            (20000000000, "65353130", "77737706", "47863826"),
        ] {
            assert_eq!(t1.code_at(time).code, c1);
            assert_eq!(t256.code_at(time).code, c256);
            assert_eq!(t512.code_at(time).code, c512);
        }
    }

    #[test]
    fn parses_uri_and_lenient_secret() {
        let t = Totp::parse("otpauth://totp/GitHub:octo?secret=jbsw y3dp ehpk 3pxp&issuer=GitHub").unwrap();
        assert_eq!(t.digits, 6);
        assert_eq!(t.period, 30);
        assert_eq!(t.algorithm, Algorithm::Sha1);
        // unpadded secret whose length is not a multiple of 8
        assert!(Totp::parse("otpauth://totp/x?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY").is_ok());
        assert!(Totp::parse("otpauth://hotp/x?secret=GEZDGNBV").is_err());
        assert!(Totp::parse("not base32 !!!").is_err());
    }

    #[test]
    fn remaining_seconds() {
        let t = Totp::parse("JBSWY3DPEHPK3PXP").unwrap();
        assert_eq!(t.code_at(60).remaining, 30);
        assert_eq!(t.code_at(89).remaining, 1);
    }
}
