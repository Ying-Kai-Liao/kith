//! The profile photos of the owner and the members, kept on this computer to show the people in their rooms. A pull
//! names each photo by hash; the bytes are fetched afterwards, on their own task, and kept only when they are what the
//! hash says. A photo decides nothing about access, and no failure here reaches the pull.
//!
//! Log lines here carry a fixed reason only: a request error names the cloud's address.

use crate::chat::files::digest_hex;
use crate::hub::Hub;
use crate::remote::cloud::{self, Owner};
use crate::remote::crypto;
use crate::remote::members::Listed;
use crate::store::{PHOTO_OWNER, Photo};
use reqwest::Method;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

/// The cloud's own limit (`PHOTO_MAX_BYTES`), decoded.
const MAX_BYTES: usize = 100 * 1024;
/// The most of an answer that is read: the bytes in base64url and the JSON round them. Enforced while reading, so what
/// `Content-Length` says (or doesn't) makes no difference.
const MAX_BODY: usize = MAX_BYTES.div_ceil(3) * 4 + 256;
const TIMEOUT: Duration = Duration::from_secs(15);

/// Records what the pull just applied, then fetches what is named and not held. `owner` is the one the pull trusts;
/// while an owner change is `held` the pinned owner's photo stays as it is, and the other account's is never taken.
pub fn after_pull(hub: &Hub, base: &str, listed: Option<&[Listed]>, owner: Option<&Owner>, held: bool) {
    let changed = apply(hub, listed, owner, held);
    let Some(shared) = hub.shared() else { return };
    let base = base.to_owned();
    tokio::spawn(async move { fetch(&shared, &base, changed).await });
}

/// The synchronous half: names, and drops what is no longer wanted. Whether a held photo went.
fn apply(hub: &Hub, listed: Option<&[Listed]>, owner: Option<&Owner>, held: bool) -> bool {
    let mut changed = false;
    let mut done = |r: anyhow::Result<bool>| match r {
        Ok(went) => changed |= went,
        Err(e) => tracing::warn!(error = format!("{e:#}"), "couldn't keep what the cloud says of a photo"),
    };
    if !held {
        match owner {
            None => done(hub.store.photo_drop(PHOTO_OWNER)),
            Some(o) => {
                if hub.store.photo_owner_account().is_some_and(|a| a != o.user_id) {
                    done(hub.store.photo_drop(PHOTO_OWNER));
                }
                match &o.photo {
                    Some(None) => done(hub.store.photo_drop(PHOTO_OWNER)),
                    Some(Some(hash)) if is_hash(hash) => {
                        done(hub.store.photo_name(PHOTO_OWNER, Some(&o.user_id), hash));
                    }
                    // A cloud from before photos says nothing, and a hash of another shape is none: leave what is held.
                    None | Some(Some(_)) => {}
                }
            }
        }
    }
    let Some(listed) = listed else { return changed };
    // By person: one held under two memberships takes the first that names a photo, the same on every pull.
    let mut listed: Vec<&Listed> = listed.iter().collect();
    listed.sort_by(|a, b| a.membership_id.cmp(&b.membership_id));
    let mut named: BTreeMap<String, Option<Option<&str>>> = BTreeMap::new();
    for m in listed {
        let Some(person) = hub.store.person_of_membership(&m.membership_id) else { continue };
        let entry = named.entry(person).or_default();
        if !matches!(entry, Some(Some(_)))
            && let Some(photo) = &m.photo
        {
            *entry = Some(photo.as_deref());
        }
    }
    // A paused person is as good as unlisted: the clean-up below takes what is held of them.
    named.retain(|person, _| !hub.store.is_suspended(person));
    for (person, photo) in &named {
        match photo {
            Some(None) => done(hub.store.photo_drop(person)),
            Some(Some(hash)) if is_hash(hash) => done(hub.store.photo_name(person, None, hash)),
            None | Some(Some(_)) => {}
        }
    }
    // Gone from the computer, or paused.
    for person in hub.store.photo_people() {
        if !named.contains_key(&person) {
            done(hub.store.photo_drop(&person));
        }
    }
    changed
}

