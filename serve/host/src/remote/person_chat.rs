//! This Mac's person chats (designs/2026-11-24-app-to-design/phase4a-build §4.4): it collects whatever the cloud queued
//! for this computer, keeps the whole history in serve.db (so the owner's new phone can be filled from it), and sends what
//! the owner types on the desktop.
//!
//! Collect is commit-then-ack: every message of a batch is opened, ONE serve.db transaction stores the batch, and only
//! after it commits does the cloud hear `ack`. A crash between the two collects the batch again, and `INSERT OR IGNORE`
//! makes that harmless. A message that doesn't open is kept as `bad` with its envelope and acked, so one bad row never
//! blocks the queue. A message this Mac cannot judge yet (a contact it has not pulled, or no directory to check the
//! sender against) is left queued and tried again; the cloud keeps it 30 days.
//!
//! Nothing here goes through `Hub::add_entry`, and nothing here touches `sync_lease`: a message is not a change of who
//! may do what, so it must not hold the sync lease the way `cloud.changed` does.

use super::cloud;
use crate::api::UserError;
use crate::hub::Hub;
use crate::store::{PC_BAD, PC_OK, PcMessage, now_ms};
use anyhow::{Context, Result, anyhow, bail};
use kith_wire::cloud::{
    ContactDirectory, HostState, PcAck, PcInbox, PcInboxItem, PcRecipient, PcSend, PcSendStatus, PcSent, path,
};
use kith_wire::crypto::{b64, unb64, unb64_n};
use kith_wire::pc::{self, Envelope, Recipient, SealTo};
use reqwest::Method;
use serde_json::{Value, json};
use std::sync::Arc;

/// One collect at a time: a `pc.new` that lands while one runs waits, then collects what arrived meanwhile.
static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// The cloud takes at most this many ids in one ack.
const ACK_MAX: usize = 90;
/// Pages a single collect reads (100 messages each); the rest waits for the next one.
const MAX_PAGES: usize = 50;
/// The largest body a message may carry (the cloud's limit is 64 KiB on the sealed text).
const MAX_PLAINTEXT: usize = 48 * 1024;
const SEND_TRIES: usize = 4;

/// The recipient key this computer is sealed under.
fn recipient_key(hub: &Hub) -> String {
    format!("computer:{}", hub.identity.computer_id())
}

fn owner_uid(hub: &Hub) -> Option<String> {
    hub.cloud.status().owner.map(|o| o.user_id)
}

/// The sign keys of an account's devices and computers in a directory: who a message may come from.
fn keys_of(dir: &ContactDirectory, user_id: &str) -> Vec<String> {
    dir.devices
        .iter()
        .filter(|d| d.user_id == user_id)
        .map(|d| d.key.clone())
        .chain(dir.computers.iter().filter(|m| m.user_id == user_id).map(|m| m.sign_key.clone()))
        .collect()
}

/// The account (and device name) a sign key belongs to in a directory.
fn who_is(dir: &ContactDirectory, key: &str) -> Option<(String, Option<String>)> {
    dir.devices
        .iter()
        .find(|d| d.key == key)
        .map(|d| (d.user_id.clone(), Some(d.name.clone())))
        .or_else(|| dir.computers.iter().find(|m| m.sign_key == key).map(|m| (m.user_id.clone(), None)))
}

enum Judged {
    /// Can't tell yet: leave it queued.
    Later,
    /// The sender's key isn't in the directory this Mac has: a device added since the last pull, or not a sender at all.
    UnknownSender,
    /// Opened, or kept bad: store it and ack.
    Row(PcMessage),
}

fn bad(item: &PcInboxItem, device: Option<String>) -> PcMessage {
    PcMessage {
        msg_id: item.msg_id.clone(),
        contact_id: item.contact_id.clone(),
        epoch: item.epoch,
        sender_user_id: item.sender_user_id.clone(),
        sender_key: item.sender_key.clone(),
        sender_device: device,
        // The envelope as the cloud sent it, so a later version that can read it still can.
        plaintext: serde_json::to_string(item).unwrap_or_default(),
        sent_at: item.created_at,
        received_at: now_ms(),
        state: PC_BAD.to_owned(),
    }
}

