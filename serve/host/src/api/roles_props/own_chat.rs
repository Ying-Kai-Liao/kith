//! An invited person's own chat: whatever member method they call and whatever their stream carries, no id (theirs or
//! another person's) and no name the owner typed comes back. Their account has no name yet, so the owner is shown the
//! typed one, and it is what a card is written with; the account name arrives later.
//! Their cards are raised by the real producers and read through the real `dispatch`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::super::bot_guests_tests::{join, prove};
use crate::api::devices::Caller;
use crate::api::rig::Rig;
use crate::api::{dispatch, people, roles};
use crate::cards::{access, request_permission};
use crate::remote::members::{self, Listed};
use crate::runauth::{RunIdentity, TokenScope};
use crate::store::{Card, EntryKind, Lane};
use kith_wire::rpc::MEMBER_METHODS;
use serde_json::{Value, json};
use std::time::Duration;

const LABEL: &str = "Slow payer";
const OTHER_LABEL: &str = "Owes rent";

struct Own {
    r: Rig,
    phone: Caller,
    person: String,
    invite: String,
    chat: String,
    /// What must never reach them.
    hidden: Vec<String>,
    events: tokio::sync::broadcast::Receiver<Value>,
}

async fn call(r: &Rig, who: &Caller, method: &str, b: Value) -> Value {
    dispatch(&r.hub, who, method, b).await.unwrap()
}

/// One pull of the cloud's list with the account of `invite`, named `name`.
async fn pull(r: &Rig, invite: &str, user: &str, name: Option<&str>) {
    let listed = [Listed {
        membership_id: format!("mem_{user}"),
        user_id: user.to_owned(),
        invite_id: invite.to_owned(),
        name: name.map(str::to_owned),
        ..Default::default()
    }];
    members::apply(&r.hub, Some(&r.bin), &listed, Some("user_owner")).await.unwrap();
}

/// Someone invited as `label`, joined under an account with no name: their person id and the invite.
async fn invited(r: &Rig, label: &str, user: &str) -> (String, String) {
    let made = call(r, &Caller::Local, "createInvite", json!({"name": label, "agents": {"house": "member"}})).await;
    let invite = made["inviteId"].as_str().unwrap().to_owned();
    pull(r, &invite, user, None).await;
    (made["personId"].as_str().unwrap().to_owned(), invite)
}

async fn own() -> Own {
    let r = Rig::new().await;
    // Real ids: an id made for the test would be a word the scan can't tell from a name.
    r.hub.store.kv_delete(people::READABLE_IDS).unwrap();
    r.owner_bot("house");
    let (other, _) = invited(&r, OTHER_LABEL, "user_other").await;
    let (person, invite) = invited(&r, LABEL, "user_new").await;
    let phone = r.device("new-phone", Some(&person));
    let events = r.hub.events.subscribe();
    let started = call(&r, &phone, "startChat", json!({"agent": "house"})).await;
    let chat = started["bot"]["id"].as_str().unwrap().to_owned();
    // Commands come to the test: no agent is run.
    std::mem::forget(r.hub.tap(&chat));
    let hidden = vec![person.clone(), other, LABEL.to_owned(), OTHER_LABEL.to_owned()];
    Own { r, phone, person, invite, chat, hidden, events }
}

fn run(person: &str, n: usize) -> RunIdentity {
    RunIdentity {
        person: person.into(),
        agent: "house".into(),
        room: Some(format!("1:{n}:house")),
        run_id: format!("run-{n}"),
        scope: TokenScope::Guest,
        session: format!("run:{n}"),
        project: None,
        reply: None,
        members: Vec::new(),
        trigger: None,
        interactive: false,
        schedule: None,
        owner_channel: false,
        team: None,
    }
}

impl Own {
    fn clean(&self, what: &str, shown: &str) {
        for word in &self.hidden {
            assert!(!shown.contains(word.as_str()), "{what} shows {word}: {shown}");
        }
    }

