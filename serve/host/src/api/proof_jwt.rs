//! The address proof of `proveInvite` (guest onboarding D2): a Clerk JWT from the template `kith-host-proof`, checked
//! here on the host, never by the Kith cloud, so the cloud alone can't seat anyone.
//!
//! What counts (Clerk's manual-verification guide): `alg` RS256 and a `kid` of Clerk's JWKS (`<issuer>/.well-known/jwks.json`,
//! fetched from the issuer this host pins, never one the cloud names); `exp` and `nbf` now (a few seconds of slack); `iss`
//! is the pinned issuer; `aud` is [`AUD`]; `azp`, when the token carries one, is one of our own origins (a native app's
//! token may carry none, as `serve/cloud/README.md` says of the cloud's own check). `sub` is checked by the caller against
//! the membership; the address comes from `email` and counts only with `email_verified`.
//!
//! A token with a `sid` is a session token, never a proof: this template has none, and a session token must not be
//! replayable as an address proof either. (The cloud refuses the other direction, template tokens as sessions, because it
//! requires `sid`.)

use anyhow::{Result, anyhow, bail};
use aws_lc_rs::signature::{RSA_PKCS1_2048_8192_SHA256, RsaPublicKeyComponents};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use serde_json::Value;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The `aud` of the Clerk JWT template (dashboard: JWT templates, name `kith-host-proof`). One for the whole instance:
/// a per-computer audience is impossible, so a proof replayed to another Mac still needs a device approved there for the
/// same account.
pub const AUD: &str = "kith-host-proof";

/// Whether an address proof may seat a device by itself ("matched"). Clerk's docs do not say the primary email must be
/// verified, and `email_verified` is "whether the user has a verified email address" (not necessarily the primary one):
/// if an unverified address can be made primary, a matched proof could be forged by typing the invited address into a
/// Clerk account. This was NOT tested on the Clerk dev instance (no dashboard or key access from the build), so it is OFF:
/// every invitee goes through the owner's card ("Ben used your invite"). Turn it on only after that test passes.
pub const MATCHED_PROOF: bool = false;

/// The origins that may appear as `azp`, per issuer: Kith's own web client of that Clerk instance, so the dev origin is
/// not taken under the production issuer.
fn known_azp(issuer: &str) -> &'static [&'static str] {
    match issuer {
        PROD_ISSUER => &["https://kithbot.app"],
        DEV_ISSUER => &["https://kith-web-dev.lykevin890919.workers.dev"],
        #[cfg(test)]
        test_keys::ISSUER => &["https://kithbot.app"],
        _ => &[],
    }
}
const PROD_ISSUER: &str = "https://clerk.kithbot.app";
const DEV_ISSUER: &str = "https://adjusted-starfish-4735.clerk.accounts.dev";
const MAX_TOKEN: usize = 8 * 1024;
const SLACK_S: i64 = 5;
/// How long a fetched key set is trusted, and how soon an unknown `kid` may fetch it again.
const KEYS_FOR: Duration = Duration::from_secs(60 * 60);
const REFETCH_AFTER: Duration = Duration::from_secs(60);

/// What the token proved, once every check passed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proof {
    pub sub: String,
    /// Lowercased, trimmed; None when the token has no `email`.
    pub email: Option<String>,
    pub email_verified: bool,
    /// How they signed in, only when the template says (`provider`): never guessed.
    pub provider: Option<String>,
}

/// Where a token is judged: whose keys, what it must name, and when.
pub struct Policy<'a> {
    pub issuer: &'a str,
    /// Extra origins allowed as `azp` beside [`KNOWN_AZP`].
    pub azp: &'a [String],
    pub now_s: i64,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Jwk {
    pub kid: String,
    #[serde(default)]
    pub kty: String,
    pub n: String,
    pub e: String,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct Jwks {
    #[serde(default)]
    pub keys: Vec<Jwk>,
}

fn part(s: &str) -> Result<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(s.trim_end_matches('=')).map_err(|_| anyhow!("not a token"))
}

/// The `kid` of a token's header, so the right key can be found (and fetched) before the signature is checked.
pub fn kid_of(token: &str) -> Option<String> {
    let header: Value = serde_json::from_slice(&part(token.split('.').next()?).ok()?).ok()?;
    header["kid"].as_str().map(str::to_owned)
}

