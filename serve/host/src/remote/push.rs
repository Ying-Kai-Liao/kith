//! Push via the Kith relay (it holds the APNs key; the host only holds opaque
//! per-device tickets the relay issued to the phone).
//!
//! Alerts cover completion, input requests, and failures. A chat alert goes to the devices of the chat's person, and
//! is held only while that person's own phone app is connected (it's in the foreground). A message in a group with
//! people ([`message`], sent by `chat::room_alerts`) is not held that way: the read marker says it is on screen.
//! A ringing agent call (`ring`) goes out the same way, as a `VoIP` push when the phone has a `PushKit` ticket.

use crate::LockExt;
use crate::api::devices::Caller;
use crate::calls::Call;
use crate::hub::{BotStatus, Hub, Runtime};
use crate::remote::identity::Identity;
use crate::remote::{cloud, crypto};
use crate::store::{BotConfig, PushTicket};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use x25519_dalek::StaticSecret;

/// Alert kinds (wire values double as the APNs category).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AlertKind {
    Done,
    NeedsInput,
    Failed,
    Message,
}

/// (chat id, kind, recipient): an alert to the owner about a guest's chat must not swallow the guest's own.
type ThrottleKey = (String, AlertKind, Option<String>);
/// When each was last alerted.
static LAST_SENT: LazyLock<Mutex<HashMap<ThrottleKey, Instant>>> = LazyLock::new(Mutex::default);
/// Tickets the relay reported as dead (app uninstalled / token rotated); purged on the next push.
static GONE: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Seconds between the Unix epoch and Swift's `Date` reference date (2001-01-01).
const SWIFT_REFERENCE_EPOCH: f64 = 978_307_200.0;

fn relay_url(hub: &Hub) -> Option<String> {
    std::env::var("KITH_SERVE_RELAY_URL").ok().or_else(|| hub.store.kv_get("relay_url")).filter(|u| !u.is_empty())
}

/// True when `key` was sent less than `min_gap` ago; otherwise records now.
fn throttled(key: ThrottleKey, min_gap: Duration) -> bool {
    let mut last = LAST_SENT.locked();
    if last.get(&key).is_some_and(|t| t.elapsed() < min_gap) {
        return true;
    }
    last.insert(key, Instant::now());
    false
}

/// The body bytes and their `Kith-Sig`: the relay only lets this computer use tickets registered for it.
/// A relay from before signed pushes ignores the header.
fn signed(identity: &Identity, url: &str, body: &Value) -> (Vec<u8>, Option<String>) {
    let bytes = body.to_string().into_bytes();
    let sig = reqwest::Url::parse(url).ok().zip(cloud::authority(url).ok()).map(|(u, authority)| {
        let path = match u.query() {
            Some(q) => format!("{}?{q}", u.path()),
            None => u.path().to_owned(),
        };
        identity.sign_request("POST", &authority, &path, &bytes)
    });
    (bytes, sig)
}

/// `call` pushes log their relay results at INFO (a missed ring must be traceable); chat alerts stay quiet on success.
fn post(hub: &Hub, url: String, body: Value, call: bool) {
    let (bytes, sig) = signed(&hub.identity, &url, &body);
    tokio::spawn(async move {
        let mut req = crate::http().post(&url).header("content-type", "application/json").body(bytes);
        if let Some(sig) = sig {
            req = req.header(crypto::Labels::Kith.sig_header(), sig);
        }
        match req.timeout(Duration::from_secs(10)).send().await {
            Ok(r) if r.status().is_success() => {
                if call {
                    tracing::info!(status = r.status().as_u16(), "relay accepted call push");
                }
                if let Some(notifications) = body["notifications"].as_array() {
                    match r.json::<Value>().await {
                        Ok(reply) if call => {
                            for result in reply["results"].as_array().into_iter().flatten() {
                                tracing::info!(index = ?result["index"], status = ?result["status"],
                                    superseded = ?result["superseded"], gone = ?result["gone"], "call push result");
                            }
                            GONE.locked().extend(gone_in_batch(notifications, &reply));
                        }
                        Ok(reply) => GONE.locked().extend(gone_in_batch(notifications, &reply)),
                        Err(error) => tracing::warn!(%error, "invalid relay batch response"),
                    }
                }
            }
            Ok(r) => {
                let status = r.status().as_u16();
                let reply = r.json::<Value>().await.ok();
                match body["ticket"].as_str() {
                    Some(t) if ticket_is_gone(status, reply.as_ref()) => GONE.locked().push(t.to_owned()),
                    _ => tracing::warn!(%url, status, call, "relay rejected push"),
                }
            }
            Err(error) => tracing::warn!(%url, %error, "relay unreachable"),
        }
    });
}

