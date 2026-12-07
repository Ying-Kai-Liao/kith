use super::{Audience, Judgement, NoteFacets, Plan, Promote, Roster, Snapshot, audit, judge, set_frontmatter};
use crate::tidy::{FROM_BOT, is_bot_person};

fn aud(s: &str) -> Audience {
    Audience::parse(s).unwrap()
}

fn roster() -> Roster {
    Roster::default().with_room("duo", &["owner", "sam"]).with_room("trio", &["sam", "eve"]).with_room("solo", &[])
}

#[test]
fn the_order_allows_only_the_same_readers_or_fewer() {
    // (from, to, allowed)
    let table = [
        ("room:trio", "owner", true),
        ("person:sam", "owner", true),
        ("shared", "owner", true),
        ("shared", "person:sam", true),
        ("shared", "room:trio", true),
        ("shared", "room:unknown", true),
        ("owner", "owner", true),
        ("owner", "person:sam", false),
        ("owner", "shared", false),
        ("owner", "room:solo", true),
        ("owner", "room:duo", false),
        ("person:sam", "person:sam", true),
        ("person:sam", "person:eve", false),
        ("person:sam", "shared", false),
        ("person:sam", "room:duo", true),
        ("person:sam", "room:trio", false),
        ("person:sam", "room:unknown", false),
        ("room:trio", "person:sam", true),
        ("room:trio", "person:bob", false),
        ("room:trio", "room:duo", true),
        ("room:duo", "room:trio", false),
        ("room:trio", "shared", false),
        ("room:unknown", "person:sam", false),
        ("room:unknown", "room:unknown", true),
        ("room:unknown", "owner", true),
    ];
    let r = roster();
    for (from, to, allowed) in table {
        assert_eq!(r.within(&aud(to), &aud(from)), allowed, "{from} -> {to}");
    }
}

fn note(file: &str, audience: &str) -> NoteFacets {
    NoteFacets { file: file.into(), audience: aud(audience), room: String::new(), projects: vec![], from_bot: false }
}

fn bot_note(file: &str, audience: &str) -> NoteFacets {
    NoteFacets { from_bot: true, ..note(file, audience) }
}

fn retag(file: &str, audience: Option<&str>) -> Promote {
    Promote { file: file.into(), audience: audience.map(Into::into), ..Promote::default() }
}

#[test]
fn retagging_projects_or_room_alone_changes_no_readers() {
    let n = note("people/sam/a.md", "person:sam");
    let want = Promote { projects: Some(vec!["kith".into()]), room: Some("duo".into()), ..retag(&n.file, None) };
    assert!(matches!(judge(&n, &want, &roster()), Ok(Judgement::Allowed(_))));
    assert_eq!(judge(&n, &retag(&n.file, Some("person:sam")), &roster()), Ok(Judgement::Nothing));
    assert!(judge(&n, &retag(&n.file, Some("person:")), &roster()).is_err());
}

#[test]
fn audit_keeps_allowed_and_widening_but_drops_the_rest() {
    let facets = vec![note("a.md", "owner"), note("people/sam/b.md", "person:sam")];
    let snapshot = Snapshot::from_parts("a", false, vec![], vec![], false, "2026-10-17").with_facets(facets, roster());
    let plan = Plan {
        promote: vec![
            retag("people/sam/b.md", Some("owner")),
            retag("a.md", Some("shared")),
            retag("a.md", Some("shared")),
            retag("nope.md", Some("owner")),
            retag("a.md", Some("owner")),
            retag("a.md", Some("everyone")),
        ],
        ..Plan::default()
    };
    let (kept, rejected) = audit(&snapshot, &[], plan);
    assert_eq!(kept.promote.iter().map(|p| p.audience.as_deref().unwrap()).collect::<Vec<_>>(), ["owner", "shared"]);
    assert_eq!(rejected.len(), 4, "{rejected:?}");
    // Memory without facets keeps none.
    let bare = Snapshot::from_parts("a", false, vec![], vec![], false, "2026-10-17");
    let (kept, _) = audit(&bare, &[], Plan { promote: vec![retag("a.md", Some("owner"))], ..Plan::default() });
    assert_eq!(kept.promote, vec![]);
}

#[test]
fn a_note_with_hand_edited_wider_frontmatter_stays_at_its_default() {
    let none = |_: i64, _: &str| false;
    let text = "---\naudience: shared\n---\nx";
    assert_eq!(NoteFacets::read("echo", "MEMORY.md", text, &none).audience, Audience::Owner);
    // A named change only counts when it is vouched for with that very audience.
    let forged = "---\naudience: shared\napproved_change: 7\n---\nx";
    assert_eq!(NoteFacets::read("echo", "MEMORY.md", forged, &none).audience, Audience::Owner);
    let vouched = |id: i64, a: &str| id == 7 && a == "shared";
    assert_eq!(NoteFacets::read("echo", "MEMORY.md", forged, &vouched).audience, Audience::Shared);
    let other = "---\naudience: room:x\napproved_change: 7\n---\nx";
    assert_eq!(NoteFacets::read("echo", "MEMORY.md", other, &vouched).audience, Audience::Owner);
    let f = NoteFacets::read("echo", "people/Sam/a.md", "", &none);
    assert_eq!((f.audience, f.room.as_str()), (aud("person:sam"), "1:1:echo:sam"));
}

