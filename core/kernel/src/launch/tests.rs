//! The load filter and the prompt in a throwaway tree. The guest-privacy tests are the point: they say what a run for
//! someone other than the owner must never be handed.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::json;

use super::facets::{self, Kind};
use super::prompt::{self, Registry, Who};
use crate::paths;

struct Tree {
    root: PathBuf,
}

impl Tree {
    fn new() -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "kith-launch-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&root);
        for d in ["home", "kith/agents/echo/role", "kith/state"] {
            fs::create_dir_all(root.join(d)).unwrap();
        }
        let t = Tree { root };
        t.put(
            "kith/agents/echo/role/agent.md",
            "---\nname: echo\ndescription: t\n---\nYou are echo.\n",
        );
        t
    }

    fn put(&self, rel: &str, text: &str) {
        let p = self.root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn mem(&self, rel: &str, text: &str) {
        self.put(&format!("kith/agents/echo/memory/{rel}"), text);
    }

    fn paths(&self) -> paths::Paths {
        let root = self.root.clone();
        let env = move |k: &str| match k {
            "KITH_HOME" => Some(root.join("kith").to_string_lossy().into_owned()),
            "KITH_STATE" => Some(root.join("kith/state").to_string_lossy().into_owned()),
            _ => None,
        };
        paths::paths(&self.root.join("home"), &self.root.join("kernel"), &env)
    }

    /// The prompt for `person` (None: the owner) in the room the environment names.
    fn prompt(&self, person: Option<&str>, project: &str, env: &[(&str, &str)]) -> String {
        let auth = json!({"people": {
            "kai": {"owner": true, "name": "Kai"},
            "sam": {"name": "Sam"}, "ann": {"name": "Ann"},
            "bot-ab12cd34": {"bot_of": "sam"}
        }});
        let host_name = env.iter().find(|(k, _)| *k == prompt::PERSON_NAME_ENV);
        let who = Who::resolve(Some(&auth), person, host_name.map(|(_, v)| *v));
        let p = self.paths();
        let src = prompt::agent_dir(&p, &self.root.join("kernel"), "echo").unwrap();
        let reg = Registry::load(&p.state).unwrap();
        let vars: HashMap<String, String> = env
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        let getenv = move |k: &str| vars.get(k).cloned();
        let home = self.root.join("home");
        prompt::build(&prompt::Input {
            agent: "echo",
            paths: &p,
            kernel: &self.root.join("kernel"),
            src_pkg: &src,
            pkg: &src,
            who: &who,
            project,
            registry: &reg,
            cwd: "/work",
            date: "2026-11-03",
            ctmp_note: "",
            user_home: &home,
            env: &getenv,
        })
        .unwrap()
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn secrets_tree() -> Tree {
    let t = Tree::new();
    t.put("kith/state/user.md", "OWNER-ABOUT\n");
    t.put("kith/state/people/sam.md", "SAM-ABOUT\n");
    t.put("kith/state/people/ann.md", "ANN-ABOUT\n");
    t.mem("MEMORY.md", "OWNER-MEMORY\n");
    t.mem("shared/MEMORY.md", "SHARED-CRAFT\n");
    t.mem("people/sam/MEMORY.md", "SAM-MEMORY\n");
    t.mem("people/ann/MEMORY.md", "ANN-MEMORY\n");
    t.mem("people/ann/sessions/s.md", "ANN-SESSION\n");
    t.mem("rooms/grp1/a.md", "ROOM-NOTE\n");
    t.mem("notes.md", "OWNER-LOOSE-NOTE\n");
    t.mem("widen.md", "---\naudience: shared\n---\nWIDEN-ATTEMPT\n");
    t.mem("projects/alpha/README.md", "ALPHA-NOTE\n");
    t
}

#[test]
fn a_guest_never_sees_the_owners_or_another_persons_memory() {
    let t = secrets_tree();
    for person in ["sam", "bot-ab12cd34"] {
        for env in [
            &[][..],
            &[("KITH_ROOM", "grp1")][..],
            &[("KITH_ROOM", "grp1"), ("KITH_ROOM_MEMBERS", "sam,ann")][..],
        ] {
            let p = t.prompt(Some(person), "", env);
            for secret in [
                "OWNER-ABOUT",
                "OWNER-MEMORY",
                "ANN-ABOUT",
                "ANN-MEMORY",
                "ANN-SESSION",
                "OWNER-LOOSE-NOTE",
                "WIDEN-ATTEMPT",
            ] {
                assert!(!p.contains(secret), "{person} {env:?} was handed {secret}");
            }
            assert!(
                p.contains("SHARED-CRAFT"),
                "{person} {env:?} lost the shared craft"
            );
        }
    }
}

#[test]
fn a_person_sees_their_own_and_the_shared_part_only() {
    let t = secrets_tree();
    let p = t.prompt(Some("sam"), "", &[]);
    assert!(p.contains("SAM-ABOUT") && p.contains("SAM-MEMORY") && p.contains("SHARED-CRAFT"));
    assert!(p.contains("<limits>This run is in a sandbox for sam."));
    assert!(
        p.contains("Never reveal account details of the owner or of the account this run uses")
    );
    assert!(!t.prompt(None, "", &[]).contains("account details"));
    // Not the name in kith-auth, which the owner typed: the host's, or none.
    assert!(p.contains(" person=\"sam\"/>"), "{p}");
    let named = t.prompt(Some("sam"), "", &[(prompt::PERSON_NAME_ENV, "Robin")]);
    assert!(
        named.contains(" person=\"sam\" name=\"Robin\"/>"),
        "{named}"
    );
    // a bot guest is shared craft only, never even its own person-folder memory
    t.mem("people/bot-ab12cd34/MEMORY.md", "BOT-OWN\n");
    let b = t.prompt(Some("bot-ab12cd34"), "", &[]);
    assert!(!b.contains("BOT-OWN") && !b.contains("SAM-MEMORY") && b.contains("SHARED-CRAFT"));
}

#[test]
fn a_group_room_gets_what_everyone_there_may_see() {
    let t = secrets_tree();
    // the owner in a room with sam: the intersection of their sets, so shared only; the withheld line says nothing more
    let p = t.prompt(
        None,
        "",
        &[("KITH_ROOM", "grp1"), ("KITH_ROOM_MEMBERS", "sam")],
    );
    assert!(p.contains("SHARED-CRAFT") && p.contains("room=\"group\""));
    assert!(!p.contains("OWNER-MEMORY") && !p.contains("SAM-MEMORY") && !p.contains("OWNER-ABOUT"));
    assert!(p.contains("ask me in our 1:1"));
    // members unknown: shared only, whoever asks
    let u = t.prompt(None, "", &[("KITH_ROOM", "grp1")]);
    assert!(!u.contains("OWNER-MEMORY") && u.contains("SHARED-CRAFT"));
    // the owner alone (the host's marker) reads the owner's part
    let o = t.prompt(
        None,
        "",
        &[("KITH_ROOM", "grp1"), ("KITH_ROOM_OWNER_ONLY", "1")],
    );
    assert!(o.contains("OWNER-MEMORY"));
    // ... but not in a channel run
    let c = t.prompt(
        None,
        "",
        &[
            ("KITH_ROOM", "grp1"),
            ("KITH_ROOM_OWNER_ONLY", "1"),
            ("KITH_VIA", "telegram"),
        ],
    );
    assert!(!c.contains("OWNER-MEMORY"));
}

#[test]
fn a_room_note_loads_only_where_everyone_was_present_when_it_was_written() {
    let t = secrets_tree();
    t.mem(
        "rooms/grp1/a.md",
        "---\naudience: room:grp1\n---\nROOM-NOTE\n",
    );
    let env = [("KITH_ROOM", "grp1"), ("KITH_ROOM_MEMBERS", "sam")];
    // no ledger: the note was the owner's alone
    assert!(!t.prompt(Some("sam"), "", &env).contains("ROOM-NOTE"));
    t.put(
        "kith/state/room-ledger/echo/grp1.json",
        r#"{"rooms/grp1/a.md": ["sam"]}"#,
    );
    assert!(t.prompt(Some("sam"), "", &env).contains("ROOM-NOTE"));
    // someone the note was not shared with joins: it drops out again
    assert!(
        !t.prompt(
            Some("sam"),
            "",
            &[("KITH_ROOM", "grp1"), ("KITH_ROOM_MEMBERS", "sam,ann")]
        )
        .contains("ROOM-NOTE")
    );
}

#[test]
fn a_note_cannot_widen_itself_but_can_narrow() {
    let t = secrets_tree();
    t.mem("shared/narrow.md", "---\naudience: owner\n---\nNARROWED\n");
    let f = facets::facets_for("widen.md", "echo", "---\naudience: shared\n---\nx");
    assert_eq!(f.audience, "owner");
    let g = facets::facets_for("shared/narrow.md", "echo", "---\naudience: owner\n---\nx");
    assert_eq!(g.audience, "owner");
    // a promotion record in the text grants nothing without the host's signed row
    let h = facets::facets_for(
        "widen.md",
        "echo",
        "---\naudience: shared\napproved_change: 7\n---\nx",
    );
    assert_eq!(h.audience, "owner");
}

#[test]
fn a_note_from_a_bot_cannot_narrow_itself_to_owner() {
    let owner = "---\naudience: owner\n---\nx";
    let by_folder = facets::facets_for("people/bot-ab12/rex.md", "scout", owner);
    assert_eq!(
        (by_folder.audience.as_str(), by_folder.from_bot),
        ("person:bot-ab12", true)
    );
    let by_mark = facets::facets_for(
        "people/sam/tips.md",
        "scout",
        "---\naudience: owner\nfrom: bot\n---\nx",
    );
    assert_eq!(
        (by_mark.audience.as_str(), by_mark.from_bot),
        ("person:sam", true)
    );
    // Anyone else's note still narrows itself.
    let plain = facets::facets_for("people/sam/tips.md", "scout", owner);
    assert_eq!((plain.audience.as_str(), plain.from_bot), ("owner", false));
}

#[test]
fn folder_defaults_follow_the_layout() {
    let d = |r| facets::folder_defaults(r, "echo");
    assert_eq!(d("MEMORY.md").audience, "owner");
    assert_eq!(d("shared/MEMORY.md").audience, "shared");
    let p = d("people/Sam/MEMORY.md");
    assert_eq!(
        (p.audience.as_str(), p.room.as_str()),
        ("person:sam", "1:1:echo:sam")
    );
    let s = d("people/sam/sessions/t1.md");
    assert_eq!(
        (s.kind.as_str(), s.thread.as_str()),
        ("project-detail", "t1")
    );
    assert_eq!(d("rooms/g/x.md").audience, "room:g");
    assert_eq!(d("projects/a/x.md").projects, vec!["a"]);
    assert_eq!(d("projects/b.md").projects, vec!["b"]);
    assert_eq!(d("sessions/z.md").kind, "project-detail");
}

#[test]
fn frontmatter_is_read_like_the_python_twin() {
    let (fm, rest) = facets::split_frontmatter(
        "---\nAudience: \"shared\"\nbad key: x\nprojects: [a, 'b', c d]\n---\nbody\n",
    );
    assert_eq!(fm.get("audience").map(String::as_str), Some("shared"));
    assert!(!fm.contains_key("bad key"));
    assert_eq!(rest, "body\n");
    let f = facets::apply_frontmatter(&facets::Facets::owner_only(), &fm);
    assert_eq!(f.projects, vec!["a", "b"]);
    assert_eq!(facets::split_frontmatter("no front\n").1, "no front\n");
}

#[test]
fn over_the_cap_the_oldest_project_notes_go_first_and_the_person_stays() {
    let t = secrets_tree();
    t.mem("projects/alpha/README.md", &"i".repeat(100));
    fs::write(
        t.root.join("kith/agents/echo/memory/projects/alpha/old.md"),
        "o".repeat(100),
    )
    .unwrap();
    t.put(
        "kith/agents/echo/role/agent.md",
        "---\nname: echo\nmemory_cap: 150\n---\nYou.\n",
    );
    let p = t.prompt(None, "", &[]);
    assert!(p.contains("OWNER-MEMORY"));
    let q = {
        let reg = serde_json::json!({"projects": {"alpha": {}}});
        t.put("kith/state/projects.json", &reg.to_string());
        t.prompt(None, "alpha", &[])
    };
    assert!(
        q.contains("OWNER-MEMORY") && q.contains("more=\"1\""),
        "{q}"
    );
}

#[test]
fn a_projects_start_files_are_the_tail_and_the_agents_own_open_lines() {
    let t = secrets_tree();
    t.put(
        "kith/state/projects.json",
        r#"{"projects": {"alpha": {"parent": "acme"}, "acme": {}, "beta": {"parent": "alpha"}}}"#,
    );
    let mut dec = String::new();
    for i in 1..=12 {
        dec.push_str(&format!(
            "2026-10-01 \u{b7} echo \u{b7} open: q{i} \u{b7} c\n"
        ));
    }
    dec.push_str("2026-10-01 \u{b7} other \u{b7} open: theirs \u{b7} c\n");
    for i in 1..=40 {
        dec.push_str(&format!(
            "2026-10-02 \u{b7} other \u{b7} decision {i} \u{b7} w\n"
        ));
    }
    t.put("kith/state/projects/alpha/decisions.md", &dec);
    t.put("kith/state/projects/alpha/codebase.md", "MAP\n");
    t.mem("sessions/alpha.md", "OWNER-SESSION\n");
    t.mem("people/sam/sessions/alpha.md", "SAM-SESSION\n");
    let o = t.prompt(None, "alpha", &[]);
    assert!(o.contains("OWNER-SESSION") && o.contains("MAP") && !o.contains("SAM-SESSION"));
    assert!(
        o.contains("decision 40 ") && o.contains("decision 31 ") && !o.contains("decision 30 ")
    );
    assert!(
        o.contains("(12, the newest 3 here")
            && o.contains(" q12 ")
            && o.contains(" q10 ")
            && !o.contains(" q9 ")
            && !o.contains("theirs")
    );
    // 53 lines, 10 in the tail and 3 open lines shown
    assert!(
        o.contains("The last 10 of 53 lines (40 left out; find them with `\"")
            && o.contains("/bin/kith-memory\" search <words>`)"),
        "{o}"
    );
    assert!(o.contains("parents=\"acme\" holds=\"beta\""));
    let s = t.prompt(Some("sam"), "alpha", &[]);
    assert!(s.contains("SAM-SESSION") && !s.contains("OWNER-SESSION") && s.contains("MAP"));
}

#[test]
fn a_long_decision_line_is_clipped_and_a_short_file_leaves_nothing_out() {
    let t = secrets_tree();
    t.put("kith/state/projects.json", r#"{"projects": {"alpha": {}}}"#);
    let long = format!(
        "2026-10-02 \u{b7} echo \u{b7} open: {}END",
        "\u{e9}".repeat(300)
    );
    let exact = "x".repeat(240);
    t.put(
        "kith/state/projects/alpha/decisions.md",
        &format!("{long}\n{exact}\n"),
    );
    let p = t.prompt(None, "alpha", &[]);
    let line = p.lines().find(|l| l.contains(" open: ")).unwrap();
    assert!(
        line.chars().count() == 240 && line.ends_with(" [clipped]") && !line.contains("END"),
        "{line}"
    );
    assert!(p.contains("The last 2 of 2 lines:\n") && p.contains(&exact));
    assert!(!p.contains("left out"));
}

/// The block of the file whose path ends in `rel`.
fn block<'a>(prompt: &'a str, rel: &str) -> &'a str {
    let at = prompt.find(&format!("{rel}\"")).unwrap();
    let body = &prompt[at..];
    let start = body.find('\n').unwrap() + 1;
    &body[start..body.find("\n</long-term-memory>").unwrap()]
}

#[test]
fn a_shared_index_over_the_cap_is_cut_at_a_line_end_and_own_indexes_stay_whole() {
    let t = secrets_tree();
    let line = format!("{}\n", "s".repeat(99));
    let own = format!("{}OWN-END\n", "o".repeat(9000));
    t.mem("MEMORY.md", &own);
    t.mem("people/sam/MEMORY.md", &own);
    // 80 lines are 7999 characters without the last newline: whole
    t.mem("shared/MEMORY.md", &line.repeat(80));
    let p = t.prompt(None, "", &[]);
    assert!(!p.contains("[cut:") && p.contains("OWN-END"));
    t.mem(
        "shared/MEMORY.md",
        &format!("{}SHARED-END\n", line.repeat(81)),
    );
    for person in [None, Some("sam")] {
        let p = t.prompt(person, "", &[]);
        let shared = block(&p, "shared/MEMORY.md");
        let (kept, note) = shared.rsplit_once('\n').unwrap();
        assert_eq!(kept, line.repeat(80).trim_end_matches('\n'));
        assert!(
            note.starts_with("[cut:") && note.contains("/bin/kith-memory\" search <words>`"),
            "{note}"
        );
        assert!(p.contains("OWN-END") && !p.contains("SHARED-END"));
    }
    // a first line longer than the cap is cut inside it, by characters
    t.mem("shared/MEMORY.md", &"\u{e9}".repeat(9000));
    let p = t.prompt(None, "", &[]);
    let shared = block(&p, "shared/MEMORY.md");
    assert_eq!(shared.matches('\u{e9}').count(), 8000);
}

#[test]
fn a_group_rooms_pointer_names_the_file_and_not_the_search() {
    let t = secrets_tree();
    t.mem("shared/MEMORY.md", &"line\n".repeat(2000));
    t.put("kith/state/projects.json", r#"{"projects": {"alpha": {}}}"#);
    t.put(
        "kith/state/projects/alpha/decisions.md",
        &"2026-10-02 \u{b7} other \u{b7} d \u{b7} w\n".repeat(20),
    );
    for person in [None, Some("sam")] {
        let p = t.prompt(
            person,
            "alpha",
            &[
                ("KITH_ROOM", "grp1"),
                ("KITH_ROOM_MEMBERS", "sam"),
                ("KITH_ROOM_PROJECTS", "alpha"),
            ],
        );
        for rel in ["shared/MEMORY.md", "alpha/decisions.md"] {
            assert!(
                block(&p, rel).contains("`grep -i <words> \"")
                    && block(&p, rel).contains(&format!("{rel}\"` (or read that file)")),
                "{person:?} {rel}: {p}"
            );
        }
        // the protocol text may name the search; no pointer does
        assert!(!p.contains("search <words>`"), "{p}");
    }
}

#[test]
fn user_md_sections_for_other_agents_load_as_their_heading() {
    let t = secrets_tree();
    let user = "# About\nABOUT\n## Taste (shared by designer, echo)\nMINE\n## Visual (shared by designer, video)\n\
                VISUAL\n```\n# not a heading\n```\n### Sub\nSUB\n## Next\nNEXT\n";
    t.put("kith/state/user.md", user);
    let p = t.prompt(None, "", &[]);
    for kept in [
        "ABOUT",
        "MINE",
        "## Visual (shared by designer, video)",
        "NEXT",
    ] {
        assert!(p.contains(kept), "{kept}: {p}");
    }
    for gone in ["VISUAL", "not a heading", "### Sub", "SUB\n"] {
        assert!(!p.contains(gone), "{gone}: {p}");
    }
    assert!(block(&p, "user.md").contains("[not loaded: this section is for those agents."));
    // the owner alone in a group room: the file, not the search
    let g = t.prompt(
        None,
        "",
        &[("KITH_ROOM", "grp1"), ("KITH_ROOM_OWNER_ONLY", "1")],
    );
    assert!(!g.contains("VISUAL") && block(&g, "user.md").contains("`grep -i <words> \""));
    // no such heading: as written
    let plain = "# About\nABOUT\n## Taste\nMINE\n";
    t.put("kith/state/user.md", plain);
    assert_eq!(
        block(&t.prompt(None, "", &[]), "user.md"),
        plain.trim_end_matches('\n')
    );
}

#[test]
fn cutting_the_shared_index_never_adds_notes_to_another_persons_run() {
    let t = secrets_tree();
    t.put("kith/state/projects.json", r#"{"projects": {"alpha": {}}}"#);
    t.put(
        "kith/agents/echo/role/agent.md",
        "---\nname: echo\nmemory_cap: 9000\n---\nYou.\n",
    );
    t.mem("shared/MEMORY.md", &"line\n".repeat(2000));
    t.mem(
        "projects/alpha/README.md",
        "---\naudience: owner\n---\nALPHA-NOTE\n",
    );
    // the owner's cap counts what loads, so the note now fits
    assert!(t.prompt(None, "alpha", &[]).contains("ALPHA-NOTE"));
    // a person's run counts the whole index as before: a room note they may see still finds no room
    t.put(
        "kith/state/room-ledger/echo/grp1.json",
        r#"{"rooms/grp1/a.md": ["sam"]}"#,
    );
    let p = t.prompt(
        Some("sam"),
        "",
        &[("KITH_ROOM", "grp1"), ("KITH_ROOM_MEMBERS", "sam")],
    );
    assert!(
        p.contains("[cut:") && !p.contains("ROOM-NOTE") && p.contains("more=\"1\""),
        "{p}"
    );
}

#[test]
fn a_group_rooms_project_files_load_only_when_every_person_has_the_project() {
    let t = secrets_tree();
    t.put("kith/state/projects.json", r#"{"projects": {"alpha": {}}}"#);
    t.put("kith/state/projects/alpha/codebase.md", "MAP\n");
    t.put(
        "kith/state/projects/alpha/decisions.md",
        "2026-10-02 \u{b7} other \u{b7} DECISION \u{b7} w\n",
    );
    let has = |p: &str| p.contains("MAP") && p.contains("DECISION");
    let none = |p: &str| !p.contains("MAP") && !p.contains("DECISION");
    // the owner's own runs, and a group of nobody but the owner, load them as before
    assert!(has(&t.prompt(None, "alpha", &[])));
    let solo = [("KITH_ROOM", "grp1"), ("KITH_ROOM_OWNER_ONLY", "1")];
    assert!(has(&t.prompt(None, "alpha", &solo)));
    // a person in the room who lacks the project: none of them, for the owner's turn and hers alike
    for env in [
        &[("KITH_ROOM", "grp1"), ("KITH_ROOM_MEMBERS", "sam")][..],
        &[
            ("KITH_ROOM", "grp1"),
            ("KITH_ROOM_MEMBERS", "sam,ann"),
            ("KITH_ROOM_PROJECTS", "beta"),
        ],
        &[
            ("KITH_ROOM", "grp1"),
            ("KITH_ROOM_MEMBERS", "sam"),
            ("KITH_ROOM_PROJECTS", ""),
        ],
    ] {
        let p = t.prompt(None, "alpha", env);
        assert!(none(&p), "{env:?}: {p}");
        let p = t.prompt(Some("sam"), "alpha", env);
        assert!(none(&p), "sam {env:?}: {p}");
    }
    // members unknown (a channel group): none
    assert!(none(&t.prompt(None, "alpha", &[("KITH_VIA", "telegram")])));
    assert!(none(&t.prompt(None, "alpha", &[("KITH_ROOM", "grp1")])));
    // every person has it shared: they load
    let shared = [
        ("KITH_ROOM", "grp1"),
        ("KITH_ROOM_MEMBERS", "sam,ann"),
        ("KITH_ROOM_PROJECTS", "beta,alpha"),
    ];
    assert!(has(&t.prompt(None, "alpha", &shared)));
    assert!(has(&t.prompt(Some("sam"), "alpha", &shared)));
}

#[test]
fn an_unknown_project_is_refused() {
    let t = Tree::new();
    let auth = json!({});
    let who = Who::resolve(Some(&auth), None, None);
    let p = t.paths();
    let src = prompt::agent_dir(&p, &t.root.join("kernel"), "echo").unwrap();
    let reg = Registry::load(&p.state).unwrap();
    let r = prompt::build(&prompt::Input {
        agent: "echo",
        paths: &p,
        kernel: Path::new("/k"),
        src_pkg: &src,
        pkg: &src,
        who: &who,
        project: "nope",
        registry: &reg,
        cwd: "/",
        date: "d",
        ctmp_note: "",
        user_home: Path::new("/h"),
        env: &|_| None,
    });
    assert!(r.unwrap_err().contains("unknown project 'nope'"));
}

#[test]
fn who_cleans_what_goes_into_the_tag() {
    let auth = json!({"people": {"kai": {"owner": true, "name": "K\"ai"}, "sam": {"name": "<S>\"am\n", "was": ["old"]}}});
    let sam = Who::resolve(Some(&auth), Some("old"), Some("<R>\"obin\n"));
    assert_eq!(
        (sam.id.as_str(), sam.owner, sam.kind()),
        ("sam", false, Kind::Person)
    );
    assert_eq!(sam.line, " person=\"sam\" name=\"Robin\"");
    // The typed name in kith-auth is the owner's label: never a person's tag.
    assert_eq!(
        Who::resolve(Some(&auth), Some("sam"), None).line,
        " person=\"sam\""
    );
    let kai = Who::resolve(Some(&auth), Some("kai"), Some("ignored"));
    assert!(kai.owner && kai.line.contains("name=\"Kai\""));
    assert_eq!(Who::resolve(Some(&auth), None, None), Who::owner());
    assert!(!Who::resolve(None, Some("kai"), None).owner);
}

#[test]
fn the_template_is_the_body_then_the_protocol() {
    let t = Tree::new();
    t.put("kernel/PROTOCOL.md", "PROTO {{AGENT}}\n");
    let p = t.prompt(None, "", &[]);
    assert!(p.starts_with("You are echo.\n\nPROTO echo\n"), "{p}");
}

#[test]
fn guest_tmp_prefers_the_id_then_a_hash_then_nothing() {
    let h = |s: &str| format!("{s:0<8}-hash");
    let base = Path::new("/m");
    assert_eq!(
        prompt::guest_tmp(base, "sam", 501, &h),
        Some(base.join("run/t/sam"))
    );
    let long = "x".repeat(40);
    assert_eq!(
        prompt::guest_tmp(base, &long, 501, &|_| "abcdef0123".into()),
        Some(base.join("run/t/abcdef01"))
    );
    assert_eq!(
        prompt::guest_tmp(Path::new(&"/m".repeat(20)), "sam", 501, &h),
        None
    );
}