    /// The card opened last, once its entry is written.
    async fn card(&self, known: &[Card]) -> Card {
        for _ in 0..400 {
            let open = self.r.hub.store.cards_open(None);
            let new = open.into_iter().find(|c| c.entry_id.is_some() && !known.iter().any(|k| k.id == c.id));
            if let Some(card) = new {
                return card;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("no card appeared");
    }

    /// Their cards: a folder and a host outside their own (the owner answers, with "Always for <person>"), and a page
    /// fetch they answer themselves.
    async fn cards(&self) -> Vec<Card> {
        let mut cards: Vec<Card> = Vec::new();
        let music = self.r.dir.join("outside/Music");
        std::fs::create_dir_all(&music).unwrap();
        for (n, ask) in [
            json!({"kind": "path", "target": music.to_string_lossy(), "reason": "to play it"}),
            json!({"kind": "domain", "target": "pypi.org", "reason": "to install it"}),
        ]
        .into_iter()
        .enumerate()
        {
            let answer = access::request(&self.r.hub, &run(&self.person, n), &ask).await;
            assert_eq!(answer["ok"], true, "{answer}");
            let card = self.card(&cards).await;
            cards.push(card);
        }
        let (hub, who) = (self.r.hub.clone(), run(&self.person, 2));
        tokio::spawn(async move {
            request_permission(&hub, &who, "WebFetch", &json!({"url": "https://example.com"})).await
        });
        let card = self.card(&cards).await;
        cards.push(card);
        cards
    }

    /// Everything they are shown: each member method's answer or refusal, then every event of their stream.
    async fn scan(&mut self, entries: &[String]) {
        // The ones that reach a model, a voice or the network are left out; `send` below is refused before that.
        let skipped = ["startCall", "callGreet", "callAccept", "send", "retrySend"];
        // What ends their access goes last.
        let ends = ["leaveRoom", "revokeBot", "revokeBotInvite", "respondPermission"];
        let mut methods: Vec<&str> = MEMBER_METHODS.iter().copied().filter(|m| !skipped.contains(m)).collect();
        methods.sort_by_key(|m| ends.contains(m));
        for method in methods {
            for entry in entries {
                let body = json!({
                    "botId": self.chat, "entryId": entry, "agent": "house", "rootId": entry, "optionId": "allow",
                    "emoji": "👍", "seq": 1, "connector": "linear", "platform": "telegram",
                });
                let asked = dispatch(&self.r.hub, &self.phone, method, body);
                let Ok(answer) = tokio::time::timeout(Duration::from_secs(5), asked).await else { continue };
                match answer {
                    Ok(v) => self.clean(method, &v.to_string()),
                    Err(e) => self.clean(method, &format!("{e:#}")),
                }
            }
        }
        let rows = self.r.hub.bots_json(0).unwrap().into_iter().map(|bot| json!({"type": "bot", "bot": bot}));
        let mut events: Vec<Value> = rows.collect();
        while let Ok(e) = self.events.try_recv() {
            events.push(e);
        }
        for e in events {
            if let Some(shown) = roles::event_for(&self.r.hub.store, Some(&self.person), e) {
                self.clean("an event", &shown.to_string());
            }
        }
    }
}

fn entry_ids(cards: &[Card]) -> Vec<String> {
    cards.iter().filter_map(|c| c.entry_id.clone()).collect()
}

async fn history(o: &Own, who: &Caller) -> Vec<Value> {
    call(&o.r, who, "history", json!({"botId": o.chat})).await["entries"].as_array().unwrap().clone()
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_persons_own_cards_carry_their_key_and_never_the_owners_name_for_them() {
    let mut o = own().await;
    let cards = o.cards().await;
    let shown = history(&o, &o.phone).await;
    assert_eq!(shown.len(), 3, "{shown:?}");
    for e in &shown {
        o.clean("history", &e.to_string());
        assert!(e["data"]["person"].as_str().unwrap().starts_with("p_"), "{e}");
        assert_eq!(e["data"]["personName"], "A guest", "{e}");
    }
    // Their own words, not the neutral ones an older card gets.
    assert!(shown[0]["data"]["title"].as_str().unwrap().contains("A guest"), "{shown:?}");
    // "Always for <person>" is "you" to them; another reader of the card (a bot's owner, an approver) keeps the name.
    let named = |e: &Value| e["data"]["options"].as_array().unwrap().iter().any(|o| o["name"] == "Always for you");
    assert!(shown.iter().any(named), "{shown:?}");
    let id = cards[0].entry_id.as_deref().unwrap();
    let mut other = o.r.hub.store.entry(id).unwrap().data;
    crate::cards::person_copy::shown(&o.r.hub.store, id, "someone_else", &mut other);
    assert!(other["options"].to_string().contains("Always for A guest"), "{other}");
    o.clean("their row", &call(&o.r, &o.phone, "startChat", json!({"agent": "house"})).await.to_string());
    // The owner reads the same cards with their own words and ids.
    let owners = json!(history(&o, &Caller::Local).await).to_string();
    assert!(owners.contains(&o.person) && owners.contains(LABEL), "{owners}");
    // Their account's name arrives: it shows on the cards already written.
    pull(&o.r, &o.invite, "user_new", Some("Robin")).await;
    for e in history(&o, &o.phone).await {
        o.clean("history", &e.to_string());
        assert_eq!(e["data"]["personName"], "Robin", "{e}");
    }
    let renamed = history(&o, &o.phone).await;
    assert!(renamed[0]["data"]["title"].as_str().unwrap().contains("Robin"), "{renamed:?}");
    // A schedule of theirs: its card says whom the job runs as.
    let op = crate::rich_card::Op { id: "daily-news".into(), op: "added".into() };
    let jobs = [json!({"source": "kith", "id": "daily-news", "person": o.person, "cron": "0 7 * * *", "task": "news"})];
    let now = chrono::Local::now().fixed_offset();
    let data = crate::rich_card::schedule("house", Some(&o.person), &op, &jobs, None, now).unwrap();
    let schedule = o.r.hub.add_entry(&Lane::main(&o.chat), EntryKind::Agent, 0, &data).unwrap();
    let mine = history(&o, &o.phone).await;
    let row = mine.iter().find(|e| e["id"] == schedule.id.as_str()).expect("their schedule card");
    o.clean("a schedule card", &row.to_string());
    assert!(row["data"]["richCard"]["snapshot"]["person"].as_str().unwrap().starts_with("p_"), "{row}");
    assert_eq!(o.r.hub.store.entry(&schedule.id).unwrap().data, data, "not edited");
    let mut entries = entry_ids(&cards);
    entries.push(schedule.id.clone());
    o.scan(&entries).await;
}

/// The app chat's own writer (`on_permission`): a host in a job the person hasn't turned on, so the card has a line
/// under the call that names them.
#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn an_app_chat_card_keeps_the_persons_own_line_and_never_the_typed_name() {
    let mut o = own().await;
    let caps = "jobs:\n  - name: make-videos\n    label: Make videos\n    domains: [github.com]\n";
    std::fs::write(o.r.dir.join("home/agents/house/capabilities.yaml"), caps).unwrap();
    let cfg = o.r.hub.store.bot(&o.chat).unwrap().unwrap().config;
    let params = json!({
        // A kind that may run code, so the owner is asked (`roles::runs_code`).
        "toolCall": {"toolCallId": "t1", "title": "github.com", "kind": "other", "rawInput": {"host": "github.com"}},
        "options": [
            {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
            {"optionId": "reject", "name": "Reject", "kind": "reject_once"},
        ],
    });
    crate::agent::bot::ask_permission(o.r.hub.clone(), cfg, params).await;
    let card = o.card(&[]).await;
    let id = card.entry_id.clone().unwrap();
    let stored = o.r.hub.store.entry(&id).unwrap();
    let theirs = &stored.data["forPerson"];
    o.clean("forPerson", &theirs.to_string());
    assert_eq!(theirs["detail"], "Part of Make videos, not on for A guest.", "{theirs}");
    let owners = json!(history(&o, &Caller::Local).await).to_string();
    assert!(owners.contains(&format!("not on for {LABEL}.")), "{owners}");
    for e in history(&o, &o.phone).await {
        o.clean("history", &e.to_string());
    }
    let event = json!({"type": "entry", "entry": stored});
    let shown = roles::event_for(&o.r.hub.store, Some(&o.person), event).expect("their own chat's entry");
    o.clean("the entry's event", &shown.to_string());
    o.scan(&[id]).await;
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn a_card_stored_before_this_is_made_safe_on_read_and_left_as_it_was() {
    let mut o = own().await;
    let cards = o.cards().await;
    // As written before: the owner's words only, and a limit card built from the typed name.
    for card in &cards {
        let id = card.entry_id.as_deref().unwrap();
        let mut data = o.r.hub.store.entry(id).unwrap().data;
        data.as_object_mut().unwrap().remove("forPerson");
        o.r.hub.set_entry(id, &data);
    }
    let limit = crate::limits::guest_card(&o.chat, "house", &o.person, LABEL, 21.0, 20.0, Some("December"), &[]);
    let limit = o.r.hub.add_entry(&Lane::main(&o.chat), EntryKind::Permission, 0, &limit).unwrap();
    let mut entries = entry_ids(&cards);
    entries.push(limit.id.clone());
    for e in history(&o, &o.phone).await {
        o.clean("an old card", &e.to_string());
        assert!(!e["data"]["title"].as_str().unwrap().is_empty(), "{e}");
    }
    o.scan(&entries).await;
    assert!(o.r.hub.store.entry(&limit.id).unwrap().data.to_string().contains(LABEL), "not edited");
}

#[cfg_attr(windows, ignore = "needs the Python kith-auth (WI2); returns with retire-python P3-4")]
#[tokio::test]
async fn their_own_bot_is_told_and_shows_their_key_and_never_the_typed_name() {
    let mut o = own().await;
    let bot = join(&o.r, &o.phone, json!({"name": "Pip", "provider": "grok", "agents": ["house"]})).await;
    let proven = prove(&o.r, &bot).await.unwrap();
    o.clean("proveBotInvite", &proven.to_string());
    let status = call(&o.r, &bot.caller, "botStatus", json!({})).await;
    o.clean("botStatus", &status.to_string());
    assert_eq!(status["owner"]["name"], "A guest", "{status}");
    let mine = call(&o.r, &o.phone, "myBots", json!({})).await;
    o.clean("myBots", &mine.to_string());
    let row = &mine["bots"][0];
    assert!(row["ownerPerson"].as_str().unwrap().starts_with("p_"), "{row}");
    assert_eq!(row["ownerName"], "A guest", "{row}");
    // The computer's owner keeps their own name and the id.
    let all = call(&o.r, &Caller::Local, "bots", json!({})).await;
    assert_eq!(all["bots"][0]["ownerPerson"], o.person.as_str(), "{all}");
    // The bot's row and its updates, as its owner is sent them.
    let guest = o.r.hub.store.bot_guests().unwrap().remove(0);
    let chat = people::chat_with_now(&o.r.hub, &guest.person_id, "house").unwrap();
    o.hidden.push(guest.person_id.clone());
    // What it writes is tagged with whose bot it is: the owner reads their own name for them, its owner does not.
    let chat_id = chat["id"].as_str().unwrap().to_owned();
    std::mem::forget(o.r.hub.tap(&chat_id));
    call(&o.r, &Caller::Local, "decideBot", json!({"botId": guest.bot_id, "decision": "allow"})).await;
    call(&o.r, &bot.caller, "botAsk", json!({"agent": "house", "text": "hi", "clientNonce": "n1"})).await;
    let lines = call(&o.r, &o.phone, "history", json!({"botId": chat_id})).await;
    o.clean("their bot's chat", &lines.to_string());
    assert!(lines.to_string().contains("A guest's Pip"), "{lines}");
    let convs = call(&o.r, &bot.caller, "botConversations", json!({})).await;
    o.clean("botConversations", &convs.to_string());
    let owners = call(&o.r, &Caller::Local, "history", json!({"botId": chat_id})).await;
    assert!(owners.to_string().contains("Slow payer's Pip"), "{owners}");
    let limits = json!({"botId": guest.bot_id, "ratePerHour": 5});
    o.clean("setBotLimits", &call(&o.r, &o.phone, "setBotLimits", limits).await.to_string());
    let event = json!({"type": "bot", "bot": chat});
    let shown = roles::event_for(&o.r.hub.store, Some(&o.person), event).expect("their bot's chat is theirs to read");
    o.clean("their bot's row", &shown.to_string());
    assert_eq!(shown["bot"]["botGuest"]["ownerName"], "A guest", "{shown}");
    o.scan(&[String::new()]).await;
}