/// The relay refused this ticket for good: expired or a dead device token (410), or invalid or registered for
/// another computer (403 with `gone`). A 403 without `gone` (say, a bad signature) is this host's fault: keep it.
fn ticket_is_gone(status: u16, reply: Option<&Value>) -> bool {
    status == 410 || (status == 403 && reply.is_some_and(|r| r["gone"] == true))
}

/// Tickets the relay says to forget: refused for good (see [`ticket_is_gone`]) or superseded by a newer one.
fn gone_in_batch(notifications: &[Value], reply: &Value) -> Vec<String> {
    let mut gone = Vec::new();
    for result in reply["results"].as_array().into_iter().flatten() {
        let Some(index) = result["index"].as_u64().and_then(|index| usize::try_from(index).ok()) else { continue };
        let Some(ticket) = notifications.get(index).and_then(|item| item["ticket"].as_str()) else { continue };
        let status = result["status"].as_u64().and_then(|s| u16::try_from(s).ok()).unwrap_or(0);
        if ticket_is_gone(status, Some(result)) || result["superseded"] == true {
            gone.push(ticket.to_owned());
        } else if result["status"] != 200 {
            tracing::warn!(status = ?result["status"], "relay rejected a batched notification");
        }
    }
    gone
}

fn purge_dead_tickets(hub: &Hub) {
    for t in std::mem::take(&mut *GONE.locked()) {
        if let Err(error) = hub.store.remove_push_ticket(&t) {
            tracing::warn!(%error, "couldn't forget a dead push ticket");
        }
    }
}

/// The chat, its first two members (a group's avatar) and the speaker, just enough for the phone
/// to draw their faces even when its roster copy is older than the bot.
fn faces(hub: &Hub, bot: &BotConfig, from: Option<&str>) -> Vec<Value> {
    let face = |c: &BotConfig| {
        json!({"id": c.id, "kind": c.kind, "members": c.members, "name": c.name,
            "avatarColor": c.avatar_color, "avatarShape": c.avatar_shape,
            "avatarSource": c.avatar_source})
    };
    let mut ids: Vec<&str> = bot.members.iter().take(2).map(String::as_str).collect();
    if let Some(from) = from.filter(|f| *f != bot.id && !ids.contains(f)) {
        ids.push(from);
    }
    std::iter::once(face(bot))
        .chain(ids.into_iter().filter_map(|id| hub.store.bot(id).ok().flatten()).map(|r| face(&r.config)))
        .collect()
}

/// `secret` sealed to the device `t` belongs to (§6.7); nothing when it has no push key or sealing fails.
fn seal_for(hub: &Hub, t: &PushTicket, secret: &str) -> Option<String> {
    let key = t.push_key.as_deref().and_then(|k| crypto::unb64_n::<32>(k).ok())?;
    let eph = StaticSecret::from(crypto::random::<32>());
    match crypto::seal_push(crypto::Labels::Kith, &hub.identity.cid_raw(), &key, secret.as_bytes(), &eph) {
        Ok(sealed) => Some(sealed),
        Err(error) => {
            tracing::warn!(error = format!("{error:#}"), "couldn't seal a notification");
            None
        }
    }
}

/// Whether the ticket's device is the recipient's: `None` is the owner, else every id one person is held under (a device
/// can sit under a former one). A device with no row (revoked, or its person was suspended or removed) is nobody's, so
/// its ticket gets nothing: it must not read as the owner's. This computer's own caller never has a row and is the owner.
fn ticket_is_for(hub: &Hub, device_key: &str, ids: Option<&[String]>) -> bool {
    if device_key == Caller::Local.device_key() {
        return ids.is_none();
    }
    hub.store.device(device_key).is_some_and(|d| match (ids, d.person_id) {
        (None, None) => true,
        (Some(ids), Some(person)) => ids.contains(&person),
        _ => false,
    })
}

