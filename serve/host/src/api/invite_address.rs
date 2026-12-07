//! The address an invite is meant for: normalised on the Mac, kept with the invite, and shown to the cloud only as a hash.

// createInvite ignores an address now (people share 6); package I deletes this file with the D1/D3 code that reads it.
#![allow(dead_code, reason = "no caller is left until package I deletes it")]

use super::people::hex;
use crate::remote::crypto;
use anyhow::{Result, bail};

/// What the invite was addressed to. A phone is stored but never proves anything by itself (a text can be forwarded or
/// recycled to another person), so the proof step reads `kind`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    pub kind: Kind,
    /// Trimmed and lowercased for an email; `+` and digits for a phone.
    pub value: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Email,
    Phone,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Email => "email",
            Self::Phone => "phone",
        }
    }
}

const REFUSED: &str = "That isn't an email address or a phone number.";

/// The `address` of a `createInvite`: none when absent or blank, else an email or a phone.
pub fn parse(raw: Option<&str>) -> Result<Option<Address>> {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if raw.contains('@') {
        let value = raw.to_lowercase();
        let ok = value.len() <= 254
            && value.chars().all(|c| !c.is_whitespace() && !c.is_control())
            && value.split_once('@').is_some_and(|(local, domain)| {
                !local.is_empty()
                    && !domain.contains('@')
                    && domain.contains('.')
                    && !domain.starts_with('.')
                    && !domain.ends_with('.')
            });
        if !ok {
            bail!(REFUSED);
        }
        return Ok(Some(Address { kind: Kind::Email, value }));
    }
    // Spaces, dashes, dots and brackets are how people write a number; any other letter or sign is not a number.
    let digits: String =
        raw.strip_prefix('+').unwrap_or(raw).chars().filter(|c| !matches!(c, ' ' | '-' | '.' | '(' | ')')).collect();
    if !(7..=15).contains(&digits.len()) || !digits.chars().all(|c| c.is_ascii_digit()) {
        bail!(REFUSED);
    }
    Ok(Some(Address { kind: Kind::Phone, value: format!("+{digits}") }))
}

/// What the cloud is told: lowercase hex sha256 of the UTF-8 bytes of `kith-invite-addr|` then the normalised address.
pub fn hash(a: &Address) -> String {
    hex(&crypto::sha256(&[&b"kith-invite-addr|"[..], a.value.as_bytes()]))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn one(s: &str) -> Address {
        parse(Some(s)).unwrap().unwrap()
    }

    #[test]
    fn email_is_trimmed_and_lowercased() {
        let a = one("  Ben.Smith@Example.COM ");
        assert_eq!((a.kind, a.value.as_str()), (Kind::Email, "ben.smith@example.com"));
    }

    #[test]
    fn phone_is_kept_as_plus_digits() {
        assert_eq!(one("+61 412 345-678").value, "+61412345678");
        assert_eq!(one("(0412) 345 678").value, "+0412345678");
        assert_eq!(one("+61412345678").kind, Kind::Phone);
    }

    #[test]
    fn blank_is_no_address() {
        assert_eq!(parse(None).unwrap(), None);
        assert_eq!(parse(Some("   ")).unwrap(), None);
    }

    #[test]
    fn junk_is_refused() {
        for bad in [
            "ben",
            "a@b",
            "@x.com",
            "a@@x.com",
            "a b@x.com",
            "12",
            "call me",
            "+1234567890123456",
            "ben@x.",
            "1-800-FLOWERS",
        ] {
            assert!(parse(Some(bad)).is_err(), "{bad}");
        }
    }

    // The same vector sits in serve/cloud/test/invites.test.ts, computed there with another sha256.
    #[test]
    fn hash_matches_the_known_vector() {
        assert_eq!(hash(&one("Ben@Example.com")), "0008ced2ecd13885fefab39b7ef1850756999b952f912e5910754b026cc8cf51");
    }
}