/// Checks `token` against `keys` and `policy`. Every refusal is the same words: what was wrong is no one's business but the
/// log's.
pub fn verify(token: &str, keys: &Jwks, policy: &Policy<'_>) -> Result<Proof> {
    const REFUSED: &str = "That sign-in couldn't be checked.";
    let refuse = |why: &str| {
        tracing::info!(why, "an address proof was refused");
        anyhow!(REFUSED)
    };
    if token.len() > MAX_TOKEN {
        bail!(REFUSED);
    }
    let mut parts = token.split('.');
    let (Some(head), Some(claims_part), Some(sig_part), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(refuse("not three parts"));
    };
    let header: Value =
        serde_json::from_slice(&part(head).map_err(|_| refuse("header"))?).map_err(|_| refuse("header"))?;
    // Only RS256: never `none`, never a symmetric algorithm keyed by a public value.
    if header["alg"] != "RS256" {
        return Err(refuse("alg"));
    }
    let kid = header["kid"].as_str().ok_or_else(|| refuse("no kid"))?;
    let key = keys
        .keys
        .iter()
        .find(|k| k.kid == kid && (k.kty.is_empty() || k.kty == "RSA"))
        .ok_or_else(|| refuse("unknown key"))?;
    let (modulus, exponent) = (part(&key.n).map_err(|_| refuse("key"))?, part(&key.e).map_err(|_| refuse("key"))?);
    let sig = part(sig_part).map_err(|_| refuse("signature"))?;
    let signed = format!("{head}.{claims_part}");
    RsaPublicKeyComponents { n: modulus.as_slice(), e: exponent.as_slice() }
        .verify(&RSA_PKCS1_2048_8192_SHA256, signed.as_bytes(), &sig)
        .map_err(|_| refuse("signature"))?;

    let claims: Value =
        serde_json::from_slice(&part(claims_part).map_err(|_| refuse("claims"))?).map_err(|_| refuse("claims"))?;
    let exp = claims["exp"].as_i64().ok_or_else(|| refuse("no exp"))?;
    if policy.now_s > exp + SLACK_S {
        return Err(refuse("expired"));
    }
    if claims["nbf"].as_i64().is_some_and(|nbf| policy.now_s + SLACK_S < nbf) {
        return Err(refuse("not yet valid"));
    }
    if claims["iss"].as_str() != Some(policy.issuer) {
        return Err(refuse("issuer"));
    }
    // `aud` may be a string or a list of one.
    let aud_ok = match &claims["aud"] {
        Value::String(a) => a == AUD,
        Value::Array(a) => a.len() == 1 && a[0] == AUD,
        _ => false,
    };
    if !aud_ok {
        return Err(refuse("audience"));
    }
    if claims.get("sid").is_some_and(|s| !s.is_null()) {
        return Err(refuse("a session token"));
    }
    if let Some(azp) = claims["azp"].as_str()
        && !known_azp(policy.issuer).contains(&azp)
        && !policy.azp.iter().any(|a| a == azp)
    {
        return Err(refuse("azp"));
    }
    let sub = claims["sub"].as_str().filter(|s| !s.is_empty()).ok_or_else(|| refuse("no sub"))?;
    let email = claims["email"].as_str().map(|e| e.trim().to_lowercase()).filter(|e| !e.is_empty());
    // Clerk's shortcode may arrive as a bool or as the words "true"/"false".
    let email_verified = match &claims["email_verified"] {
        Value::Bool(b) => *b,
        Value::String(s) => s == "true",
        _ => false,
    };
    let provider = claims["provider"].as_str().map(|p| p.trim().to_owned()).filter(|p| !p.is_empty() && p.len() <= 40);
    Ok(Proof { sub: sub.to_owned(), email, email_verified, provider })
}