/// The title and body of every alert asked for, for tests that check what a push would say.
#[cfg(test)]
pub static SENT: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Who a chat alert was pushed to, for tests: (chat id, device key).
#[cfg(test)]
pub static PUSHED: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// `bot` is the chat the alert opens; `from` is the member bot speaking when that chat is a group. `bot.person` is who
/// the alert is for (callers set it to whoever must answer).
pub fn notify(hub: &Hub, bot: &BotConfig, from: Option<&str>, title: &str, body: &str, kind: AlertKind) {
    #[cfg(test)]
    SENT.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(format!("{title}\n{body}"));
    purge_dead_tickets(hub);
    if bot.notify == Some(false) || bot.hidden || hub.phone_connected_for(bot.person.as_deref()) {
        return;
    }
    if throttled((bot.id.clone(), kind, bot.person.clone()), Duration::from_secs(5)) {
        return;
    }
    // The relay and APNs only see a generic line; the real one is sealed to each device (§6.7).
    let subtitle = match kind {
        AlertKind::Done => "Task complete",
        AlertKind::NeedsInput => "Response needed",
        AlertKind::Failed => "Task failed",
        AlertKind::Message => "",
    };
    let ids = bot.person.clone().map(|p| vec![p]);
    deliver(hub, bot, from, &Line { title, subtitle, body, kind, entry: None }, ids.as_deref());
}

/// A message (`entry`, which a tap opens at) in the group `room`, to the owner (`ids` is `None`) or to the person held under `ids`. The caller
/// (`chat::room_alerts`) has decided they get it: no mute, connected-phone or throttle check is made here.
pub fn message(
    hub: &Hub,
    room: &BotConfig,
    from: Option<&str>,
    title: &str,
    body: &str,
    entry: &str,
    ids: Option<&[String]>,
) {
    #[cfg(test)]
    SENT.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(format!("{title}\n{body}"));
    purge_dead_tickets(hub);
    deliver(hub, room, from, &Line { title, subtitle: "", body, kind: AlertKind::Message, entry: Some(entry) }, ids);
}

/// What one alert says.
struct Line<'a> {
    title: &'a str,
    subtitle: &'a str,
    body: &'a str,
    kind: AlertKind,
    entry: Option<&'a str>,
}

fn deliver(hub: &Hub, bot: &BotConfig, from: Option<&str>, line: &Line, ids: Option<&[String]>) {
    let Some(relay) = relay_url(hub) else { return };
    let generic = match line.kind {
        AlertKind::NeedsInput => "A bot needs your response. Open Kith to review.",
        AlertKind::Done => "Your task is complete. Open Kith to read the result.",
        AlertKind::Failed => "A task could not finish. Open Kith to review the issue.",
        AlertKind::Message => "New message. Open Kith to read it.",
    };
    let mut secret = json!({"title": crate::agent::acp::truncate(line.title, 80),
        "body": crate::agent::acp::truncate(line.body, 400)});
    // A message has none: its title says who and where.
    if !line.subtitle.is_empty() {
        secret["subtitle"] = line.subtitle.into();
    }
    if let Some(from) = from.filter(|f| *f != bot.id) {
        secret["from"] = from.into();
    }
    secret["faces"] = faces(hub, bot, from).into();
    let secret = secret.to_string();
    let computer_id = hub.identity.computer_id();
    let mut notifications = Vec::new();
    for t in hub.store.push_tickets() {
        // A chat's alerts go only to the devices of its recipient; an invitee's never reach the owner's.
        if !ticket_is_for(hub, &t.device_key, ids) {
            continue;
        }
        #[cfg(test)]
        PUSHED.locked().push((bot.id.clone(), t.device_key.clone()));
        let mut data = json!({"botId": bot.id, "computerId": computer_id, "ctx": t.ctx});
        if let Some(entry) = line.entry {
            data["entryId"] = entry.into();
        }
        if let Some(sealed) = seal_for(hub, &t, &secret) {
            data["sealed"] = sealed.into();
        }
        notifications.push(json!({
            "ticket": t.ticket,
            "alert": {"title": "Kith", "body": generic},
            "mutableContent": true,
            "threadId": format!("{computer_id}:{}", bot.id),
            "category": line.kind,
            "data": data,
        }));
    }
    if !notifications.is_empty() {
        post(hub, format!("{relay}/push-batch"), json!({"notifications": notifications}), false);
    }
}

/// Who a call push was asked for, for tests: (call id, device key, whether it went as a `VoIP` push).
#[cfg(test)]
pub static RINGS: Mutex<Vec<(String, String, bool)>> = Mutex::new(Vec::new());