/// Fetches what is named and not held, then tells the apps once if anything came or went (`changed`). A fetch that
/// fails is tried again after a later pull, never in a loop.
pub async fn fetch(hub: &Arc<Hub>, base: &str, mut changed: bool) {
    let _one = hub.cloud.photos.lock().await;
    for hash in hub.store.photo_wanted() {
        let photo = match hub.store.photo_by_hash(&hash) {
            Some(photo) => photo,
            None => match read(hub, base, &hash).await {
                Ok(photo) => photo,
                Err(why) => {
                    tracing::warn!(why, "couldn't keep a profile photo");
                    continue;
                }
            },
        };
        match hub.store.photo_keep(&hash, &photo) {
            Ok(kept) => changed |= kept,
            Err(e) => tracing::warn!(error = format!("{e:#}"), "couldn't keep a profile photo"),
        }
    }
    if changed {
        resync(hub);
    }
}

/// The owner changed on this computer (confirmed as another account, or unregistered): the previous one's photo goes,
/// whether or not the pull that follows gets through.
pub fn owner_is(hub: &Hub, account: Option<&str>) {
    if hub.store.photo_owner_account().is_some_and(|a| account != Some(a.as_str())) {
        match hub.store.photo_drop(PHOTO_OWNER) {
            Ok(true) => resync(hub),
            Ok(false) => {}
            Err(e) => tracing::warn!(error = format!("{e:#}"), "couldn't delete the previous owner's photo"),
        }
    }
}

/// Photos are read at each read, so the apps only have to read again; no entry's rev moves. No stream is fine.
fn resync(hub: &Hub) {
    let _ = hub.events.send(json!({"type": "resync"}));
}

fn is_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// `GET /v1/host/photos/{hash}`, signed as every host call is. Not `cloud::call`, which reads a whole body.
async fn read(hub: &Hub, base: &str, hash: &str) -> Result<Photo, &'static str> {
    let path = kith_wire::cloud::path::host_photo(hash);
    let authority = cloud::authority(base).map_err(|_| "no cloud address")?;
    let sig = hub.identity.sign_request(Method::GET.as_str(), &authority, &path, &[]);
    let mut res = crate::http()
        .get(format!("{base}{path}"))
        .header(crypto::Labels::Kith.sig_header(), sig)
        .timeout(TIMEOUT)
        .send()
        .await
        .map_err(|_| "the cloud is unreachable")?;
    if !res.status().is_success() {
        return Err("the cloud didn't give it");
    }
    let mut body = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|_| "the answer broke off")? {
        if body.len() + chunk.len() > MAX_BODY {
            return Err("too big");
        }
        body.extend_from_slice(&chunk);
    }
    check(hash, &body)
}

/// The photo an answer holds, when it is one of the three kinds, small enough, what it says it is and what was asked
/// for. Kept exactly as it came: nothing is re-encoded here.
fn check(hash: &str, body: &[u8]) -> Result<Photo, &'static str> {
    let answer: kith_wire::cloud::ProfilePhoto = serde_json::from_slice(body).map_err(|_| "unreadable")?;
    let data = crypto::unb64(&answer.data).map_err(|_| "unreadable")?;
    if data.len() > MAX_BYTES {
        return Err("too big");
    }
    let kind = sniff(&data).ok_or("not a kind of picture that is kept")?;
    if answer.r#type != kind {
        return Err("not the kind it says it is");
    }
    if digest_hex(&crypto::sha256(&[&data])) != hash {
        return Err("not the photo that was asked for");
    }
    Ok(Photo { kind: answer.r#type, data })
}

fn sniff(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

#[cfg(test)]
mod tests;