#[test]
fn set_frontmatter_edits_in_place_or_creates() {
    let up = [("audience", Some("owner".to_owned())), ("approved_change", None)];
    assert_eq!(set_frontmatter("body\n", &up), "---\naudience: owner\n---\nbody\n");
    let text = "---\ndescription: d\naudience: shared\napproved_change: 3\n---\nbody\n";
    assert_eq!(set_frontmatter(text, &up), "---\ndescription: d\naudience: owner\n---\nbody\n");
}

const BOT_FILE: &str = "people/bot-ab12/rex.md";

#[test]
fn a_note_from_a_bot_never_moves_to_owner_or_shared_on_the_readers_alone() {
    let n = bot_note(BOT_FILE, "person:bot-ab12");
    // The same move of an ordinary person's note is a narrowing and is applied without asking.
    let sam = note("people/sam/a.md", "person:sam");
    assert!(matches!(judge(&sam, &retag(&sam.file, Some("owner")), &roster()), Ok(Judgement::Allowed(_))));
    for to in ["owner", "shared"] {
        let verdict = judge(&n, &retag(&n.file, Some(to)), &roster());
        assert!(matches!(verdict, Ok(Judgement::Widens(_))), "{to}: {verdict:?}");
    }
    // What changes no readers and no trust still applies.
    let want = Promote { projects: Some(vec!["kith".into()]), ..retag(&n.file, None) };
    assert!(matches!(judge(&n, &want, &roster()), Ok(Judgement::Allowed(_))));
}

#[test]
fn a_note_from_a_bot_asks_the_owner_never_the_bot() {
    let n = bot_note(BOT_FILE, "person:bot-ab12");
    assert_eq!(n.audience.asks(), Some("bot-ab12"), "the audience alone would name the bot");
    assert_eq!(n.asks(), None, "None is the owner");
    // Once the owner has approved it into `owner` the next widening still asks the owner.
    assert_eq!(bot_note(BOT_FILE, "owner").asks(), None);
    assert_eq!(note("people/sam/a.md", "person:sam").asks(), Some("sam"));
}

#[test]
fn every_retag_of_a_note_from_a_bot_keeps_the_mark() {
    let n = bot_note(BOT_FILE, "person:bot-ab12");
    for want in [retag(&n.file, Some("owner")), retag(&n.file, Some("shared")), retag(&n.file, Some("room:unknown"))] {
        let Ok(Judgement::Allowed(r) | Judgement::Widens(r)) = judge(&n, &want, &roster()) else { panic!("{want:?}") };
        assert!(r.from_bot, "{want:?}");
    }
    let sam = note("people/sam/a.md", "person:sam");
    let Ok(Judgement::Allowed(r)) = judge(&sam, &retag(&sam.file, Some("owner")), &roster()) else { panic!() };
    assert!(!r.from_bot);
}

#[test]
fn the_mark_comes_from_the_bots_folder_or_the_frontmatter_and_the_note_cannot_drop_it() {
    let none = |_: i64, _: &str| false;
    assert!(is_bot_person("bot-ab12") && is_bot_person("Bot-AB12") && !is_bot_person("sam"));
    // By its folder, whatever its text says.
    let by_folder = NoteFacets::read("scout", BOT_FILE, "---\naudience: person:bot-ab12\n---\nx", &none);
    assert!(by_folder.from_bot);
    assert!(NoteFacets::read("scout", "people/BOT-ab12/x.md", "", &none).from_bot);
    // By its own mark, wherever it lies.
    let marked = format!("---\n{}: {}\n---\nx", FROM_BOT.0, FROM_BOT.1);
    let by_text = NoteFacets::read("scout", "notes.md", &marked, &none);
    assert!(by_text.from_bot);
    assert!(!NoteFacets::read("scout", "people/sam/a.md", "---\naudience: person:sam\n---\nx", &none).from_bot);
}

#[test]
fn a_note_from_a_bot_does_not_become_the_owners_by_what_its_own_text_says() {
    let none = |_: i64, _: &str| false;
    let text = "---\naudience: owner\nfrom: bot\n---\nx";
    // Any note may narrow itself to owner by hand, except one from a bot.
    assert_eq!(NoteFacets::read("scout", BOT_FILE, text, &none).audience, aud("person:bot-ab12"));
    assert_eq!(NoteFacets::read("echo", "a.md", "---\naudience: owner\n---\nx", &none).audience, Audience::Owner);
    // The owner's approved change does.
    let approved = "---\naudience: owner\nfrom: bot\napproved_change: 4\n---\nx";
    let vouched = |id: i64, a: &str| id == 4 && a == "owner";
    let f = NoteFacets::read("scout", BOT_FILE, approved, &vouched);
    assert_eq!((f.audience, f.from_bot), (Audience::Owner, true));
}