/// A call starts ringing: push it to the call's person's devices, for an app that isn't open. A device with a
/// `PushKit` ticket gets a `VoIP` push (the phone shows its call screen at once); the others a time-sensitive alert.
/// Even while that person's phone app is connected: a suspended phone or a relay link the host never saw close
/// still counts as connected, and the app de-duplicates a call it already has. It ignores the chat's mute: a call
/// is not a notification the person turned off. Nothing is sent when the call settles: the phone ends its own ring.
/// `deadline` is when the ring ends, in ms since the epoch.
pub fn ring(hub: &Hub, call: &Call, deadline: i64) {
    purge_dead_tickets(hub);
    let who = call.person.as_deref().unwrap_or("owner");
    let connected = hub.phone_connected_for(call.person.as_deref());
    let Some(bot) = hub.store.bot(&call.bot_id).ok().flatten().filter(|r| !r.deleted).map(|r| r.config) else {
        tracing::warn!(call = %call.id, person = who, connected, "call push skipped: bot missing or deleted");
        return;
    };
    if bot.hidden {
        tracing::warn!(call = %call.id, person = who, connected, "call push skipped: bot hidden");
        return;
    }
    // The caller's own name: the agent that rang for this chat, else the chat's agent.
    let name = call.from.as_deref().unwrap_or(&bot.name);
    let mut secret = json!({"name": name, "reason": crate::agent::acp::truncate(&call.reason, 200)});
    if let Some(from) = call.from.as_deref().filter(|f| *f != bot.id) {
        secret["from"] = from.into();
    }
    secret["faces"] = faces(hub, &bot, call.from.as_deref()).into();
    let alert_secret = json!({"title": format!("{name} is calling"), "subtitle": "Incoming call",
        "body": secret["reason"], "faces": secret["faces"]})
    .to_string();
    let secret = secret.to_string();
    let computer_id = hub.identity.computer_id();
    let mut notifications = Vec::new();
    let (mut all, mut matched, mut voip_n) = (0, 0, 0);
    for t in hub.store.push_tickets() {
        all += 1;
        // A person's call rings only that person's devices: an invitee's never reaches the owner's.
        if !ticket_is_for(hub, &t.device_key, call.person.as_ref().map(std::slice::from_ref)) {
            continue;
        }
        matched += 1;
        #[cfg(test)]
        RINGS.locked().push((call.id.clone(), t.device_key.clone(), t.voip_ticket.is_some()));
        let mut data = json!({"botId": bot.id, "computerId": computer_id, "ctx": t.ctx, "callId": call.id});
        if let Some(voip) = &t.voip_ticket {
            data = json!({"kind": "call", "callId": call.id, "botId": bot.id, "computerId": computer_id,
                "ctx": t.ctx, "deadline": deadline});
            if let Some(sealed) = seal_for(hub, &t, &secret) {
                data["sealed"] = sealed.into();
            }
            voip_n += 1;
            notifications.push(json!({"ticket": voip, "voip": {"data": data}}));
            continue;
        }
        if let Some(sealed) = seal_for(hub, &t, &alert_secret) {
            data["sealed"] = sealed.into();
        }
        notifications.push(json!({
            "ticket": t.ticket,
            "alert": {"title": "Kith", "body": "Incoming call. Open Kith to answer."},
            "mutableContent": true,
            "interruptionLevel": "time-sensitive",
            "sound": "default",
            "threadId": format!("{computer_id}:{}", bot.id),
            "category": "call",
            "data": data,
        }));
    }
    let Some(relay) = relay_url(hub) else {
        tracing::warn!(call = %call.id, person = who, connected, "call push skipped: no relay url");
        return;
    };
    if notifications.is_empty() {
        let why = if matched == 0 { "no push tickets for this person" } else { "all tickets filtered" };
        tracing::warn!(call = %call.id, person = who, connected, tickets = all, matched, "call push sent nothing: {why}");
        return;
    }
    tracing::info!(call = %call.id, person = who, connected, matched, voip = voip_n, alert = notifications.len() - voip_n,
        "call push sending");
    post(hub, format!("{relay}/push-batch"), json!({"notifications": notifications}), true);
}

/// Live Activities carry only status and dates. Task text stays in the encrypted channel.
pub fn live_activity_update(hub: &Hub, bot_id: &str, rt: &Runtime) {
    purge_dead_tickets(hub);
    // Live Activities are registered by the owner's devices only; an invitee's chat never feeds one.
    if hub.store.bot(bot_id).ok().flatten().is_some_and(|r| r.config.person.is_some()) {
        return;
    }
    let Some(relay) = relay_url(hub) else { return };
    let terminal = matches!(rt.status, BotStatus::Idle | BotStatus::Error);
    let tickets = if terminal { hub.store.take_activity_tickets(bot_id) } else { hub.store.activity_tickets(bot_id) };
    let activity = activity_payload(rt);
    for ticket in tickets {
        post(hub, format!("{relay}/push"), json!({"ticket": ticket, "liveActivity": activity}), false);
    }
}

