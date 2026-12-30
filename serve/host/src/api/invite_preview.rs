//! The preview an invite carries: what the person is being invited to, sealed on this Mac with a key from the invite's
//! token so the cloud only stores it (contract `InviteSealed`; the app and the /i/ page open it with the token from the
//! link). Built from the one invite alone: the owner's and computer's names, the optional note, the expiry, the agents
//! and rooms it grants. Never other people, person ids, folders, the bound address or other invites.

use super::welcome;
use crate::hub::Hub;
use crate::remote::crypto;
use crate::store::BotRow;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use anyhow::{Result, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hkdf::Hkdf;
use kith_wire::cloud::{InvitePreviewContent, InvitePreviewKind, InvitePreviewLevel, InvitePreviewLine, InviteSealed};
use sha2::Sha256;
use std::collections::BTreeMap;

/// The longest note, in characters.
pub const MAX_NOTE: usize = 280;
/// The cloud refuses a larger ciphertext (plaintext plus the 16-byte tag).
const MAX_CT: usize = 4096;
const TAG: usize = 16;

/// The `note` of a `createInvite`: none when absent or blank, else the trimmed text; control characters and over-long
/// text are refused (before anything is made).
pub fn parse_note(raw: Option<&str>) -> Result<Option<String>> {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if raw.chars().any(char::is_control) {
        bail!("The note can't hold line breaks or other control characters.");
    }
    if raw.chars().count() > MAX_NOTE {
        bail!("The note is at most {MAX_NOTE} characters.");
    }
    Ok(Some(raw.to_owned()))
}

/// One agent line per granted agent (member preset works, guest asks) and one group line per room, from the owner's live
/// bots. An agent or room with no live bot is left out: the preview is a courtesy, never a reason to fail an invite.
pub async fn build(
    hub: &Hub,
    agents: &BTreeMap<String, String>,
    rooms: &[String],
    note: Option<&str>,
    expires_at: i64,
) -> InvitePreviewContent {
    let bots = hub.store.bots().unwrap_or_default();
    let agent_bot = |id: &str| -> Option<&BotRow> {
        bots.iter().find(|r| {
            r.is_hq_live()
                && r.config.person.is_none()
                && !r.config.is_group()
                && r.config.hq_agent.as_deref() == Some(id)
        })
    };
    let mut items = vec![];
    for (agent, role) in agents {
        let Some(row) = agent_bot(agent) else { continue };
        let level = if role == "member" { InvitePreviewLevel::Work } else { InvitePreviewLevel::Ask };
        items.push(InvitePreviewLine {
            kind: InvitePreviewKind::Agent,
            name: row.config.name.clone(),
            level: Some(level),
            line: welcome::one_line(&row.config.description),
        });
    }
    for room in rooms {
        let Some(group) = bots.iter().find(|r| &r.config.id == room && r.is_hq_live() && r.config.is_group()) else {
            continue;
        };
        let names: Vec<&str> = crate::chat::room_people::room_agents(&hub.store, room)
            .unwrap_or_default()
            .iter()
            .filter_map(|a| agent_bot(a).map(|r| r.config.name.as_str()))
            .collect();
        items.push(InvitePreviewLine {
            kind: InvitePreviewKind::Group,
            name: group.config.name.clone(),
            level: None,
            line: welcome::one_line(&names.join(", ")),
        });
    }
    let owner = match agents.keys().next() {
        Some(a) => hub.owner_name(a).await,
        None => None,
    };
    InvitePreviewContent {
        v: 1,
        owner_name: owner.unwrap_or_default(),
        computer_name: crate::service::host_name(),
        note: note.map(str::to_owned),
        expires_at,
        items,
        photos: hub.cloud.photos_work().then_some(true),
    }
}

/// Seals `content` for the invite, trimmed to fit the cloud's limit: the last items go first, then the note. None only
/// when even that can't fit (a preview is a courtesy; the caller posts the invite without one).
pub fn seal(token: &str, invite_id: &str, computer_id: &str, content: &InvitePreviewContent) -> Option<InviteSealed> {
    seal_with(token, invite_id, computer_id, &crypto::random::<12>(), content)
}

fn seal_with(
    token: &str,
    invite_id: &str,
    computer_id: &str,
    nonce: &[u8; 12],
    content: &InvitePreviewContent,
) -> Option<InviteSealed> {
    let mut c = content.clone();
    let fits = |c: &InvitePreviewContent| serde_json::to_vec(c).ok().filter(|p| p.len() + TAG <= MAX_CT);
    let plain = loop {
        if let Some(p) = fits(&c) {
            break p;
        }
        if c.items.pop().is_none() {
            // Only the note is left to give up.
            c.note.take()?;
        }
    };
    let key = key_for(token, invite_id);
    let cipher = Aes256Gcm::new(&key.into());
    let aad = format!("{computer_id}/{invite_id}");
    let ct = cipher.encrypt(&Nonce::from(*nonce), Payload { msg: &plain, aad: aad.as_bytes() }).ok()?;
    Some(InviteSealed { nonce: STANDARD.encode(nonce), ct: STANDARD.encode(ct) })
}

/// What the app does with a link: opens a sealed preview with the token. Tests only.
#[cfg(test)]
pub(super) fn open(token: &str, invite_id: &str, computer_id: &str, s: &InviteSealed) -> Option<Vec<u8>> {
    let aad = format!("{computer_id}/{invite_id}");
    Aes256Gcm::new(&key_for(token, invite_id).into())
        .decrypt(
            &Nonce::try_from(STANDARD.decode(&s.nonce).ok()?.as_slice()).ok()?,
            Payload { msg: &STANDARD.decode(&s.ct).ok()?, aad: aad.as_bytes() },
        )
        .ok()
}

fn key_for(token: &str, invite_id: &str) -> [u8; 32] {
    let mut key = [0u8; 32];
    Hkdf::<Sha256>::new(Some(invite_id.as_bytes()), token.as_bytes())
        .expand(b"kith invite preview v1", &mut key)
        .expect("32 bytes is a valid HKDF-SHA256 length");
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONCE: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];

    fn line(n: usize) -> InvitePreviewLine {
        InvitePreviewLine {
            kind: InvitePreviewKind::Agent,
            name: format!("agent-{n}"),
            level: Some(InvitePreviewLevel::Ask),
            line: "x".repeat(140),
        }
    }

    // The expected value was made with Node's crypto (HKDF-SHA256 + AES-256-GCM), not with this code: it pins the key
    // derivation, the AAD and the ct||tag layout the app and the /i/ page read.
    #[test]
    fn a_fixed_nonce_gives_the_value_an_independent_implementation_made() {
        let content =
            InvitePreviewContent { v: 1, owner_name: "Kai".into(), note: Some("hi".into()), ..Default::default() };
        let plain = serde_json::to_string(&content).unwrap();
        assert_eq!(plain, r#"{"v":1,"ownerName":"Kai","computerName":"","note":"hi","expiresAt":0,"items":[]}"#);
        let sealed = seal_with("tok-AbC_123", "inv_00ff", "cmp_9z", &NONCE, &content).unwrap();
        assert_eq!(sealed.nonce, "AAECAwQFBgcICQoL");
        assert_eq!(sealed.ct, KAT_CT);
    }

    #[test]
    fn a_wrong_token_invite_or_computer_fails_to_open() {
        let content = InvitePreviewContent { v: 1, owner_name: "Kai".into(), ..Default::default() };
        let s = seal_with("tok", "inv_1", "cmp", &NONCE, &content).unwrap();
        assert!(open("tok", "inv_1", "cmp", &s).is_some());
        assert!(open("tok2", "inv_1", "cmp", &s).is_none());
        assert!(open("tok", "inv_2", "cmp", &s).is_none());
        assert!(open("tok", "inv_1", "other", &s).is_none());
    }

    #[test]
    fn a_big_preview_drops_trailing_items_then_the_note_and_still_fits() {
        let content = InvitePreviewContent {
            v: 1,
            owner_name: "Kai".into(),
            note: Some("n".repeat(MAX_NOTE)),
            items: (0..60).map(line).collect(),
            ..Default::default()
        };
        let s = seal_with("tok", "inv_1", "cmp", &NONCE, &content).unwrap();
        assert!(STANDARD.decode(&s.ct).unwrap().len() <= MAX_CT);
        let got: InvitePreviewContent = serde_json::from_slice(&open("tok", "inv_1", "cmp", &s).unwrap()).unwrap();
        assert!(!got.items.is_empty() && got.items.len() < 60);
        assert_eq!(got.items[0].name, "agent-0");
        assert_eq!(got.note.as_deref(), Some(&*"n".repeat(MAX_NOTE)), "the note outlives the items");
        // The photos flag is part of what has to fit, and is not what gives way.
        let content = InvitePreviewContent { photos: Some(true), ..content };
        let s = seal_with("tok", "inv_1", "cmp", &NONCE, &content).unwrap();
        assert!(STANDARD.decode(&s.ct).unwrap().len() <= MAX_CT);
        let got: InvitePreviewContent = serde_json::from_slice(&open("tok", "inv_1", "cmp", &s).unwrap()).unwrap();
        assert_eq!((got.photos, got.v), (Some(true), 1));
    }

    #[test]
    fn a_preview_that_cannot_fit_even_bare_has_no_seal() {
        let content = InvitePreviewContent { v: 1, owner_name: "k".repeat(5000), ..Default::default() };
        assert!(seal_with("tok", "inv_1", "cmp", &NONCE, &content).is_none());
    }

    #[test]
    fn the_note_is_trimmed_bounded_and_free_of_control_characters() {
        assert_eq!(parse_note(None).unwrap(), None);
        assert_eq!(parse_note(Some("  ")).unwrap(), None);
        assert_eq!(parse_note(Some("  hello ")).unwrap().as_deref(), Some("hello"));
        assert!(parse_note(Some("a\nb")).is_err());
        assert!(parse_note(Some("a\u{7}b")).is_err());
        assert!(parse_note(Some(&"x".repeat(MAX_NOTE))).is_ok());
        assert!(parse_note(Some(&"x".repeat(MAX_NOTE + 1))).is_err());
    }

    #[test]
    fn the_sealed_content_has_no_person_ids_or_addresses() {
        let content =
            InvitePreviewContent { v: 1, owner_name: "Kai".into(), items: vec![line(1)], ..Default::default() };
        let json = serde_json::to_string(&content).unwrap();
        for banned in ["personId", "person_id", "email", "address", "addrHash", "inviteId", "cwd"] {
            assert!(!json.contains(banned), "{banned}");
        }
    }

    const KAT_CT: &str = "0xDDbNK3qAtRKQFJWapvjtwvNclsOZov8kqkkizQaxA1fMYYwAOdi2Dy93MQyc4xw1Lu1I79wv4f4e4goZQ1Ccs5/IF8LWWtpegOAlWJRndL2yvWSe5NU67yGxDwk1Br";
}
