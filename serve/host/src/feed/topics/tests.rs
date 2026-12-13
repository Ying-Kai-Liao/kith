use super::*;
use crate::remote::identity::Identity;
use crate::runauth::ask_identity;
use crate::store::{BotConfig, Store};
use std::sync::Arc;

struct Fixture {
    hub: Arc<Hub>,
    dir: std::path::PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("kith-feed-topics-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let hub = Hub::new(store, "feed-test".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
        let f = Self { hub, dir };
        f.chat("mine", "ops");
        f.chat("others", "other");
        f
    }

    fn chat(&self, id: &str, agent: &str) {
        let config: BotConfig = serde_json::from_value(json!({
            "id": id, "name": id, "backend": "fixture", "cwd": self.dir, "hqAgent": agent,
        }))
        .unwrap();
        self.hub.store.save_bot(&config).unwrap();
    }

    async fn post(&self, agent: &str, chat: &str, args: Value) -> Value {
        crate::feed::agent_post(&self.hub, &ask_identity(agent, &format!("acp:{chat}:"), None), &args).await
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).unwrap();
    }
}

fn who(agent: &str) -> RunIdentity {
    ask_identity(agent, "acp:mine:", None)
}

fn names(said: &Value) -> Vec<String> {
    let mut v: Vec<String> =
        said["topics"].as_array().unwrap().iter().map(|t| t["topic"].as_str().unwrap().into()).collect();
    v.sort();
    v
}

#[tokio::test]
async fn an_agent_sees_its_own_topics_with_their_state_and_never_another_agents() {
    let f = Fixture::new();
    let stack = json!([{"type": "text", "md": "Pack the jacket"}]);
    let said = f.post("ops", "mine", json!({"kind": "plain", "title": "Trip", "fold": "trip", "blocks": stack})).await;
    assert_eq!(said["ok"], true, "{said}");
    f.post("ops", "mine", json!({"kind": "plain", "title": "One-off"})).await;
    f.post("other", "others", json!({"kind": "plain", "title": "Theirs", "fold": "theirs"})).await;
    let mine = topics(&f.hub, &who("ops"));
    assert_eq!(names(&mine), ["trip"], "a card with no fold is no topic, and another agent's topic is not listed");
    let t = &mine["topics"][0];
    assert_eq!(
        (t["title"].as_str(), t["line"].as_str(), t["contentRev"].as_i64(), t["life"].as_i64()),
        (Some("Trip"), Some("Pack the jacket"), Some(1), Some(1))
    );
    assert_eq!(
        (t["ended"].as_bool(), t["hidden"].as_bool(), t["liked"].as_bool()),
        (Some(false), Some(false), Some(false))
    );
    assert_eq!(t["attachment"]["type"], "blocks");
    assert_eq!(t["attachment"]["twin"], "Pack the jacket");
    assert_eq!(names(&topics(&f.hub, &who("other"))), ["theirs"]);
    // Ending another agent's topic by its name changes nothing of theirs.
    let said = end(&f.hub, &who("ops"), "theirs");
    assert_eq!((said["ok"].clone(), said["ended"].clone()), (json!(true), json!(false)));
    assert_eq!(topics(&f.hub, &who("other"))["topics"][0]["ended"], false);
}

#[tokio::test]
async fn an_ended_topic_is_listed_for_fourteen_days_and_ending_twice_or_an_unknown_one_is_plain() {
    let f = Fixture::new();
    f.post("ops", "mine", json!({"kind": "p", "title": "Trip", "fold": "trip"})).await;
    f.post("ops", "mine", json!({"kind": "p", "title": "Old", "fold": "old"})).await;
    let said = end(&f.hub, &who("ops"), "trip");
    assert_eq!((said["ok"].clone(), said["ended"].clone()), (json!(true), json!(true)), "{said}");
    assert!(said["message"].as_str().unwrap().contains("stays in the Feed"));
    let again = end(&f.hub, &who("ops"), "trip");
    assert_eq!((again["ok"].clone(), again["ended"].clone()), (json!(true), json!(false)), "{again}");
    assert!(again["message"].as_str().unwrap().contains("already ended"));
    let unknown = end(&f.hub, &who("ops"), "nope");
    assert_eq!((unknown["ok"].clone(), unknown["ended"].clone()), (json!(true), json!(false)));
    assert_eq!(end(&f.hub, &who("ops"), "Not A Slug")["ok"], false);
    let listed = topics(&f.hub, &who("ops"));
    let trip = listed["topics"].as_array().unwrap().iter().find(|t| t["topic"] == "trip").unwrap().clone();
    assert_eq!((trip["ended"].clone(), trip["endedAt"].is_i64()), (json!(true), true));
    // The end is 15 days old: it drops out of the list; the card is still in the Feed.
    f.hub.store.exec_for_test(&format!(
        "UPDATE posts SET ended_at = {} WHERE fold_key = 'tool:ops:trip'",
        now_ms() - 15 * 24 * 3600 * 1000
    ));
    assert_eq!(names(&topics(&f.hub, &who("ops"))), ["old"]);
    f.hub.store.exec_for_test(&format!(
        "UPDATE posts SET ended_at = {} WHERE fold_key = 'tool:ops:trip'",
        now_ms() - 13 * 24 * 3600 * 1000
    ));
    assert_eq!(names(&topics(&f.hub, &who("ops"))), ["old", "trip"]);
    assert_eq!(f.hub.store.posts_page(None, 10).unwrap().len(), 2, "history stays in the Feed");
}

#[tokio::test]
async fn a_room_run_and_any_other_guest_get_a_plain_refusal() {
    let f = Fixture::new();
    f.post("ops", "mine", json!({"kind": "p", "title": "Trip", "fold": "trip"})).await;
    let guest = RunIdentity { scope: TokenScope::Guest, room: Some("grp1".into()), ..who("ops") };
    for said in [topics(&f.hub, &guest), end(&f.hub, &guest, "trip")] {
        assert_eq!((said["ok"].clone(), said["error"].as_str()), (json!(false), Some("not authorized")));
    }
    assert_eq!(topics(&f.hub, &who("ops"))["topics"][0]["ended"], false, "nothing was ended");
}

#[tokio::test]
async fn a_room_runs_card_is_no_topic_of_the_owners_runs() {
    let f = Fixture::new();
    let room: BotConfig =
        serde_json::from_value(json!({"id": "grp1", "kind": "group", "name": "Crew", "members": ["ops"]})).unwrap();
    f.hub.store.save_bot(&room).unwrap();
    f.post("ops", "mine", json!({"kind": "p", "title": "Trip", "fold": "trip"})).await;
    let guest = RunIdentity { scope: TokenScope::Guest, room: Some("grp1".into()), ..who("ops") };
    let said = crate::feed::agent_post(&f.hub, &guest, &json!({"kind": "p", "title": "Guest's", "fold": "plan"})).await;
    assert_eq!(said["ok"], true, "{said}");
    let folded = crate::feed::agent::room_fold("grp1", "plan");
    assert_eq!(names(&topics(&f.hub, &who("ops"))), ["trip"], "the room's card is not listed");
    let said = end(&f.hub, &who("ops"), &folded);
    assert_eq!((said["ok"].clone(), said["ended"].clone()), (json!(true), json!(false)), "{said}");
    let key = format!("tool:ops:{folded}");
    let row = f.hub.store.posts_page(None, 10).unwrap().into_iter().find(|p| p.fold_key == key).unwrap();
    assert_eq!(row.ended_at, None, "the room's card was not ended");
}