fn activity_payload(rt: &Runtime) -> Value {
    #[allow(clippy::cast_precision_loss)]
    let started_at = rt.started_at.map(|ms| ms as f64 / 1000.0 - SWIFT_REFERENCE_EPOCH);
    let terminal = matches!(rt.status, BotStatus::Idle | BotStatus::Error);
    let timestamp = crate::store::now_ms() / 1000;
    json!({
        "event": if terminal { "end" } else { "update" },
        "timestamp": timestamp,
        "staleDate": timestamp + 15 * 60,
        "contentState": {"status": rt.status, "activity": "", "startedAt": started_at},
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pushes_are_signed_by_this_computer_for_the_relay_path() {
        let dir = std::env::temp_dir().join(format!("kith-push-sig-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let id = Identity::load_or_create(&dir).unwrap();
        let body = json!({"notifications": [{"ticket": "t"}]});
        let (bytes, sig) = signed(&id, "https://Relay.Example:8443/push-batch", &body);
        assert_eq!(bytes, body.to_string().into_bytes());
        let sig = sig.unwrap();
        let field = |k: &str| sig.split(',').find_map(|p| p.strip_prefix(&format!("{k}="))).unwrap().to_owned();
        assert_eq!(field("kid"), id.sign_pub_b64());
        let input = crypto::request_sig_input(
            crypto::Labels::Kith,
            "POST",
            "relay.example:8443",
            "/push-batch",
            field("ts").parse().unwrap(),
            &field("nonce"),
            &bytes,
        );
        crypto::verify(&id.sign_pub(), input.as_bytes(), &crypto::unb64_n(&field("sig")).unwrap()).unwrap();
        assert!(signed(&id, "not a url", &body).1.is_none());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn tickets_refused_for_good_are_forgotten_others_kept() {
        let notifications: Vec<Value> = ["ok", "expired", "superseded", "other-computer", "unsigned", "limited"]
            .iter()
            .map(|t| json!({"ticket": t}))
            .collect();
        let reply = json!({"results": [
            {"index": 0, "status": 200}, {"index": 1, "status": 410, "gone": true},
            {"index": 2, "status": 200, "superseded": true}, {"index": 3, "status": 403, "gone": true},
            {"index": 4, "status": 403}, {"index": 5, "status": 429},
        ]});
        assert_eq!(gone_in_batch(&notifications, &reply), ["expired", "superseded", "other-computer"]);
        // A single /push: the same rule, on the answer's status and body.
        assert!(ticket_is_gone(410, None));
        assert!(ticket_is_gone(403, Some(&json!({"error": "ticket belongs to another computer", "gone": true}))));
        assert!(!ticket_is_gone(403, Some(&json!({"error": "invalid signature"}))));
        assert!(!ticket_is_gone(403, None));
        assert!(!ticket_is_gone(429, Some(&json!({"error": "too many pushes"}))));
        assert!(!ticket_is_gone(502, Some(&json!({"error": "PERMISSION_DENIED", "gone": false}))));
        assert!(!ticket_is_gone(502, Some(&json!({"gone": true}))));
    }

    #[test]
    fn activity_failure_ends_with_error_and_never_includes_task_text() {
        let payload = activity_payload(&Runtime {
            status: BotStatus::Error,
            activity: "secret file".into(),
            ..Runtime::default()
        });
        assert_eq!(payload["event"], "end");
        assert_eq!(payload["contentState"]["status"], "error");
        assert_eq!(payload["contentState"]["activity"], "");
    }

    #[test]
    fn waiting_for_input_stays_live_with_a_freshness_deadline() {
        let payload = activity_payload(&Runtime {
            status: BotStatus::NeedsInput,
            started_at: Some(978_307_201_000),
            ..Runtime::default()
        });
        assert_eq!(payload["event"], "update");
        assert_eq!(payload["contentState"]["startedAt"], 1.0);
        assert_eq!(payload["staleDate"].as_i64().unwrap() - payload["timestamp"].as_i64().unwrap(), 900);
    }
}