fn open_item(hub: &Hub, item: &PcInboxItem, directory: &[String]) -> Result<Vec<u8>> {
    let env = Envelope {
        contact_id: item.contact_id.clone(),
        epoch: u64::try_from(item.epoch).map_err(|_| anyhow!("epoch"))?,
        msg_id: item.msg_id.clone(),
        sender_key: item.sender_key.clone(),
        ct: unb64(&item.ct)?,
        sig: unb64_n(&item.sig)?,
        rhash: unb64_n(&item.recipients_hash)?,
        recipients: vec![Recipient { r: recipient_key(hub), epk: unb64_n(&item.epk)?, wrap: unb64(&item.wrap)? }],
    };
    Ok(pc::open(&recipient_key(hub), &hub.identity.box_secret, &env, directory)?)
}

/// What to do with one inbox row.
fn judge(hub: &Hub, item: &PcInboxItem) -> Judged {
    if hub.store.contact_by_id(&item.contact_id).is_none() {
        return Judged::Later;
    }
    let Some(dir) = hub.store.contact_meta(&item.contact_id).directory else { return Judged::Later };
    let Some((sender, device)) = who_is(&dir, &item.sender_key) else { return Judged::UnknownSender };
    let contact = hub.store.contact_by_id(&item.contact_id);
    // A message of this contact comes from the other account or from the owner's own devices, and the cloud's word for
    // whose it is agrees with the directory.
    let from_pair = contact.as_ref().is_some_and(|c| sender == c.user_id) || owner_uid(hub).as_deref() == Some(&sender);
    if !from_pair || sender != item.sender_user_id {
        return Judged::Row(bad(item, device));
    }
    // Only the sender's own account's keys count: a key of the other account vouches for nothing here.
    let opened = open_item(hub, item, &keys_of(&dir, &sender));
    let plaintext = match opened {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!(
                error = format!("{e:#}"),
                msg_id = item.msg_id,
                "a person-chat message didn't open; kept as unreadable"
            );
            return Judged::Row(bad(item, device));
        }
    };
    let Some(text) =
        String::from_utf8(plaintext).ok().filter(|t| serde_json::from_str::<Value>(t).is_ok_and(|v| v.is_object()))
    else {
        return Judged::Row(bad(item, device));
    };
    Judged::Row(PcMessage {
        msg_id: item.msg_id.clone(),
        contact_id: item.contact_id.clone(),
        epoch: item.epoch,
        sender_user_id: sender,
        sender_key: item.sender_key.clone(),
        sender_device: device,
        plaintext: text,
        sent_at: item.created_at,
        received_at: now_ms(),
        state: PC_OK.to_owned(),
    })
}

/// Reads the directories the cloud lists now, for what the mirror already holds.
async fn refresh_directories(hub: &Hub) -> Result<()> {
    let base = cloud::base(hub)?;
    let v = cloud::call(hub, &base, Method::GET, path::HOST_STATE, None).await?;
    let state: HostState = serde_json::from_value(v).context("reading the cloud state")?;
    if let Some(contacts) = state.contacts {
        hub.store.put_directories(&contacts)?;
    }
    Ok(())
}

/// Collects what the cloud queued for this computer. Returns how many messages are new here.
pub async fn collect(hub: &Arc<Hub>) -> Result<usize> {
    let _one = ONE.lock().await;
    if owner_uid(hub).is_none() {
        return Ok(0);
    }
    let base = cloud::base(hub)?;
    let mut refreshed = false;
    let mut after: Option<String> = None;
    let mut fresh_total = 0;
    for _ in 0..MAX_PAGES {
        let at = match &after {
            Some(a) => format!("{}?after={a}", path::HOST_PC_INBOX),
            None => path::HOST_PC_INBOX.to_owned(),
        };
        let inbox: PcInbox = serde_json::from_value(cloud::call(hub, &base, Method::GET, &at, None).await?)
            .context("reading the inbox")?;
        let mut batch = Vec::with_capacity(inbox.messages.len());
        for item in &inbox.messages {
            let judged = match judge(hub, item) {
                Judged::UnknownSender if !refreshed => {
                    // A device added since the last pull: look once, then judge again.
                    refreshed = true;
                    match refresh_directories(hub).await {
                        Ok(()) => judge(hub, item),
                        Err(e) => {
                            tracing::warn!(error = format!("{e:#}"), "couldn't refresh the contact directories");
                            Judged::Later
                        }
                    }
                }
                other => other,
            };
            match judged {
                Judged::Row(m) => batch.push(m),
                Judged::UnknownSender => batch.push(bad(item, None)),
                Judged::Later => {}
            }
        }
        // Commit first, then tell the cloud: it drops what it is told of, so only what is durable is.
        let fresh = hub.store.store_collected(&batch).context("couldn't keep the collected messages")?;
        for chunk in batch.chunks(ACK_MAX) {
            let ack = PcAck { msg_ids: chunk.iter().map(|m| m.msg_id.clone()).collect() };
            cloud::call(hub, &base, Method::POST, path::HOST_PC_ACK, Some(&serde_json::to_value(ack)?)).await?;
        }
        for m in batch.iter().filter(|m| fresh.contains(&m.msg_id)) {
            announce(hub, &m.contact_id, &m.msg_id);
            route_share(hub, m).await;
        }
        fresh_total += fresh.len();
        match inbox.next {
            Some(next) => after = Some(next),
            None => break,
        }
    }
    Ok(fresh_total)
}