/// The issuer this host pins for the cloud it talks to: set for this host (`KITH_SERVE_CLERK_ISSUER`), else the
/// production cloud's, else the dev worker's. Never read from the cloud. None: no proof can be checked here.
pub fn issuer(cloud_url: Option<&str>) -> Option<String> {
    let own = std::env::var("KITH_SERVE_CLERK_ISSUER").ok().map(|v| v.trim().trim_end_matches('/').to_owned());
    if let Some(own) = own.filter(|o| o.starts_with("https://")) {
        return Some(own);
    }
    let url = cloud_url?.trim().trim_end_matches('/');
    if crate::remote::cloud::is_main_cloud(url) {
        return Some(PROD_ISSUER.to_owned());
    }
    let host = reqwest::Url::parse(url).ok()?.host_str()?.to_owned();
    (host.starts_with("kith-cloud-dev.") && host.ends_with(".workers.dev")).then(|| DEV_ISSUER.to_owned())
}

/// Extra origins for `azp` from this host's own environment (`KITH_SERVE_CLERK_AZP`, comma list).
pub fn extra_azp() -> Vec<String> {
    std::env::var("KITH_SERVE_CLERK_AZP")
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().trim_end_matches('/').to_owned())
        .filter(|s| !s.is_empty())
        .collect()
}

struct Cached {
    issuer: String,
    keys: Jwks,
    at: Instant,
}

static CACHE: Mutex<Option<Cached>> = Mutex::new(None);

fn cached(issuer: &str, kid: &str) -> Option<Jwks> {
    let held = CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let c = held.as_ref().filter(|c| c.issuer == issuer)?;
    // A key set that is old, or has no key for this token, is asked for again (rotation), but not more than once a minute.
    let fresh = c.at.elapsed() < KEYS_FOR;
    let knows = c.keys.keys.iter().any(|k| k.kid == kid);
    ((fresh && knows) || c.at.elapsed() < REFETCH_AFTER).then(|| c.keys.clone())
}

#[cfg(test)]
pub fn seed_for_test(issuer: &str, keys: Jwks) {
    *CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
        Some(Cached { issuer: issuer.to_owned(), keys, at: Instant::now() });
}

/// Clerk's key set for `issuer`, from the cache or the issuer's own JWKS URL.
pub async fn keys_for(issuer: &str, kid: &str) -> Result<Jwks> {
    if let Some(k) = cached(issuer, kid) {
        return Ok(k);
    }
    let res = crate::http()
        .get(format!("{issuer}/.well-known/jwks.json"))
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .map_err(|_| anyhow!("Couldn't reach the sign-in service to check your sign-in."))?;
    if !res.status().is_success() {
        bail!("Couldn't reach the sign-in service to check your sign-in.");
    }
    let keys: Jwks = res.json().await.map_err(|_| anyhow!("The sign-in service's keys couldn't be read."))?;
    *CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
        Some(Cached { issuer: issuer.to_owned(), keys: keys.clone(), at: Instant::now() });
    Ok(keys)
}

/// The proof an `idToken` makes, judged now against the issuer this host pins for its cloud.
pub async fn check(store: &crate::store::Store, token: &str) -> Result<Proof> {
    #[cfg(test)]
    let pinned = store.kv_get("test_clerk_issuer");
    #[cfg(not(test))]
    let pinned: Option<String> = None;
    // A token that doesn't hold up is a refusal (403); keys that can't be fetched are an error the app may try again.
    let refuse = |why: String| anyhow::Error::from(crate::api::devices::NotAllowed(why));
    let Some(issuer) = pinned.or_else(|| issuer(crate::remote::cloud::url(store).as_deref())) else {
        return Err(refuse(
            "This computer doesn't know which sign-in service to trust, so it can't check your sign-in.".into(),
        ));
    };
    let kid = kid_of(token).ok_or_else(|| refuse("That sign-in couldn't be checked.".into()))?;
    let keys = keys_for(&issuer, &kid).await?;
    let now_s = crate::store::now_ms() / 1000;
    verify(token, &keys, &Policy { issuer: &issuer, azp: &extra_azp(), now_s }).map_err(|e| refuse(e.to_string()))
}

#[cfg(test)]
pub mod test_keys {
    //! Signed test tokens from a throwaway key, for tests of the proof and everything that calls it.
    use super::*;
    use aws_lc_rs::rand::SystemRandom;
    use aws_lc_rs::rsa::{KeyPair, KeySize};
    use aws_lc_rs::signature::{KeyPair as _, RSA_PKCS1_SHA256};
    use serde_json::json;