/// What the other account's app says about a share card, in the sealed body's `system` slot (people share 4.2). Only a
/// line of the account that sealed it counts. `shareReopen` asks this Mac to send the card again (the share handler
/// checks every condition); `shareOpened` needs no action here. A failure is logged, never the collect's.
async fn route_share(hub: &Arc<Hub>, m: &PcMessage) {
    if m.state != PC_OK {
        return;
    }
    let Ok(body) = serde_json::from_str::<Value>(&m.plaintext) else { return };
    let system = &body["system"];
    if system["ofUser"].as_str() != Some(m.sender_user_id.as_str())
        || owner_uid(hub).as_deref() == Some(&m.sender_user_id)
    {
        return;
    }
    let Some(card) = system["card"].as_str() else { return };
    match system["event"].as_str() {
        Some("shareReopen") => {
            if let Err(e) = crate::api::share::reopen(hub, &m.contact_id, &m.sender_user_id, card).await {
                tracing::warn!(error = format!("{e:#}"), "couldn't answer a share reopen");
            }
        }
        Some("shareOpened") => tracing::debug!(card, "a share card was opened"),
        _ => {}
    }
}

/// Tells the owner's apps a message is in the history. `roles::route` sends an event of an unknown type to the owner
/// only, so a person or a bot guest never hears it.
fn announce(hub: &Hub, contact_id: &str, msg_id: &str) {
    let _ = hub.events.send(json!({"type": "personChat", "contactId": contact_id, "msgId": msg_id}));
}

/// [`collect`] for the callers that have nowhere to put an error: it is logged, and the next trigger tries again.
pub async fn collect_logged(hub: Arc<Hub>) {
    if let Err(e) = collect(&hub).await {
        tracing::warn!(error = format!("{e:#}"), "couldn't collect the person chats");
    }
}

// MARK: send

/// Who a message is sealed to: every device of both accounts that has a box key, and their computers. A box key is
/// checked against its device's signature first; one that fails stops the send rather than leaving that device out.
fn targets(dir: &ContactDirectory) -> Result<Vec<(String, [u8; 32])>> {
    let mut out = Vec::new();
    for d in &dir.devices {
        let (sign, boxk, sig) = (unb64_n::<32>(&d.key)?, unb64_n::<32>(&d.box_key)?, unb64_n::<64>(&d.box_sig)?);
        if !pc::verify_box_sig(&sign, &d.user_id, &boxk, &sig) {
            bail!("a device in the chat's directory failed its key check, so nothing was sent");
        }
        out.push((d.key.clone(), boxk));
    }
    for m in &dir.computers {
        out.push((format!("computer:{}", m.computer_id), unb64_n(&m.box_key)?));
    }
    Ok(out)
}