    pub const ISSUER: &str = "https://clerk.test.invalid";

    pub struct Signer {
        pub kid: String,
        pair: KeyPair,
    }

    impl Signer {
        pub fn new(kid: &str) -> Self {
            Self { kid: kid.to_owned(), pair: KeyPair::generate(KeySize::Rsa2048).unwrap() }
        }

        pub fn jwks(&self) -> Jwks {
            // The key's PKCS#1 RSAPublicKey: SEQUENCE { INTEGER n, INTEGER e }.
            let (n, e) = rsa_public_key(self.pair.public_key().as_ref());
            Jwks {
                keys: vec![Jwk {
                    kid: self.kid.clone(),
                    kty: "RSA".into(),
                    n: URL_SAFE_NO_PAD.encode(n),
                    e: URL_SAFE_NO_PAD.encode(e),
                }],
            }
        }

        /// A token with these claims (and this `alg`), signed with this key.
        pub fn sign_with(&self, alg: &str, claims: &Value) -> String {
            let head = URL_SAFE_NO_PAD.encode(json!({"alg": alg, "kid": self.kid, "typ": "JWT"}).to_string());
            let body = URL_SAFE_NO_PAD.encode(claims.to_string());
            let signed = format!("{head}.{body}");
            let mut sig = vec![0u8; self.pair.public_modulus_len()];
            self.pair.sign(&RSA_PKCS1_SHA256, &SystemRandom::new(), signed.as_bytes(), &mut sig).unwrap();
            format!("{signed}.{}", URL_SAFE_NO_PAD.encode(sig))
        }

        pub fn sign(&self, claims: &Value) -> String {
            self.sign_with("RS256", claims)
        }
    }

    /// One DER element: its content and what follows it.
    fn element(der: &[u8]) -> (&[u8], &[u8]) {
        let (len, skip) = match der[1] {
            l if l < 0x80 => (usize::from(l), 2),
            0x81 => (usize::from(der[2]), 3),
            _ => (usize::from(u16::from_be_bytes([der[2], der[3]])), 4),
        };
        (&der[skip..skip + len], &der[skip + len..])
    }

    /// `n` and `e` of a PKCS#1 `RSAPublicKey`, without the sign byte.
    fn rsa_public_key(der: &[u8]) -> (&[u8], &[u8]) {
        let (seq, _) = element(der);
        let (n, rest) = element(seq);
        let (e, _) = element(rest);
        (n.strip_prefix(&[0]).unwrap_or(n), e.strip_prefix(&[0]).unwrap_or(e))
    }