fn valid_msg_id(id: &str) -> bool {
    id.len() == 25
        && id.strip_prefix("pm_").is_some_and(|r| r.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'))
}

/// Sends `text` to the contact from this computer, and keeps it in the history once the cloud has it. A repeat with the
/// same `msg_id` that was kept answers as sent without sending again.
pub async fn send(hub: &Arc<Hub>, contact_id: &str, text: &str, msg_id: &str) -> Result<Value> {
    send_with(hub, contact_id, text, msg_id, &Value::Null, None).await
}

/// [`send`] with more of the sealed body: `extra`'s keys (an agent's `author`, a `system` item) go beside `text`, and
/// `pinned` fixes the contact epoch the message is sent under (an agent's reply goes under the epoch of the message it
/// answers: a chat that has moved on takes nothing, and the send is not tried under the new one).
pub async fn send_with(
    hub: &Arc<Hub>,
    contact_id: &str,
    text: &str,
    msg_id: &str,
    extra: &Value,
    pinned: Option<i64>,
) -> Result<Value> {
    if !valid_msg_id(msg_id) {
        bail!("`msgId` must look like pm_ and 22 letters or digits");
    }
    if text.trim().is_empty() {
        bail!("There is nothing to send.");
    }
    if let Some(have) = hub.store.pc_message(msg_id)? {
        return Ok(json!({"msgId": msg_id, "status": "duplicate", "sentAt": have.sent_at}));
    }
    let owner = owner_uid(hub).ok_or_else(|| UserError("Sign in on this computer to chat.".into()))?;
    let contact = hub
        .store
        .contact_by_id(contact_id)
        .ok_or_else(|| UserError("This computer doesn't know that chat yet.".into()))?;
    if !contact.live {
        return Err(UserError("This chat has ended, so nothing was sent.".into()).into());
    }
    let now = now_ms();
    let mut body = json!({"v": 1, "text": text, "ts": now});
    for (k, v) in extra.as_object().into_iter().flatten() {
        body[k] = v.clone();
    }
    let plaintext = serde_json::to_string(&body)?;
    if plaintext.len() > MAX_PLAINTEXT {
        return Err(UserError("That message is too long to send.".into()).into());
    }
    let base = cloud::base(hub)?;
    let mut epoch = pinned.unwrap_or(contact.epoch);
    let mut directory = hub.store.contact_meta(contact_id).directory;
    if directory.is_none() {
        refresh_directories(hub).await?;
        directory = hub.store.contact_meta(contact_id).directory;
    }
    for _ in 0..SEND_TRIES {
        let dir = directory.clone().ok_or_else(|| anyhow!("the cloud gave no devices to seal this chat to"))?;
        let to = targets(&dir)?;
        let seal_to: Vec<SealTo<'_>> = to.iter().map(|(r, box_pub)| SealTo { r, box_pub: *box_pub }).collect();
        let env = pc::seal(
            &hub.identity.sign,
            contact_id,
            u64::try_from(epoch).map_err(|_| anyhow!("epoch"))?,
            msg_id,
            plaintext.as_bytes(),
            &seal_to,
            None,
        )
        .map_err(|e| anyhow!("couldn't seal the message ({e})"))?;
        let body = PcSend {
            msg_id: msg_id.to_owned(),
            epoch,
            ct: b64(&env.ct),
            sig: b64(&env.sig),
            recipients: env
                .recipients
                .iter()
                .map(|r| PcRecipient { key: r.r.clone(), epk: b64(&r.epk), wrap: b64(&r.wrap) })
                .collect(),
        };
        let sent: PcSent = cloud::send(hub, &base, &path::host_send_person_chat(contact_id), &body).await?;
        match sent.status {
            PcSendStatus::Ok | PcSendStatus::Duplicate => {
                let row = PcMessage {
                    msg_id: msg_id.to_owned(),
                    contact_id: contact_id.to_owned(),
                    epoch,
                    sender_user_id: owner,
                    sender_key: hub.identity.sign_pub_b64(),
                    sender_device: None,
                    plaintext,
                    sent_at: now,
                    received_at: now,
                    state: PC_OK.to_owned(),
                };
                // The copy this computer collects back from its own inbox finds this row and leaves it.
                let fresh = hub.store.store_collected(&[row])?;
                if !fresh.is_empty() {
                    announce(hub, contact_id, msg_id);
                }
                return Ok(json!({"msgId": msg_id, "status": sent.status.as_str(), "sentAt": now}));
            }
            PcSendStatus::RecipientsChanged => {
                // A device joined or left: seal again to the directory the cloud just gave.
                let fresh = sent.directory.ok_or_else(|| anyhow!("the cloud's answer had no devices"))?;
                hub.store.put_directory(contact_id, &fresh)?;
                directory = Some(fresh);
            }
            PcSendStatus::StaleEpoch => {
                if pinned.is_some() {
                    return Err(UserError(
                        "This chat moved on since the message was asked, so nothing was sent.".into(),
                    )
                    .into());
                }
                // The contact moved on (an undo) since this Mac pulled: compose again under its epoch.
                epoch = sent.epoch.ok_or_else(|| anyhow!("the cloud's answer had no epoch"))?;
                hub.store.note_contact_answer(&contact.user_id, Some(epoch), None, None);
            }
            PcSendStatus::ContactEnded => {
                hub.store.note_contact_answer(&contact.user_id, None, Some(false), None);
                return Err(UserError("This chat has ended, so nothing was sent.".into()).into());
            }
            PcSendStatus::Unknown => bail!("the cloud answered with something this version doesn't know"),
        }
    }
    bail!("The devices in this chat kept changing, so nothing was sent. Try again.")
}