    /// Claims of a good proof for `sub` and `email`, valid for a minute from now.
    pub fn good(sub: &str, email: &str) -> Value {
        let now = crate::store::now_ms() / 1000;
        json!({
            "iss": ISSUER, "aud": AUD, "sub": sub, "email": email, "email_verified": true,
            "azp": "https://kithbot.app", "iat": now, "nbf": now - 1, "exp": now + 60,
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::test_keys::{ISSUER, Signer, good};
    use super::*;
    use serde_json::json;

    fn policy() -> Policy<'static> {
        Policy { issuer: ISSUER, azp: &[], now_s: crate::store::now_ms() / 1000 }
    }

    #[test]
    fn a_good_token_proves_who_and_which_address() {
        let s = Signer::new("k1");
        let mut c = good("user_ben", " Ben@Example.com ");
        c["provider"] = "google".into();
        let p = verify(&s.sign(&c), &s.jwks(), &policy()).unwrap();
        assert_eq!(p.sub, "user_ben");
        assert_eq!(p.email.as_deref(), Some("ben@example.com"));
        assert!(p.email_verified);
        assert_eq!(p.provider.as_deref(), Some("google"));
    }

    #[test]
    fn a_token_with_no_azp_is_taken_and_a_foreign_one_is_not() {
        let s = Signer::new("k1");
        let mut c = good("user_ben", "ben@example.com");
        c.as_object_mut().unwrap().remove("azp");
        assert!(verify(&s.sign(&c), &s.jwks(), &policy()).is_ok());
        c["azp"] = "https://evil.example".into();
        assert!(verify(&s.sign(&c), &s.jwks(), &policy()).is_err());
        let own = vec!["https://evil.example".to_owned()];
        assert!(verify(&s.sign(&c), &s.jwks(), &Policy { azp: &own, ..policy() }).is_ok());
    }

    #[test]
    fn an_origin_counts_only_under_its_own_issuer() {
        let s = Signer::new("k1");
        for (issuer, azp, ok) in [
            (PROD_ISSUER, "https://kithbot.app", true),
            (PROD_ISSUER, "https://kith-web-dev.lykevin890919.workers.dev", false),
            (DEV_ISSUER, "https://kith-web-dev.lykevin890919.workers.dev", true),
            (DEV_ISSUER, "https://kithbot.app", false),
        ] {
            let mut c = good("user_ben", "ben@example.com");
            c["iss"] = issuer.into();
            c["azp"] = azp.into();
            let p = Policy { issuer, ..policy() };
            assert_eq!(verify(&s.sign(&c), &s.jwks(), &p).is_ok(), ok, "{issuer} {azp}");
        }
    }

    #[test]
    fn every_other_defect_is_refused() {
        let s = Signer::new("k1");
        let other = Signer::new("k1");
        let now = crate::store::now_ms() / 1000;
        let bad = |c: Value| verify(&s.sign(&c), &s.jwks(), &policy()).is_err();
        let mut c = good("user_ben", "ben@example.com");
        c["exp"] = json!(now - 60);
        assert!(bad(c), "expired");
        let mut c = good("user_ben", "ben@example.com");
        c["nbf"] = json!(now + 600);
        assert!(bad(c), "not yet");
        let mut c = good("user_ben", "ben@example.com");
        c["aud"] = "kith-host:other".into();
        assert!(bad(c), "wrong audience");
        let mut c = good("user_ben", "ben@example.com");
        c["iss"] = "https://clerk.evil.example".into();
        assert!(bad(c), "wrong issuer");
        let mut c = good("user_ben", "ben@example.com");
        c["sid"] = "sess_1".into();
        assert!(bad(c), "a session token");
        let mut c = good("user_ben", "ben@example.com");
        c.as_object_mut().unwrap().remove("exp");
        assert!(bad(c), "no exp");
        // Another key under the same kid, an unsigned token and the wrong algorithm.
        assert!(verify(&other.sign(&good("user_ben", "b@e.co")), &s.jwks(), &policy()).is_err(), "bad signature");
        assert!(verify(&s.sign_with("none", &good("user_ben", "b@e.co")), &s.jwks(), &policy()).is_err(), "alg none");
        assert!(verify(&s.sign_with("HS256", &good("user_ben", "b@e.co")), &s.jwks(), &policy()).is_err(), "alg HS256");
        assert!(verify("a.b", &s.jwks(), &policy()).is_err());
        assert!(verify(&s.sign(&good("user_ben", "b@e.co")), &Jwks::default(), &policy()).is_err(), "unknown kid");
    }

    #[test]
    fn email_verified_is_read_as_a_bool_or_the_words() {
        let s = Signer::new("k1");
        for (v, want) in [(json!(true), true), (json!("true"), true), (json!(false), false), (json!("false"), false)] {
            let mut c = good("user_ben", "b@e.co");
            c["email_verified"] = v;
            assert_eq!(verify(&s.sign(&c), &s.jwks(), &policy()).unwrap().email_verified, want);
        }
        let mut c = good("user_ben", "b@e.co");
        c.as_object_mut().unwrap().remove("email_verified");
        assert!(!verify(&s.sign(&c), &s.jwks(), &policy()).unwrap().email_verified);
    }

    #[test]
    fn the_issuer_comes_from_the_cloud_this_host_is_pinned_to_only() {
        assert_eq!(issuer(Some("https://api.kithbot.app")).as_deref(), Some(PROD_ISSUER));
        assert_eq!(issuer(Some("https://kith-cloud-dev.x.workers.dev/")).as_deref(), Some(DEV_ISSUER));
        assert_eq!(issuer(Some("https://cloud.example.com")), None);
        assert_eq!(issuer(None), None);
    }
}
