//! The settings of a launch in a throwaway tree. The guest tests are the point: a run for someone other than the owner
//! must have every other agent's folder, the owner's user.md and everyone else's files denied, and its sandbox closed.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};

use super::settings::{self, Input, Member};
use super::{machine, mcp};
use crate::paths::{self, Paths};

struct Tree {
    root: PathBuf,
    /// The program the room-ledger hooks name (None: bin/kith-room-ledger, the stub).
    ledger_bin: Option<&'static str>,
    /// The program the `SessionStart` hook of the cost ledger names (None: no cost hook).
    cost_bin: Option<&'static str>,
    /// The program the auto-mode hooks name (None: the script bin/kith-permit).
    permit_bin: Option<&'static str>,
    threads_bin: Option<&'static str>,
    /// What `KITH_RUN_OUTBOX` says (None: unset).
    run_outbox: Option<String>,
    /// Other variables the launch environment holds (name, value).
    env: Vec<(&'static str, String)>,
}

impl Tree {
    fn new() -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let root = fs::canonicalize(std::env::temp_dir())
            .unwrap()
            .join(format!(
                "kith-settings-test-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::SeqCst)
            ));
        let _ = fs::remove_dir_all(&root);
        for d in ["home", "kernel/bin", "kith/state"] {
            fs::create_dir_all(root.join(d)).unwrap();
        }
        let t = Tree {
            root,
            ledger_bin: None,
            cost_bin: None,
            permit_bin: Some("/usr/local/bin/kith"),
            threads_bin: None,
            run_outbox: None,
            env: vec![],
        };
        t.put(
            "kith/agents/echo/role/agent.md",
            "---\nname: echo\ndescription: t\n---\nYou are echo.\n",
        );
        t.put(
            "kith/agents/echo/role/settings.json",
            r#"{"permissions": {"allow": ["Bash(python3:*)", "Bash(git status:*)"]}}"#,
        );
        t.put(
            "kith/agents/other/role/agent.md",
            "---\nname: other\ndescription: t\n---\nOther.\n",
        );
        t.put("kith/agents/other/memory/MEMORY.md", "other\n");
        t.put("kith/agents/echo/memory/MEMORY.md", "owner\n");
        t.put("kith/agents/echo/memory/shared/MEMORY.md", "shared\n");
        t.put("kith/agents/echo/memory/people/sam/MEMORY.md", "sam\n");
        t.put("kith/agents/echo/memory/people/ann/MEMORY.md", "ann\n");
        t.put("kith/agents/echo/files/people/ann/note.md", "ann\n");
        t.put("kith/agents/echo/files/report.md", "owner output\n");
        t.put("kith/state/user.md", "owner\n");
        t.put("kith/state/people/sam.md", "sam\n");
        t.put("kith/state/people/ann.md", "ann\n");
        t
    }

    fn put(&self, rel: &str, text: &str) {
        let p = self.root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn paths(&self) -> Paths {
        let root = self.root.clone();
        let env = move |k: &str| match k {
            "KITH_HOME" => Some(root.join("kith").to_string_lossy().into_owned()),
            "KITH_STATE" => Some(root.join("kith/state").to_string_lossy().into_owned()),
            _ => None,
        };
        paths::paths(&self.root.join("home"), &self.root.join("kernel"), &env)
    }

    fn settings(
        &self,
        member: &Member,
        caller_mode: &str,
    ) -> Result<settings::Output, settings::Refusal> {
        self.settings_with(member, caller_mode, Some("2.1.309"))
    }

    fn settings_with(
        &self,
        member: &Member,
        caller_mode: &str,
        claude_version: Option<&str>,
    ) -> Result<settings::Output, settings::Refusal> {
        self.settings_bin(
            member,
            caller_mode,
            claude_version,
            "/usr/local/bin/kith",
            false,
        )
    }

    /// The owner's own launch at their terminal (`Input::owner_via_terminal`), `caller_mode` typed on the command line
    /// (`""`: nothing typed).
    fn settings_typed(
        &self,
        member: &Member,
        caller_mode: &str,
    ) -> Result<settings::Output, settings::Refusal> {
        self.settings_bin(
            member,
            caller_mode,
            Some("2.1.309"),
            "/usr/local/bin/kith",
            true,
        )
    }

    fn settings_bin(
        &self,
        member: &Member,
        caller_mode: &str,
        claude_version: Option<&str>,
        kith_bin: &str,
        owner_via_terminal: bool,
    ) -> Result<settings::Output, settings::Refusal> {
        self.settings_run(
            member,
            caller_mode,
            claude_version,
            kith_bin,
            owner_via_terminal,
            (true, "kith/agents/echo/files/people/sam", &[]),
        )
    }

    /// The owner's launch on codex (not Claude), starting in `cwd` (a path under the tree's root), with the project
    /// folders `projects`.
    fn codex(&self, cwd: &str, projects: &[String]) -> Result<settings::Output, settings::Refusal> {
        self.settings_run(
            &Member::owner(),
            "",
            None,
            "/usr/local/bin/kith",
            false,
            (false, cwd, projects),
        )
    }

    /// `codex` in the agent's own folder, `caller_mode` given, at the owner's terminal or not.
    fn codex_mode(&self, caller_mode: &str, owner_via_terminal: bool) -> settings::Output {
        self.settings_run(
            &Member::owner(),
            caller_mode,
            None,
            "/usr/local/bin/kith",
            owner_via_terminal,
            (false, "kith/agents/echo", &[]),
        )
        .unwrap()
    }

    fn settings_run(
        &self,
        member: &Member,
        caller_mode: &str,
        claude_version: Option<&str>,
        kith_bin: &str,
        owner_via_terminal: bool,
        (claude, cwd, project_dirs): (bool, &str, &[String]),
    ) -> Result<settings::Output, settings::Refusal> {
        let p = self.paths();
        let kernel = self.root.join("kernel");
        let src_pkg = self.root.join("kith/agents/echo/role");
        let home = self.root.join("home");
        let folders = settings::Folders::new(&p, &src_pkg, "echo", member);
        settings::prepare_folders(&p, &folders, member).unwrap();
        let env = |k: &str| {
            if let Some((_, v)) = self.env.iter().find(|(n, _)| *n == k) {
                return Some(v.clone());
            }
            (k == "KITH_RUN_OUTBOX")
                .then(|| self.run_outbox.clone())
                .flatten()
        };
        let cwd = self.root.join(cwd).to_string_lossy().into_owned();
        let input = Input {
            agent: "echo",
            paths: &p,
            kernel: &kernel,
            src_pkg: &src_pkg,
            pkg: &src_pkg,
            member,
            claude,
            caller_mode,
            project: "",
            folder_project: Ok(""),
            project_dirs,
            cwd: &cwd,
            user_home: &home,
            kith_bin: Some(kith_bin),
            fence_bin: Some("/usr/local/bin/kith"),
            ledger_bin: self.ledger_bin,
            cost_bin: self.cost_bin,
            permit_bin: self.permit_bin,
            threads_bin: self.threads_bin,
            plugins_json: "[]",
            owner_terminal: false,
            owner_via_terminal,
            typed_bypass: owner_via_terminal && caller_mode == "bypassPermissions",
            api_helper: "",
            once_id: "0123456789abcdef0123456789abcdef",
            developer_dir: "",
            ctmp: "",
            claude_version,
            guest_domains: Ok(&[]),
            windows: false,
            env: &env,
        };
        settings::build(&input)
    }

    #[allow(clippy::unused_self)] // called like its siblings, on the tree
    fn guest(&self, id: &str, mode: &str) -> Member {
        Member {
            owner: false,
            id: id.to_owned(),
            trusted: false,
            mode: mode.to_owned(),
            deny: vec!["Bash(curl:*)".to_owned()],
        }
    }
}

fn strs(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn guest_denies_every_other_agent_and_the_owner_files() {
    let t = Tree::new();
    let out = t.settings(&t.guest("sam", "acceptEdits"), "plan").unwrap();
    let s = out.settings.unwrap();
    let deny = strs(&s["permissions"]["deny"]);
    let root = t.root.to_string_lossy().into_owned();
    let has = |rule: String| assert!(deny.contains(&rule), "missing {rule}");
    for tool in ["Read", "Edit"] {
        has(format!("{tool}(/{root}/kith/agents/other/**)"));
        // the owner's memory and outputs, and everyone else's, by name
        has(format!("{tool}(/{root}/kith/agents/echo/memory/MEMORY.md)"));
        has(format!(
            "{tool}(/{root}/kith/agents/echo/memory/people/ann/**)"
        ));
        has(format!("{tool}(/{root}/kith/agents/echo/files/report.md)"));
        has(format!(
            "{tool}(/{root}/kith/agents/echo/files/people/ann/**)"
        ));
        has(format!("{tool}(/{root}/kith/state/people/ann.md)"));
    }
    has(format!("Read(/{root}/kith/state/user.md)"));
    // their own memory and their own person file are not denied
    for tool in ["Read", "Edit"] {
        for own in [
            format!("{tool}(/{root}/kith/agents/echo/memory/people/sam/**)"),
            format!("{tool}(/{root}/kith/state/people/sam.md)"),
        ] {
            assert!(!deny.contains(&own), "own path denied: {own}");
        }
    }
    // the membership's own deny comes first of the guest rules, and the secrets stay denied
    assert!(deny.contains(&"Bash(curl:*)".to_owned()));
    assert!(
        deny.iter()
            .any(|d| d.starts_with("Read(/") && d.contains("/state/secrets/**"))
    );
    // the membership's mode stands, whatever the caller asked
    assert_eq!(out.permission_mode.as_deref(), Some("acceptEdits"));
}

#[test]
fn guest_sandbox_is_closed_and_fails_closed() {
    let t = Tree::new();
    let s = t
        .settings(&t.guest("sam", "default"), "")
        .unwrap()
        .settings
        .unwrap();
    let sb = &s["sandbox"];
    assert_eq!(sb["enabled"], json!(true));
    assert_eq!(sb["failIfUnavailable"], json!(true));
    assert_eq!(sb["allowUnsandboxedCommands"], json!(false));
    assert_eq!(strs(&sb["filesystem"]["denyRead"])[0], "/");
    let root = t.root.to_string_lossy().into_owned();
    // the other agent's folder is unreadable by Bash too, the allowlist opens only what the run was given
    assert!(strs(&sb["filesystem"]["denyRead"]).contains(&format!("{root}/kith/agents/other")));
    assert!(
        strs(&sb["filesystem"]["allowRead"])
            .contains(&format!("{root}/kith/agents/echo/memory/people/sam"))
    );
    assert!(
        !strs(&sb["filesystem"]["allowRead"])
            .iter()
            .any(|p| p.contains("agents/other"))
    );
    // the file tools are fenced by the readfence hook, not by a permission switch
    assert!(
        s["permissions"]
            .get("blockReadsOutsideWorkingDirectories")
            .is_none()
    );
    assert!(
        s["hooks"]["PreToolUse"]
            .as_array()
            .unwrap()
            .iter()
            .any(|h| h["hooks"][0]["command"].as_str().is_some_and(|c| c
                .starts_with("out=$(/usr/local/bin/kith kernel readfence --root ")
                && c.contains(") || out=")
                && !c.contains("kith_readfence.py")))
    );
    // no broad Bash rule for an untrusted guest
    let allow = strs(&s["permissions"]["allow"]);
    assert!(!allow.contains(&"Bash(python3:*)".to_owned()));
    assert!(allow.contains(&"Bash(git status:*)".to_owned()));
    // a guest's memory write that cannot be checked is refused
    let hook = s["hooks"]["PreToolUse"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    assert!(hook.starts_with("out=$(") && hook.contains("permissionDecision"));
}

/// The toolfence hook of a settings file: its command line, when it is there with no matcher.
fn tool_fence(s: &Value) -> Option<&str> {
    s["hooks"]["PreToolUse"].as_array()?.iter().find_map(|h| {
        let c = h["hooks"][0]["command"].as_str()?;
        (c.contains(" kernel toolfence)") && h.get("matcher").is_none()).then_some(c)
    })
}

#[test]
fn every_run_but_the_owners_has_the_tool_fence() {
    let mut t = Tree::new();
    let hidden = |s: &Value| {
        let deny = strs(&s["permissions"]["deny"]);
        crate::toolfence::HIDDEN
            .iter()
            .filter(|n| deny.contains(&(**n).to_owned()))
            .count()
    };
    // a 1:1 guest and a bot guest, then a person in a group room: the settings step tells them apart from the owner only
    for (room, id) in [
        (None, "sam"),
        (None, "bot:helper"),
        (Some("telegram:-1001"), "room-sam"),
    ] {
        t.env = room
            .map(|r| vec![("KITH_ROOM", r.to_owned()), ("KITH_PERSON", id.to_owned())])
            .unwrap_or_default();
        let s = t
            .settings(&t.guest(id, "default"), "")
            .unwrap()
            .settings
            .unwrap();
        let c = tool_fence(&s).unwrap_or_else(|| panic!("{id}: no tool fence"));
        assert!(
            c.starts_with("out=$(/usr/local/bin/kith kernel toolfence) || out=")
                && c.contains("the tool check could not run"),
            "{c}"
        );
        assert_eq!(hidden(&s), crate::toolfence::HIDDEN.len(), "{id}");
    }
    t.env = vec![];
    let s = t.settings(&Member::owner(), "").unwrap().settings.unwrap();
    assert!(tool_fence(&s).is_none());
    assert_eq!(hidden(&s), 0);
}

#[cfg(unix)]
#[test]
fn guest_may_read_the_kith_program_and_every_link_on_the_way_to_it() {
    // ~/.local/bin/kith -> ~/.kith/cli/current/bin/kith, cli/current -> 0.1: a guest's stub starts `kith kernel project-id`,
    // and the sandbox reads each link as a link before it follows it. `link_chain` follows the file's own links; the link in the
    // middle of a path (cli/current) is added by the walk up from each allowed path, which the last assertion below pins.
    let t = Tree::new();
    let root = t.root.clone();
    t.put("home/.kith/cli/0.1/bin/kith", "#!/bin/sh\n");
    std::os::unix::fs::symlink("0.1", root.join("home/.kith/cli/current")).unwrap();
    fs::create_dir_all(root.join("home/.local/bin")).unwrap();
    let via = root.join("home/.local/bin/kith");
    std::os::unix::fs::symlink(root.join("home/.kith/cli/current/bin/kith"), &via).unwrap();
    let s = t
        .settings_bin(
            &t.guest("sam", "default"),
            "",
            Some("2.1.309"),
            via.to_str().unwrap(),
            false,
        )
        .unwrap()
        .settings
        .unwrap();
    let allow = strs(&s["sandbox"]["filesystem"]["allowRead"]);
    let r = root.to_string_lossy().into_owned();
    for want in [
        format!("{r}/home/.local/bin/kith"),
        format!("{r}/home/.kith/cli/current/bin/kith"),
        format!("{r}/home/.kith/cli/0.1/bin/kith"),
        // the link on the way to the allowed file is allowed as a link
        format!("{r}/home/.kith/cli/current"),
    ] {
        assert!(allow.contains(&want), "{want} missing from {allow:?}");
    }
    // and nothing else of the Kith folder: the folder itself stays denied whole
    assert!(!allow.contains(&format!("{r}/home/.kith")));
}

#[test]
fn guest_needs_a_new_enough_claude_code() {
    let t = Tree::new();
    let m = t.guest("sam", "default");
    for v in [None, Some("2.1.294"), Some("1.9.999")] {
        let e = t.settings_with(&m, "", v).err().unwrap();
        assert_eq!(e.code, 3);
        assert!(e.message.contains("2.1.295"));
    }
    assert!(t.settings_with(&m, "", Some("2.1.295")).is_ok());
    assert!(t.settings_with(&m, "", Some("2.10.0")).is_ok());
}

#[test]
fn guest_without_a_readfence_program_does_not_run() {
    let t = Tree::new();
    let p = t.paths();
    let home = t.root.join("home");
    let src_pkg = t.root.join("kith/agents/echo/role");
    let kernel = t.root.join("kernel");
    let member = t.guest("sam", "default");
    let env = |_: &str| None;
    let cwd = home.to_string_lossy().into_owned();
    let files = settings::Folders::new(&p, &src_pkg, "echo", &member);
    settings::prepare_folders(&p, &files, &member).unwrap();
    let e = settings::build(&Input {
        agent: "echo",
        paths: &p,
        kernel: &kernel,
        src_pkg: &src_pkg,
        pkg: &src_pkg,
        member: &member,
        claude: true,
        caller_mode: "",
        project: "",
        folder_project: Ok(""),
        project_dirs: &[],
        cwd: &cwd,
        user_home: &home,
        kith_bin: Some("/usr/local/bin/kith"),
        fence_bin: None,
        ledger_bin: None,
        cost_bin: None,
        permit_bin: None,
        threads_bin: None,
        plugins_json: "[]",
        owner_terminal: false,
        owner_via_terminal: false,
        typed_bypass: false,
        api_helper: "",
        once_id: "x",
        developer_dir: "",
        ctmp: "",
        claude_version: Some("2.1.309"),
        guest_domains: Ok(&[]),
        windows: false,
        env: &env,
    })
    .err()
    .unwrap();
    assert_eq!(e.code, 3);
    assert!(e.message.contains("readfence"));
    assert!(!e.message.contains("kith_readfence.py"));
}

#[test]
fn guest_work_dir_is_never_the_home_folder() {
    let t = Tree::new();
    let p = t.paths();
    let home = t.root.join("home");
    let src_pkg = t.root.join("kith/agents/echo/role");
    let kernel = t.root.join("kernel");
    let member = t.guest("sam", "default");
    let env = |_: &str| None;
    let cwd = home.to_string_lossy().into_owned();
    let files = settings::Folders::new(&p, &src_pkg, "echo", &member);
    settings::prepare_folders(&p, &files, &member).unwrap();
    let out = settings::build(&Input {
        agent: "echo",
        paths: &p,
        kernel: &kernel,
        src_pkg: &src_pkg,
        pkg: &src_pkg,
        member: &member,
        claude: true,
        caller_mode: "",
        project: "",
        folder_project: Ok(""),
        project_dirs: &[],
        cwd: &cwd,
        user_home: &home,
        kith_bin: Some("/usr/local/bin/kith"),
        fence_bin: Some("/usr/local/bin/kith"),
        ledger_bin: None,
        cost_bin: None,
        permit_bin: None,
        threads_bin: None,
        plugins_json: "[]",
        owner_terminal: false,
        owner_via_terminal: false,
        typed_bypass: false,
        api_helper: "",
        once_id: "x",
        developer_dir: "",
        ctmp: "",
        claude_version: Some("2.1.309"),
        guest_domains: Ok(&[]),
        windows: false,
        env: &env,
    })
    .unwrap();
    assert_eq!(out.cwd, files.files);
    assert!(
        out.warnings
            .iter()
            .any(|w| w.contains("wider than a guest may read"))
    );
}

/// A run started in `cwd` (from the tree's root) with the Kith folder spelled `kith` and the home folder `home`:
/// (where it works, whether it was told that was too wide, the person's files folder).
#[cfg(unix)]
fn started_in(t: &Tree, owner: bool, kith: &str, cwd: &str, home: &str) -> (String, bool, String) {
    let (out, files) = launched_in(t, owner, kith, cwd, home, "", &[]);
    let wide = out
        .warnings
        .iter()
        .any(|w| w.contains("wider than a guest may read"));
    (out.cwd, wide, files)
}

/// [`started_in`] for a run given `project` (its folders: `project_dirs`), as the host names it with `-p`; `cwd` is that
/// project's. A person's run is in their own 1:1. Returns what was built and the person's files folder.
#[cfg(unix)]
fn launched_in(
    t: &Tree,
    owner: bool,
    kith: &str,
    cwd: &str,
    home: &str,
    project: &str,
    project_dirs: &[String],
) -> (settings::Output, String) {
    let root = t.root.clone();
    let spelled = root.join(kith);
    let env = |k: &str| match k {
        "KITH_HOME" => Some(spelled.to_string_lossy().into_owned()),
        "KITH_STATE" => Some(spelled.join("state").to_string_lossy().into_owned()),
        _ => None,
    };
    let home = root.join(home);
    let kernel = root.join("kernel");
    let p = paths::paths(&home, &kernel, &env);
    let src_pkg = spelled.join("agents/echo/role");
    let member = if owner {
        Member::owner()
    } else {
        t.guest("sam", "default")
    };
    let files = settings::Folders::new(&p, &src_pkg, "echo", &member);
    settings::prepare_folders(&p, &files, &member).unwrap();
    let cwd = root.join(cwd).to_string_lossy().into_owned();
    let run_env = |k: &str| match k {
        "KITH_ROOM" if !project.is_empty() => Some("1:1:echo:sam".to_owned()),
        "KITH_PERSON" if !project.is_empty() => Some("sam".to_owned()),
        _ => None,
    };
    let out = settings::build(&Input {
        agent: "echo",
        paths: &p,
        kernel: &kernel,
        src_pkg: &src_pkg,
        pkg: &src_pkg,
        member: &member,
        claude: true,
        caller_mode: "",
        project,
        folder_project: Ok(project),
        project_dirs,
        cwd: &cwd,
        user_home: &home,
        kith_bin: Some("/usr/local/bin/kith"),
        fence_bin: Some("/usr/local/bin/kith"),
        ledger_bin: None,
        cost_bin: None,
        permit_bin: None,
        threads_bin: None,
        plugins_json: "[]",
        owner_terminal: false,
        owner_via_terminal: false,
        typed_bypass: false,
        api_helper: "",
        once_id: "x",
        developer_dir: "",
        ctmp: "",
        claude_version: Some("2.1.309"),
        guest_domains: Ok(&[]),
        windows: false,
        env: &run_env,
    })
    .unwrap();
    (out, files.files)
}

#[cfg(unix)]
#[test]
fn a_link_does_not_hide_that_a_guests_work_dir_is_too_wide() {
    let t = Tree::new();
    t.put("kith-old/README.md", "old\n");
    t.put("work/site/README.md", "site\n");
    let link = |to: &str, name: &str| {
        std::os::unix::fs::symlink(t.root.join(to), t.root.join(name)).unwrap();
    };
    link("kith", "linked");
    link(".", "above");
    link("home", "homelink");
    link("kith-old", "linked-old");
    let at = |p: &str| t.root.join(p).to_string_lossy().into_owned();

    for (kith, cwd) in [
        ("linked", "kith"), // the Kith folder through a link, the work dir by its real path
        ("kith", "linked"), // the reverse: a link to the work dir itself
        ("kith", "above"),  // a link to a folder that holds it
        ("kith", "homelink"), // the home folder through a link
    ] {
        let (got, wide, files) = started_in(&t, false, kith, cwd, "home");
        assert_eq!((got, wide), (files, true), "{kith} {cwd}");
    }

    // a similar name, and an ordinary project leave the run where it was
    for (kith, cwd) in [
        ("kith", "kith-old"),
        ("linked", "kith-old"),
        ("linked", "work/site"),
        ("kith", "linked-old"),
    ] {
        let (got, wide, _) = started_in(&t, false, kith, cwd, "home");
        assert_eq!((got, wide), (at(cwd), false), "{kith} {cwd}");
    }

    // their own files folder under another spelling stays as spelled, without a warning
    let own = "kith/agents/echo/files/people/sam";
    let (got, wide, _) = started_in(&t, false, "linked", own, "home");
    assert_eq!((got, wide), (at(own), false));

    for (kith, cwd) in [("linked", "kith"), ("kith", "linked")] {
        let (got, wide, _) = started_in(&t, true, kith, cwd, "home");
        assert_eq!((got, wide), (at(cwd), false), "owner {kith} {cwd}");
    }

    // the folder the home folder lies in: neither the Kith folder nor anything the run is given is under it
    t.put("people/me/README.md", "me\n");
    link("people", "linked-people");
    for cwd in ["people", "linked-people"] {
        let (got, wide, files) = started_in(&t, false, "kith", cwd, "people/me");
        assert_eq!((got, wide), (files, true), "{cwd}");
    }
}

/// A project the guest was given may be the repo that holds the agent folders: their run still does not work there.
/// This reads the lists the sandbox is given; `kith-guest-sandbox-check` tries the same paths for real.
#[cfg(unix)]
#[test]
fn a_granted_project_that_holds_the_agent_folders_is_closed_by_the_lists() {
    let t = Tree::new();
    t.put("kith/agents/other/files/report.md", "other\n");
    t.put("kith/state/secrets/key", "dummy\n");
    std::os::unix::fs::symlink(t.root.join("kith"), t.root.join("linked")).unwrap();
    let repo = t.root.join("kith").to_string_lossy().into_owned();
    let dirs = [repo.clone()];
    let (out, files) = launched_in(&t, false, "linked", "kith", "home", "dev", &dirs);
    assert_eq!(out.cwd, files);

    let s = out.settings.expect("claude settings");
    let listed = |name: &str| -> Vec<String> {
        s["sandbox"]["filesystem"][name]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect()
    };
    // The entries as written: both spellings of a folder are listed, and following `/var` would open the whole tree.
    let under = |list: &[String], rel: &str| {
        let path = t.root.join("kith").join(rel);
        list.iter().any(|x| x != "/" && path.starts_with(x))
    };
    let (read, write) = (listed("allowRead"), listed("allowWrite"));
    for rel in [
        "agents/other/memory/MEMORY.md",
        "agents/other/files/report.md",
        "agents/echo/files/people/ann/note.md",
        "state/user.md",
        "state/secrets/key",
    ] {
        assert!(!under(&read, rel), "read {rel}: {read:?}");
        assert!(!under(&write, rel), "write {rel}: {write:?}");
    }
    let own = "agents/echo/files/people/sam/own.txt";
    assert!(under(&read, own) && under(&write, own));
}

/// A guest's run in a group room, its cwd the project's folder: (cwd, warnings, `add_dirs`, their files folder).
fn guest_in_project(
    t: &Tree,
    room: &str,
    shared: Option<&str>,
) -> (String, Vec<String>, Vec<String>, String) {
    let p = t.paths();
    let home = t.root.join("home");
    let src_pkg = t.root.join("kith/agents/echo/role");
    let kernel = t.root.join("kernel");
    let member = t.guest("sam", "default");
    t.put("work/site/README.md", "site\n");
    t.put("kith/state/projects/site/codebase.md", "map\n");
    let site = t.root.join("work/site").to_string_lossy().into_owned();
    let (room, shared) = (room.to_owned(), shared.map(str::to_owned));
    let env = move |k: &str| match k {
        "KITH_ROOM" => Some(room.clone()),
        "KITH_PERSON" => Some("sam".to_owned()),
        "KITH_ROOM_PROJECTS" => shared.clone(),
        _ => None,
    };
    let files = settings::Folders::new(&p, &src_pkg, "echo", &member);
    settings::prepare_folders(&p, &files, &member).unwrap();
    let dirs = [site.clone()];
    let out = settings::build(&Input {
        agent: "echo",
        paths: &p,
        kernel: &kernel,
        src_pkg: &src_pkg,
        pkg: &src_pkg,
        member: &member,
        claude: true,
        caller_mode: "",
        project: "site",
        folder_project: Ok(""),
        project_dirs: &dirs,
        cwd: &site,
        user_home: &home,
        kith_bin: Some("/usr/local/bin/kith"),
        fence_bin: Some("/usr/local/bin/kith"),
        ledger_bin: None,
        cost_bin: None,
        permit_bin: None,
        threads_bin: None,
        plugins_json: "[]",
        owner_terminal: false,
        owner_via_terminal: false,
        typed_bypass: false,
        api_helper: "",
        once_id: "x",
        developer_dir: "",
        ctmp: "",
        claude_version: Some("2.1.309"),
        guest_domains: Ok(&[]),
        windows: false,
        env: &env,
    })
    .unwrap();
    (out.cwd, out.warnings, out.add_dirs, files.files)
}

#[test]
fn a_guest_in_a_room_works_in_a_project_only_when_everyone_in_it_has_it_shared() {
    let t = Tree::new();
    let site = t.root.join("work/site").to_string_lossy().into_owned();
    let state_dir = t
        .root
        .join("kith/state/projects/site")
        .to_string_lossy()
        .into_owned();
    for shared in [None, Some(""), Some("kith")] {
        let (cwd, warnings, dirs, files) = guest_in_project(&t, "telegram:-1001", shared);
        assert_eq!(cwd, files, "{shared:?}");
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("project site isn't shared")),
            "{shared:?}"
        );
        assert!(
            !dirs.contains(&state_dir),
            "{shared:?}: the project's map stays out"
        );
    }
    let (cwd, _, dirs, _) = guest_in_project(&t, "telegram:-1001", Some("kith,site"));
    assert_eq!(cwd, site, "shared with everyone: the project's folder");
    assert!(dirs.contains(&state_dir));
    let (cwd, _, _, _) = guest_in_project(&t, "1:1:echo:sam", None);
    assert_eq!(cwd, site, "their own 1:1 is not a room");
    let (cwd, _, _, files) = guest_in_project(&t, "1:1:echo:ann", None);
    assert_eq!(cwd, files, "someone else's 1:1 is read as a room");
}

#[test]
fn guest_without_the_memory_check_does_not_run() {
    let t = Tree::new();
    let p = t.paths();
    let home = t.root.join("home");
    let src_pkg = t.root.join("kith/agents/echo/role");
    let kernel = t.root.join("kernel");
    let member = t.guest("sam", "default");
    let env = |_: &str| None;
    let e = settings::build(&Input {
        agent: "echo",
        paths: &p,
        kernel: &kernel,
        src_pkg: &src_pkg,
        pkg: &src_pkg,
        member: &member,
        claude: true,
        caller_mode: "",
        project: "",
        folder_project: Ok(""),
        project_dirs: &[],
        cwd: "/",
        user_home: &home,
        kith_bin: None,
        fence_bin: None,
        ledger_bin: None,
        cost_bin: None,
        permit_bin: None,
        threads_bin: None,
        plugins_json: "[]",
        owner_terminal: false,
        owner_via_terminal: false,
        typed_bypass: false,
        api_helper: "",
        once_id: "x",
        developer_dir: "",
        ctmp: "",
        claude_version: Some("2.1.309"),
        guest_domains: Ok(&[]),
        windows: false,
        env: &env,
    })
    .err()
    .unwrap();
    assert_eq!(e.code, 3);
}

#[test]
fn owner_is_held_to_auto_when_the_agent_reads_other_peoples_text() {
    let t = Tree::new();
    let out = t.settings(&Member::owner(), "bypassPermissions").unwrap();
    assert_eq!(out.permission_mode.as_deref(), Some("auto"));
    // an agent on the owner's own files may keep it
    t.put(
        "kith/agents/echo/role/capabilities.yaml",
        "reads_others: false\n",
    );
    let out = t.settings(&Member::owner(), "bypassPermissions").unwrap();
    assert_eq!(out.permission_mode.as_deref(), Some("bypassPermissions"));
}

#[test]
fn the_output_carries_the_reads_others_reading_the_cap_used() {
    let t = Tree::new();
    // no capabilities.yaml: a reader
    assert!(t.settings(&Member::owner(), "").unwrap().reads_others);
    t.put(
        "kith/agents/echo/role/capabilities.yaml",
        "reads_others: false\n",
    );
    assert!(!t.settings(&Member::owner(), "").unwrap().reads_others);
    t.put(
        "kith/agents/echo/role/capabilities.yaml",
        "reads_others: true  # reads other people's posts\n",
    );
    assert!(t.settings(&Member::owner(), "").unwrap().reads_others);
}

#[test]
fn the_output_carries_network_open_and_it_leaves_the_reader_cap_alone() {
    let t = Tree::new();
    // no capabilities.yaml: no word on network
    assert!(!t.settings(&Member::owner(), "").unwrap().network_open);
    t.put(
        "kith/agents/echo/role/capabilities.yaml",
        "reads_others: true\nnetwork: open  # the owner's word\n",
    );
    let out = t.settings(&Member::owner(), "bypassPermissions").unwrap();
    assert!(out.network_open && out.reads_others);
    assert_eq!(
        out.permission_mode.as_deref(),
        Some("auto"),
        "still held to auto"
    );
    for other in [
        "network: opened\n",
        "network: closed\n",
        "  network: open\n",
        "networks: open\n",
    ] {
        t.put("kith/agents/echo/role/capabilities.yaml", other);
        assert!(
            !t.settings(&Member::owner(), "").unwrap().network_open,
            "{other:?}"
        );
    }
}

#[test]
fn owner_bypass_at_the_terminal_typed_or_this_macs_wins_over_the_reader_cap_and_nothing_else_does()
{
    let t = Tree::new();
    // typed on the command line at the owner's terminal: kept, though the agent reads other people's text
    let out = t
        .settings_typed(&Member::owner(), "bypassPermissions")
        .unwrap();
    assert_eq!(out.permission_mode.as_deref(), Some("bypassPermissions"));
    assert_eq!(out.mode_arg, "bypassPermissions");
    // the same mode from an entry point (KITH_PERMISSION_MODE): held to auto
    let out = t.settings(&Member::owner(), "bypassPermissions").unwrap();
    assert_eq!(out.permission_mode.as_deref(), Some("auto"));
    // this Mac's choice for the agent: kept when the owner launched it at their terminal with nothing typed
    t.put(
        "kith/state/settings.json",
        r#"{"agents": {"echo": {"permission_mode": "bypassPermissions"}}}"#,
    );
    let out = t.settings_typed(&Member::owner(), "").unwrap();
    assert_eq!(out.permission_mode.as_deref(), Some("bypassPermissions"));
    assert_eq!(out.mode_arg, "bypassPermissions");
    // and held to auto for any other launch (an entry point, a run another run started)
    let out = t.settings(&Member::owner(), "").unwrap();
    assert_eq!(out.permission_mode.as_deref(), Some("auto"));
    // kith's global mode is not a choice for this agent: its defaultMode stays held to auto
    t.put(
        "kith/state/settings.json",
        r#"{"permission_mode": "bypassPermissions"}"#,
    );
    let s = t
        .settings_typed(&Member::owner(), "")
        .unwrap()
        .settings
        .unwrap();
    assert_eq!(s["permissions"]["defaultMode"], json!("auto"));
    // a guest's mode is the membership's, whatever was typed
    let out = t
        .settings_typed(&t.guest("sam", "default"), "bypassPermissions")
        .unwrap();
    assert_eq!(out.permission_mode.as_deref(), Some("default"));
}

#[test]
fn this_macs_global_bypass_does_not_lift_the_reader_cap_on_codex() {
    let t = Tree::new();
    t.put(
        "kith/state/settings.json",
        r#"{"permission_mode": "bypassPermissions"}"#,
    );
    // nothing typed, nothing chosen for the agent: held to auto, box and all, at the owner's terminal or not
    for terminal in [false, true] {
        let out = t.codex_mode("", terminal);
        assert_eq!(out.permission_mode.as_deref(), Some("auto"), "{terminal}");
        assert_eq!(out.mode_arg, "", "a command-line run is told no mode");
        assert!(out.codex_box.is_some(), "{terminal}");
    }
}

#[test]
fn the_reader_cap_on_codex_leaves_the_other_modes_and_the_owners_word_alone() {
    let t = Tree::new();
    let mode = |caller: &str, terminal: bool| t.codex_mode(caller, terminal).permission_mode;
    let is = |got: Option<String>, want: &str| assert_eq!(got.as_deref(), Some(want));
    // typed at the owner's terminal: kept
    is(mode("bypassPermissions", true), "bypassPermissions");
    // a global mode other than bypass passes through
    t.put("kith/state/settings.json", r#"{"permission_mode": "plan"}"#);
    is(mode("", false), "plan");
    // this Mac's choice for the agent: kept at the owner's terminal, held to auto from anywhere else
    t.put(
        "kith/state/settings.json",
        r#"{"agents": {"echo": {"permission_mode": "bypassPermissions"}}}"#,
    );
    is(mode("", true), "bypassPermissions");
    is(mode("", false), "auto");
    // an agent on the owner's own files keeps the global bypass
    t.put(
        "kith/state/settings.json",
        r#"{"permission_mode": "bypassPermissions"}"#,
    );
    t.put(
        "kith/agents/echo/role/capabilities.yaml",
        "reads_others: false\n",
    );
    is(mode("", false), "bypassPermissions");
}

#[test]
fn this_macs_mode_wins_over_the_agent_and_the_caller_wins_over_both() {
    let t = Tree::new();
    t.put(
        "kith/agents/echo/role/settings.json",
        r#"{"permissions": {"defaultMode": "plan"}}"#,
    );
    t.put(
        "kith/state/settings.json",
        r#"{"agents": {"echo": {"permission_mode": "acceptEdits"}}}"#,
    );
    let out = t.settings(&Member::owner(), "").unwrap();
    assert_eq!(out.permission_mode.as_deref(), Some("acceptEdits"));
    let out = t.settings(&Member::owner(), "default").unwrap();
    assert_eq!(out.permission_mode.as_deref(), Some("default"));
    // the agent's own suggestion applies when this Mac has said nothing; a retired one reads as its replacement
    fs::remove_file(t.root.join("kith/state/settings.json")).unwrap();
    t.put(
        "kith/agents/echo/role/settings.json",
        r#"{"permissions": {"defaultMode": "dontAsk"}}"#,
    );
    let s = t.settings(&Member::owner(), "").unwrap().settings.unwrap();
    assert_eq!(s["permissions"]["defaultMode"], json!("auto"));
}

#[test]
fn owner_keeps_the_hooks_command_lines() {
    let t = Tree::new();
    let s = t.settings(&Member::owner(), "").unwrap().settings.unwrap();
    let pre = &s["hooks"]["PreToolUse"];
    let first = pre[0]["hooks"][0]["command"].as_str().unwrap();
    assert!(first.starts_with("/usr/local/bin/kith memory hook pre --agent echo --state "));
    assert!(first.ends_with(" || true"));
    let post = s["hooks"]["PostToolUse"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    assert!(post.contains(" memory hook post --agent echo "));
    // auto mode (this Mac's default): a refused call turns into a card, and one retry goes through
    let denied = s["hooks"]["PermissionDenied"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    assert!(
        denied.starts_with("/usr/local/bin/kith kernel permit --kernel ")
            && denied.contains(" denied --dir "),
        "{denied}"
    );
    assert!(!denied.contains("kith-permit"), "{denied}");
    // no program with the cost ledger in this tree: only the registry's hook
    assert_eq!(s["hooks"]["SessionStart"].as_array().unwrap().len(), 1);
}

#[test]
fn bash_q_quotes_like_printf() {
    let t = Tree::new();
    t.put("kith/agents/echo/role/settings.json", "{}");
    let s = t.settings(&Member::owner(), "").unwrap().settings.unwrap();
    let ledger = s["hooks"]["PreToolUse"][1]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    assert!(ledger.contains("/bin/kith-room-ledger pre --agent echo --home "));
}

#[test]
fn machine_settings_ignore_a_broken_file_and_read_old_modes() {
    let t = Tree::new();
    let m = t.paths().machine;
    assert_eq!(machine::agent_permission_mode(&m, "echo"), "");
    t.put(
        "kith/state/settings.json",
        r#"{"agents": {"echo": {"permission_mode": "manual"}}}"#,
    );
    // an old file still reads back: manual as default
    assert_eq!(machine::agent_permission_mode(&m, "echo"), "default");
    t.put(
        "kith/state/settings.json",
        r#"{"agents": {"echo": {"permission_mode": "yolo"}}}"#,
    );
    assert_eq!(machine::agent_permission_mode(&m, "echo"), "");
    t.put(
        "kith/state/settings.json",
        r#"{"agents": {"echo": {"permission_mode": "plan"}}, "plugins": ["a@b"]}"#,
    );
    assert_eq!(machine::agent_permission_mode(&m, "echo"), "plan");
    assert_eq!(machine::plugins(&m), vec!["a@b".to_owned()]);
    t.put("kith/state/settings.json", r#"{"agents": []}"#);
    assert_eq!(machine::agent_permission_mode(&m, "echo"), "");
}

#[test]
fn broad_bash_rules_are_stripped_for_untrusted_guests_only() {
    let rules: Vec<Value> = [
        "Bash",
        "Bash(*)",
        "Bash(python3:*)",
        "Bash(/usr/bin/python3 -c x)",
        "Bash(uv run:*)",
        "Bash(git status:*)",
        "Read(/x)",
    ]
    .iter()
    .map(|r| json!(r))
    .collect();
    let kept = machine::strip_broad_bash(rules.clone(), false);
    assert_eq!(kept, vec![json!("Bash(git status:*)"), json!("Read(/x)")]);
    assert_eq!(machine::strip_broad_bash(rules.clone(), true), rules);
}

#[test]
fn mcp_merges_granted_with_the_agents_own_and_gives_a_guest_the_permit_server_and_their_own() {
    let t = Tree::new();
    let kernel = t.root.join("kernel");
    let pkg = t.root.join("kith/agents/echo/role");
    let granted = json!({"mcpServers": {"svc": {"command": "a"}, "both": {"command": "granted"}}});
    t.put(
        "kith/agents/echo/role/mcp.json",
        r#"{"mcpServers": {"both": {"command": "own"}, "local": {"command": "b"}}}"#,
    );
    let m = mcp::merged(
        true,
        Some("/usr/local/bin/kith"),
        &kernel,
        Some(&granted),
        &pkg,
    )
    .unwrap();
    assert_eq!(m["mcpServers"]["svc"]["command"], json!("a"));
    assert_eq!(m["mcpServers"]["both"]["command"], json!("own"));
    assert_eq!(m["mcpServers"]["local"]["command"], json!("b"));
    let g = mcp::merged(
        false,
        Some("/usr/local/bin/kith"),
        &kernel,
        Some(&granted),
        &pkg,
    )
    .unwrap();
    // the guest's own connectors (what `mcp-config` made for them) next to the permit server; never the package file
    let mut names: Vec<&str> = g["mcpServers"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["both", "kithpermit", "svc"]);
    assert_eq!(g["mcpServers"]["both"]["command"], json!("granted"));
    assert_eq!(
        g["mcpServers"]["kithpermit"],
        json!({"command": "/usr/local/bin/kith", "args": ["kernel", "permit", "--kernel", kernel.display().to_string()]})
    );
    // kith-auth failed: no shared services, the agent's own file still stands
    let none = mcp::merged(true, Some("/usr/local/bin/kith"), &kernel, None, &pkg).unwrap();
    assert_eq!(none["mcpServers"].as_object().unwrap().len(), 2);
}

/// The command of the `PreToolUse` or `PostToolUse` hook that records who was in the room.
fn ledger_hook(out: &settings::Output, event: &str) -> String {
    let s = out.settings.as_ref().unwrap();
    s["hooks"][event]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["hooks"][0]["command"].as_str().unwrap().to_owned())
        .find(|c| c.contains("room-ledger"))
        .unwrap()
}

#[test]
fn room_ledger_hook_names_the_stub_until_the_program_has_the_module() {
    let t = Tree::new();
    let out = t.settings(&Member::owner(), "").unwrap();
    let root = t.root.to_string_lossy().into_owned();
    let pre = ledger_hook(&out, "PreToolUse");
    assert!(
        pre.starts_with(&format!(
            "{root}/kernel/bin/kith-room-ledger pre --agent echo --home "
        )),
        "{pre}"
    );
    assert!(pre.ends_with(" || true"));
    assert!(ledger_hook(&out, "PostToolUse").contains("kith-room-ledger post --agent echo "));
}

#[test]
fn room_ledger_hook_calls_the_rust_verb_when_the_program_has_it() {
    let mut t = Tree::new();
    // a space in the path: the hook is a shell line, so the program is quoted the way bash's %q does
    t.ledger_bin = Some("/opt/my kith/kith");
    let out = t.settings(&Member::owner(), "").unwrap();
    let root = t.root.to_string_lossy().into_owned();
    let want = "/opt/my\\ kith/kith kernel room-ledger --kernel";
    let pre = ledger_hook(&out, "PreToolUse");
    assert!(
        pre.starts_with(&format!("{want} {root}/kernel pre --agent echo --home ")),
        "{pre}"
    );
    assert!(pre.ends_with(" || true"));
    let post = ledger_hook(&out, "PostToolUse");
    assert!(
        post.starts_with(&format!("{want} {root}/kernel post --agent echo --home ")),
        "{post}"
    );
}

/// The command of the `SessionStart` hook that tags the session in the cost ledger (the first hook, when there is one).
fn cost_hook(out: &settings::Output) -> String {
    let s = out.settings.as_ref().unwrap();
    s["hooks"]["SessionStart"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn session_start_has_no_cost_hook_until_a_program_has_the_ledger() {
    let t = Tree::new();
    let out = t.settings(&t.guest("sam", "acceptEdits"), "plan").unwrap();
    let hooks = out.settings.as_ref().unwrap()["hooks"]["SessionStart"]
        .as_array()
        .unwrap()
        .clone();
    // exactly the registry's hook, and nothing that tags or records cost (a temp path may contain "cost", so match the verb)
    assert_eq!(hooks.len(), 1, "{hooks:?}");
    let cmd = hooks[0]["hooks"][0]["command"].as_str().unwrap();
    assert!(
        !cmd.contains("kernel cost") && !cmd.contains("kith-cost"),
        "{cmd}"
    );
}

#[test]
fn session_start_tags_with_the_rust_cost_verb_when_the_program_has_it() {
    let mut t = Tree::new();
    // a space in the path: the hook is a shell line, so the program is quoted the way bash's %q does
    t.cost_bin = Some("/opt/my kith/kith");
    let out = t.settings(&t.guest("sam", "acceptEdits"), "plan").unwrap();
    let root = t.root.to_string_lossy().into_owned();
    assert_eq!(
        cost_hook(&out),
        format!("/opt/my\\ kith/kith kernel cost --kernel {root}/kernel tag")
    );
}

fn sessions_hook(out: &settings::Output) -> String {
    let s = out.settings.as_ref().unwrap();
    // the last SessionStart hook: after the cost hook when there is one
    s["hooks"]["SessionStart"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()["hooks"][0]["command"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn session_start_lists_with_the_python_until_the_program_has_the_writer() {
    let t = Tree::new();
    let out = t.settings(&t.guest("sam", "acceptEdits"), "plan").unwrap();
    let root = t.root.to_string_lossy().into_owned();
    assert_eq!(
        sessions_hook(&out),
        format!("\"{root}/kernel/bin/kith-sessions\" record")
    );
}

#[test]
fn session_start_lists_with_the_rust_threads_verb_when_the_program_has_it() {
    let mut t = Tree::new();
    // a space in the path: the hook is a shell line, so the program is quoted the way bash's %q does
    t.threads_bin = Some("/opt/my kith/kith");
    let out = t.settings(&t.guest("sam", "acceptEdits"), "plan").unwrap();
    let root = t.root.to_string_lossy().into_owned();
    assert_eq!(
        sessions_hook(&out),
        format!("/opt/my\\ kith/kith kernel threads --kernel {root}/kernel record")
    );
}

#[test]
fn owner_hooks_and_guest_mcp_name_the_permit_verbs_and_never_the_script() {
    let t = Tree::new();
    let root = t.root.to_string_lossy().into_owned();
    let out = t.settings(&Member::owner(), "").unwrap();
    let s = out.settings.as_ref().unwrap();
    let once = s["hooks"]["PreToolUse"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["hooks"][0]["command"].as_str().unwrap())
        .find(|c| c.contains(" once --dir "))
        .unwrap();
    assert!(
        once.contains(&format!(
            "exec /usr/local/bin/kith kernel permit --kernel {root}/kernel once --dir "
        )),
        "{once}"
    );
    assert!(!once.contains("kith-permit"));
    // a guest's one MCP server: the program, the verbless `kernel permit`
    let g = mcp::permit(Some("/opt/my kith/kith"), &t.root.join("kernel"));
    assert_eq!(
        g["mcpServers"]["kithpermit"]["command"],
        json!("/opt/my kith/kith")
    );
    assert_eq!(g["mcpServers"]["kithpermit"]["args"][0], json!("kernel"));
    assert!(!g.to_string().contains("kith-permit"));
}

#[test]
fn without_a_program_the_hooks_keep_the_forwarding_script() {
    let mut t = Tree::new();
    t.permit_bin = None;
    let out = t.settings(&Member::owner(), "").unwrap();
    let denied =
        out.settings.as_ref().unwrap()["hooks"]["PermissionDenied"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap();
    assert!(
        denied.contains("/kernel/bin/kith-permit denied --dir "),
        "{denied}"
    );
}

#[test]
fn owner_asks_before_editing_another_agents_package_and_not_its_own_learned_skills() {
    let t = Tree::new();
    let s = t.settings(&Member::owner(), "").unwrap().settings.unwrap();
    let ask = strs(&s["permissions"]["ask"]);
    let allow = strs(&s["permissions"]["allow"]);
    let root = t.root.to_string_lossy().into_owned();
    let other = format!("Edit(/{root}/kith/agents/other/role/**)");
    assert!(ask.contains(&other), "missing {other}");
    // the run's own package keeps its per-folder rules, which leave skills/learned out, and its allow
    let own = format!("{root}/kith/agents/echo/role");
    assert!(!ask.contains(&format!("Edit(/{own}/**)")));
    assert!(
        !ask.iter()
            .any(|r| r.contains(&format!("{own}/skills/learned"))),
        "own learned asked"
    );
    assert!(
        allow
            .iter()
            .any(|r| r.contains(&format!("{own}/skills/learned"))),
        "own learned not allowed"
    );
    let soft = strs(&s["autoMode"]["soft_deny"]);
    assert!(soft.iter().any(|x| x.contains("any agent's package")
        && x.contains("Never set a KITH_* variable")));
}

// ---- the box of an owner's codex run (design 2026-12-07-sandboxed-service-steps, package A)

fn real(t: &Tree, rel: &str) -> String {
    fs::canonicalize(t.root.join(rel))
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

#[test]
fn a_reader_on_codex_writes_only_its_own_folder_learned_and_its_projects() {
    let t = Tree::new();
    t.put("kith/agents/echo/role/skills/learned/x.md", "x\n");
    fs::create_dir_all(t.root.join("proj")).unwrap();
    let proj = real(&t, "proj");
    let out = t
        .codex("kith/agents/echo", std::slice::from_ref(&proj))
        .unwrap();
    let home = real(&t, "kith/agents/echo");
    // The write set: the agent's folder, its learned skills, the project: not the kernel, `~/.kith`, the store or the agents.
    assert_eq!(
        out.add_dirs,
        [home.clone(), format!("{home}/role/skills/learned"), proj]
    );
    let b = out.codex_box.unwrap();
    // What is read-only under those: the role (its .git too), the kernel, the state, the other agents, the store.
    for d in [
        format!("{home}/role"),
        real(&t, "kernel"),
        real(&t, "kith/state"),
        real(&t, "kith/agents"),
    ] {
        assert!(b.read.contains(&d), "{d} in {:?}", b.read);
    }
    // The files that hold secrets are unreadable.
    let uh = real(&t, "home");
    for d in [
        ".hermes",
        ".ssh",
        ".codex/auth.json",
        ".config/gh",
        ".aws",
        ".netrc",
    ] {
        assert!(b.deny.contains(&format!("{uh}/{d}")), "{d} in {:?}", b.deny);
    }
    assert!(b.deny.iter().any(|d| d.ends_with("/core")));
    // None of what is writable is also read-only (the profile would take the stricter and the run its learned skills away).
    assert!(b.read.iter().all(|r| !out.add_dirs.contains(r)));
}

/// The box refuses the host folders the launch's environment names, not only the default ones.
#[test]
fn a_boxed_run_refuses_the_serve_folders_and_database_the_environment_names() {
    let mut t = Tree::new();
    fs::create_dir_all(t.root.join("sandbox")).unwrap();
    fs::create_dir_all(t.root.join("data")).unwrap();
    let (sandbox, data) = (real(&t, "sandbox"), real(&t, "data"));
    t.env = vec![
        ("KITH_SERVE_HOME", sandbox.clone()),
        ("KITH_SERVE_DIR", data.clone()),
        ("KITH_SERVE_DB", format!("{data}/elsewhere.db")),
    ];
    let b = t.codex("kith/agents/echo", &[]).unwrap().codex_box.unwrap();
    for p in [&sandbox, &data, &format!("{data}/elsewhere.db")] {
        assert!(b.deny.contains(p), "{p} in {:?}", b.deny);
    }
    for p in [&sandbox, &data] {
        let bots = format!("{p}/bots");
        assert!(b.read.contains(&bots), "{bots} in {:?}", b.read);
    }
}

#[test]
fn a_codex_run_started_outside_its_own_folders_starts_in_its_home_never_a_writable_home() {
    let t = Tree::new();
    let home = real(&t, "kith/agents/echo");
    // A scheduled run starts in `~`.
    let out = t.codex("home", &[]).unwrap();
    assert_eq!(out.cwd, home);
    assert!(out.warnings.iter().any(|w| w.contains("working in")));
    // So does one in another agent's folder, in the role, or in the kernel.
    for cwd in ["kith/agents/other", "kith/agents/echo/role", "kernel"] {
        assert_eq!(t.codex(cwd, &[]).unwrap().cwd, home, "{cwd}");
    }
    // Its own data, its learned skills and a project folder stay where they are.
    for cwd in [
        "kith/agents/echo/data",
        "kith/agents/echo/role/skills/learned",
    ] {
        fs::create_dir_all(t.root.join(cwd)).unwrap();
        let out = t.codex(cwd, &[]).unwrap();
        assert!(out.cwd.ends_with(cwd), "{cwd}: {}", out.cwd);
    }
    fs::create_dir_all(t.root.join("proj/sub")).unwrap();
    let out = t.codex("proj/sub", &[real(&t, "proj")]).unwrap();
    assert!(out.cwd.ends_with("proj/sub"));
}

#[test]
fn only_a_reader_or_an_agent_with_steps_or_calls_gets_the_box() {
    let t = Tree::new();
    // No capabilities.yaml: a reader.
    assert!(
        t.codex("kith/agents/echo", &[])
            .unwrap()
            .codex_box
            .is_some()
    );
    // An agent that reads no one else's text is as it was: the kernel, `~/.kith`, the agents and the store are written.
    t.put(
        "kith/agents/echo/role/capabilities.yaml",
        "reads_others: false\n",
    );
    let out = t.codex("kith/agents/echo", &[]).unwrap();
    assert!(out.codex_box.is_none());
    assert!(
        out.add_dirs.contains(&real(&t, "kernel")),
        "{:?}",
        out.add_dirs
    );
    // ... unless it declares steps or calls, which a run must not be able to rewrite.
    for caps in [
        "reads_others: false\nsteps: {notion: tools/links.py sync}\n",
        "reads_others: false\ncalls: {treg: tools/treg-call}\n",
    ] {
        t.put("kith/agents/echo/role/capabilities.yaml", caps);
        let out = t.codex("kith/agents/echo", &[]).unwrap();
        assert!(out.codex_box.is_some(), "{caps}");
        assert!(!out.add_dirs.contains(&real(&t, "kernel")));
    }
    // A key that only starts like one, or an indented one, is not a declaration.
    t.put(
        "kith/agents/echo/role/capabilities.yaml",
        "reads_others: false\nstepsy: 1\n  steps: {x: y}\n",
    );
    assert!(
        t.codex("kith/agents/echo", &[])
            .unwrap()
            .codex_box
            .is_none()
    );
}

#[test]
fn a_claude_run_keeps_its_folders_and_has_no_box() {
    let t = Tree::new();
    let out = t.settings(&Member::owner(), "").unwrap();
    assert!(out.codex_box.is_none());
    assert!(
        out.add_dirs.contains(&real(&t, "kernel")),
        "{:?}",
        out.add_dirs
    );
}

/// This Mac's folder (`<machine>`) relative to the tree's root.
fn machine_rel(t: &Tree) -> String {
    t.paths()
        .machine
        .strip_prefix(&t.root)
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

#[test]
fn a_boxed_owner_run_writes_its_own_run_outbox_and_nothing_else_of_the_machine() {
    let mut t = Tree::new();
    let m = machine_rel(&t);
    let run = format!("{m}/outbox/run-1");
    fs::create_dir_all(t.root.join(&run)).unwrap();
    t.run_outbox = Some(t.root.join(&run).to_string_lossy().into_owned());
    let out = t.codex("kith/agents/echo", &[]).unwrap();
    let ob = real(&t, &run);
    assert!(out.add_dirs.contains(&ob), "{ob} in {:?}", out.add_dirs);
    // `~/.kith` as a whole stays read-only and the outbox folder's parent is not writable.
    let b = out.codex_box.unwrap();
    assert!(b.read.contains(&real(&t, &m)));
    assert!(!out.add_dirs.contains(&real(&t, &m)));
    assert!(!out.add_dirs.contains(&real(&t, &format!("{m}/outbox"))));
}

#[test]
fn a_boxed_owner_run_never_gets_an_outbox_that_is_not_a_run_folder_of_the_machine() {
    for given in [
        "M/outbox/.taken",
        "M/outbox",
        "M/outbox/a/b",
        "elsewhere/run-1",
        "M/outbox/missing",
    ] {
        let mut t = Tree::new();
        let given = given.replace('M', &machine_rel(&t));
        fs::create_dir_all(t.root.join(&given)).unwrap();
        if given.ends_with("missing") {
            fs::remove_dir(t.root.join(&given)).unwrap();
        }
        t.run_outbox = Some(t.root.join(&given).to_string_lossy().into_owned());
        let out = t.codex("kith/agents/echo", &[]).unwrap();
        assert_eq!(out.add_dirs, [real(&t, "kith/agents/echo")], "{given}");
    }
}

#[test]
fn a_run_outbox_that_is_a_symlink_out_of_the_outbox_is_not_added() {
    let mut t = Tree::new();
    let m = machine_rel(&t);
    fs::create_dir_all(t.root.join(&m).join("outbox")).unwrap();
    fs::create_dir_all(t.root.join("elsewhere/run-1")).unwrap();
    let link = t.root.join(&m).join("outbox/run-2");
    std::os::unix::fs::symlink(t.root.join("elsewhere/run-1"), &link).unwrap();
    t.run_outbox = Some(link.to_string_lossy().into_owned());
    let out = t.codex("kith/agents/echo", &[]).unwrap();
    assert_eq!(out.add_dirs, [real(&t, "kith/agents/echo")]);
}

/// The run-network rule a one-shot (`KITH_RUN_NETWORK`) and a chat lane (the launch json's `run_network`) share: the owner's,
/// unless a reader's role did not say `network: open`. A guest never has it.
#[test]
fn the_run_network_rule_is_the_owners_unless_a_reader_is_not_open() {
    assert!(
        settings::run_network(true, false, false),
        "an owner who reads no one else's text"
    );
    assert!(
        !settings::run_network(true, true, false),
        "a reader without network: open"
    );
    assert!(
        settings::run_network(true, true, true),
        "a reader with network: open"
    );
    for (reads, open) in [(false, false), (true, false), (true, true), (false, true)] {
        assert!(!settings::run_network(false, reads, open), "a guest never");
    }
}

/// The folder of the role's `inbox:` file is the owner's to write (so a run clears the inbox it read), on Claude and in a
/// codex box alike; a guest's run never gets it, nor a folder that would open the home folder or kith's own.
#[test]
fn the_owner_writes_the_folder_of_its_inbox_and_a_guest_never_does() {
    let t = Tree::new();
    t.put("home/Library/Mobile Documents/icloud/hq/inbox.txt", "x\n");
    t.put(
        "kith/agents/echo/role/capabilities.yaml",
        "reads_others: true\ninbox: ~/Library/Mobile Documents/icloud/hq/inbox.txt   # links to file\n",
    );
    let inbox = real(&t, "home/Library/Mobile Documents/icloud/hq");
    // The boxed codex run (a reader) and the owner's Claude run, which also gets the Edit rule.
    let boxed = t.codex("kith/agents/echo", &[]).unwrap();
    assert!(boxed.codex_box.is_some());
    assert!(boxed.add_dirs.contains(&inbox), "{:?}", boxed.add_dirs);
    let out = t.settings(&Member::owner(), "").unwrap();
    assert!(out.add_dirs.contains(&inbox), "{:?}", out.add_dirs);
    let allow = strs(&out.settings.unwrap()["permissions"]["allow"]);
    assert!(allow.contains(&format!("Edit(/{inbox}/**)")), "{allow:?}");
    // An unboxed codex run of the owner too.
    t.put(
        "kith/agents/echo/role/capabilities.yaml",
        "reads_others: false\ninbox: ~/Library/Mobile Documents/icloud/hq/inbox.txt\n",
    );
    let open = t.codex("kith/agents/echo", &[]).unwrap();
    assert!(open.codex_box.is_none());
    assert!(open.add_dirs.contains(&inbox), "{:?}", open.add_dirs);
    // A guest: not in its folders, rules or sandbox.
    let g = t.settings(&t.guest("sam", "default"), "").unwrap();
    // No box, so none of the box's settings either (its uv folders): a guest keeps `kernel/lib/guest-env.sh`.
    assert!(g.codex_box.is_none());
    assert!(!g.add_dirs.contains(&inbox), "{:?}", g.add_dirs);
    assert!(!g.settings.unwrap().to_string().contains("icloud"));
    // The home folder itself, a folder that holds it, a folder of kith's, and one that does not exist add nothing.
    let runs = |caps: &str| {
        t.put("kith/agents/echo/role/capabilities.yaml", caps);
        [
            t.codex("kith/agents/echo", &[]).unwrap().add_dirs,
            t.settings(&Member::owner(), "").unwrap().add_dirs,
        ]
    };
    let none = runs("reads_others: true\n");
    let root = t.root.to_string_lossy().into_owned();
    for file in [
        "~/inbox.txt".to_owned(),
        format!("{root}/inbox.txt"),
        format!("{root}/kith/state/inbox.txt"),
        "~/nowhere/inbox.txt".to_owned(),
        "Library/inbox.txt".to_owned(),
    ] {
        assert_eq!(
            runs(&format!("reads_others: true\ninbox: {file}\n")),
            none,
            "{file}"
        );
    }
}

const UPLOAD: &str = "0f8e6a1c-2b3d-4c5e-8f90-a1b2c3d4e5f6";
const UPLOAD_2: &str = "1a2b3c4d-0000-4000-8000-000000000002";

/// An upload folder as the host keeps it (`data/bots/<folder_of>/uploads/<id>`), with a file in it.
fn upload(t: &Tree, folder_of: &str, id: &str) -> String {
    let rel = format!("data/bots/{folder_of}/uploads/{id}");
    t.put(&format!("{rel}/plan.txt"), "plan");
    real(t, &rel)
}

/// A file's folder under `data/bots/<folder_of>/<kind>`, with a file in it.
fn upload_in(t: &Tree, folder_of: &str, kind: &str, id: &str) -> String {
    let rel = format!("data/bots/{folder_of}/{kind}/{id}");
    t.put(&format!("{rel}/art.png"), "art");
    real(t, &rel)
}

/// The launch is in `room` and the host names `folders` for it.
fn name_files(t: &mut Tree, room: &str, folders: &[String]) {
    t.env = vec![
        ("KITH_ROOM", room.to_owned()),
        ("KITH_ROOM_FILES", folders.join("\n")),
    ];
}

fn sandbox(t: &Tree, mode: &str) -> Value {
    t.settings(&t.guest("sam", mode), "")
        .unwrap()
        .settings
        .unwrap()
}

/// Whether a run with these settings may read `dir` or write it (by the sandbox or an Edit allow rule).
fn read_write(s: &Value, dir: &str) -> (bool, bool) {
    let f = &s["sandbox"]["filesystem"];
    let within = |p: &String| dir == p || dir.starts_with(&format!("{p}/"));
    let allowed_edit = strs(&s["permissions"]["allow"]).iter().any(|r| {
        r.strip_prefix("Edit(/")
            .and_then(|r| r.strip_suffix("/**)"))
            .is_some_and(|p| within(&p.to_owned()))
    });
    (
        strs(&f["allowRead"]).iter().any(|p| p == dir),
        strs(&f["allowWrite"]).iter().any(within) || allowed_edit,
    )
}

/// The launch is in the 1:1 chat `room` and the host names `folders` as that chat's attached files.
fn name_chat_files(t: &mut Tree, room: &str, folders: &[String]) {
    t.env = vec![
        ("KITH_ROOM", room.to_owned()),
        ("KITH_CHAT_FILES", folders.join("\n")),
    ];
}

#[test]
fn a_boxed_run_in_its_own_chat_reads_the_named_files_and_no_mode_writes_them() {
    let mut t = Tree::new();
    let dirs = [upload(&t, "c1", UPLOAD), upload(&t, "c1", UPLOAD_2)];
    let other = upload(&t, "c1", "2a2b3c4d-0000-4000-8000-000000000003");
    name_chat_files(&mut t, "1:1:echo:sam", &dirs);
    let uploads = real(&t, "data/bots/c1/uploads");
    for mode in ["default", "acceptEdits"] {
        let s = sandbox(&t, mode);
        let deny = strs(&s["permissions"]["deny"]);
        for dir in &dirs {
            assert_eq!(read_write(&s, dir), (true, false), "{mode} {dir}");
            assert!(deny.contains(&format!("Edit(/{dir}/**)")), "{mode} {dir}");
        }
        assert_eq!(read_write(&s, &uploads), (false, false), "{mode}");
        assert_eq!(read_write(&s, &other), (false, false), "{mode}");
        let deny_write = strs(&s["sandbox"]["filesystem"]["denyWrite"]);
        assert!(deny_write.contains(&uploads), "{mode} {deny_write:?}");
        assert!(deny.contains(&format!("Edit(/{uploads}/**)")), "{mode}");
    }
}

#[test]
fn a_boxed_run_opens_no_chat_file_outside_its_own_chat() {
    let mut t = Tree::new();
    let good = upload(&t, "c1", UPLOAD);
    let uploads = real(&t, "data/bots/c1/uploads");
    for room in [
        "1:1:echo:ann",
        "1:1:echo:owner",
        "1:1:other:sam",
        "1:1:echo:sam:x",
        "g1",
        "c1",
        "",
    ] {
        name_chat_files(&mut t, room, std::slice::from_ref(&good));
        assert_eq!(
            read_write(&sandbox(&t, "acceptEdits"), &good),
            (false, false),
            "{room}"
        );
    }
    t.env = vec![("KITH_CHAT_FILES", good.clone())];
    assert_eq!(
        read_write(&sandbox(&t, "acceptEdits"), &good),
        (false, false),
        "no room"
    );
    // Not an upload folder of a chat: the upload folder itself, a link, a wrong shape.
    let linked = format!("{uploads}/3a2b3c4d-0000-4000-8000-000000000004");
    std::os::unix::fs::symlink(&good, &linked).unwrap();
    t.put("data/bots/c1/uploads/not-an-id/a.txt", "a");
    t.put(&format!("data/rooms/c1/uploads/{UPLOAD}/a.txt"), "a");
    t.put(&format!("data/bots/c1/files/{UPLOAD}/a.txt"), "a");
    for item in [
        uploads.clone(),
        linked.clone(),
        format!("{linked}/"),
        real(&t, "data/bots/c1/uploads/not-an-id"),
        real(&t, &format!("data/rooms/c1/uploads/{UPLOAD}")),
        real(&t, &format!("data/bots/c1/files/{UPLOAD}")),
    ] {
        name_chat_files(&mut t, "1:1:echo:sam", std::slice::from_ref(&item));
        let s = sandbox(&t, "acceptEdits");
        for dir in [&item, &uploads, &good] {
            assert_eq!(read_write(&s, dir), (false, false), "{item}: {dir}");
        }
    }
}

#[test]
fn the_owners_run_takes_no_chat_folder_from_the_environment() {
    let mut t = Tree::new();
    let dir = upload(&t, "c1", UPLOAD);
    for room in ["1:1:echo:owner", "1:1:echo:"] {
        name_chat_files(&mut t, room, std::slice::from_ref(&dir));
        let out = t.settings(&Member::owner(), "").unwrap();
        assert!(!out.add_dirs.contains(&dir), "{:?}", out.add_dirs);
    }
}

#[test]
fn a_boxed_run_in_a_room_reads_the_named_files_and_no_mode_writes_them() {
    let mut t = Tree::new();
    let dirs = [upload(&t, "r1", UPLOAD), upload(&t, "r1", UPLOAD_2)];
    let other = upload(&t, "r1", "2a2b3c4d-0000-4000-8000-000000000003");
    name_files(&mut t, "r1", &dirs);
    let uploads = real(&t, "data/bots/r1/uploads");
    for mode in ["default", "acceptEdits"] {
        let s = sandbox(&t, mode);
        let deny = strs(&s["permissions"]["deny"]);
        for dir in &dirs {
            assert_eq!(read_write(&s, dir), (true, false), "{mode} {dir}");
            assert!(deny.contains(&format!("Edit(/{dir}/**)")), "{mode} {dir}");
        }
        // Only what was named: not the upload folder, not a folder beside them.
        assert_eq!(read_write(&s, &uploads), (false, false), "{mode}");
        assert_eq!(read_write(&s, &other), (false, false), "{mode}");
        let deny_write = strs(&s["sandbox"]["filesystem"]["denyWrite"]);
        assert!(deny_write.contains(&uploads), "{mode} {deny_write:?}");
        assert!(deny.contains(&format!("Edit(/{uploads}/**)")), "{mode}");
    }
}

#[test]
fn a_boxed_run_in_a_room_reads_the_named_agent_files_and_no_mode_writes_them() {
    let mut t = Tree::new();
    let dirs = [
        upload_in(&t, "r1", "files", UPLOAD),
        upload_in(&t, "r1", "uploads", UPLOAD_2),
    ];
    let other = upload_in(&t, "r1", "files", "2a2b3c4d-0000-4000-8000-000000000003");
    name_files(&mut t, "r1", &dirs);
    let parents = [
        real(&t, "data/bots/r1/files"),
        real(&t, "data/bots/r1/uploads"),
    ];
    for mode in ["default", "acceptEdits"] {
        let s = sandbox(&t, mode);
        let deny = strs(&s["permissions"]["deny"]);
        let deny_write = strs(&s["sandbox"]["filesystem"]["denyWrite"]);
        for dir in &dirs {
            assert_eq!(read_write(&s, dir), (true, false), "{mode} {dir}");
            assert!(deny.contains(&format!("Edit(/{dir}/**)")), "{mode} {dir}");
        }
        for parent in &parents {
            assert_eq!(read_write(&s, parent), (false, false), "{mode} {parent}");
            assert!(deny_write.contains(parent), "{mode} {deny_write:?}");
            assert!(deny.contains(&format!("Edit(/{parent}/**)")), "{mode}");
        }
        assert_eq!(read_write(&s, &other), (false, false), "{mode}");
    }
}

#[test]
fn a_boxed_run_opens_nothing_that_is_not_an_upload_folder_of_its_own_room() {
    let mut t = Tree::new();
    let good = upload(&t, "r1", UPLOAD);
    let elsewhere = upload(&t, "r2", UPLOAD);
    let uploads = real(&t, "data/bots/r1/uploads");
    // A link in the room's own upload folder to another room's folder, and to one beside it.
    let linked = format!("{uploads}/3a2b3c4d-0000-4000-8000-000000000004");
    std::os::unix::fs::symlink(&elsewhere, &linked).unwrap();
    let linked_near = format!("{uploads}/4a2b3c4d-0000-4000-8000-000000000005");
    std::os::unix::fs::symlink(&good, &linked_near).unwrap();
    t.put("data/bots/r1/uploads/not-an-id/a.txt", "a");
    t.put(&format!("data/rooms/r1/uploads/{UPLOAD}/a.txt"), "a");
    let sent = upload_in(&t, "r1", "files", UPLOAD);
    let sent_elsewhere = upload_in(&t, "r2", "files", UPLOAD);
    let files = real(&t, "data/bots/r1/files");
    // A file kept flat (an own chat's, a page, one sent before files had folders), and a link to another room's folder.
    let flat = format!("{files}/6a2b3c4d-0000-4000-8000-000000000007");
    fs::write(&flat, "page").unwrap();
    let linked_sent = format!("{files}/7a2b3c4d-0000-4000-8000-000000000008");
    std::os::unix::fs::symlink(&sent_elsewhere, &linked_sent).unwrap();
    t.put("data/bots/r1/files/not-an-id/a.txt", "a");
    t.put(&format!("data/bots/r1/shots/{UPLOAD}/a.txt"), "a");
    let bad = [
        // What an older host sends.
        uploads.clone(),
        elsewhere.clone(),
        linked.clone(),
        format!("{linked}/"),
        linked_near.clone(),
        format!("{linked_near}/."),
        real(&t, "data/bots/r1/uploads/not-an-id"),
        real(&t, &format!("data/rooms/r1/uploads/{UPLOAD}")),
        files.clone(),
        flat.clone(),
        sent_elsewhere.clone(),
        linked_sent.clone(),
        format!("{linked_sent}/"),
        real(&t, "data/bots/r1/files/not-an-id"),
        real(&t, &format!("data/bots/r1/shots/{UPLOAD}")),
        format!("{uploads}/5a2b3c4d-0000-4000-8000-000000000006"),
    ];
    for item in &bad {
        name_files(&mut t, "r1", std::slice::from_ref(item));
        let s = sandbox(&t, "acceptEdits");
        for dir in [item, &uploads, &elsewhere, &good, &files, &sent] {
            assert_eq!(read_write(&s, dir), (false, false), "{item}: {dir}");
        }
    }
    // A bad line drops by itself.
    let mut listed = bad.to_vec();
    listed.push(good.clone());
    name_files(&mut t, "r1", &listed);
    let s = sandbox(&t, "acceptEdits");
    assert_eq!(read_write(&s, &good), (true, false));
    assert_eq!(read_write(&s, &elsewhere), (false, false));
    // A room id that is a path or a dot name.
    for room in ["../x", ".r"] {
        let folder = room.trim_start_matches("../");
        let dir = upload(&t, folder, UPLOAD);
        name_files(&mut t, room, std::slice::from_ref(&dir));
        assert_eq!(
            read_write(&sandbox(&t, "acceptEdits"), &dir),
            (false, false),
            "{room}"
        );
    }
}

#[test]
fn the_most_folders_a_launch_names_fit_a_command_line() {
    let mut t = Tree::new();
    // The host's `ROOM_FILES_MAX`, which its comment gives the reason for.
    let dirs: Vec<String> = (0..500)
        .map(|n| {
            let kind = if n % 2 == 0 { "uploads" } else { "files" };
            upload_in(&t, "r1", kind, &format!("00000000-0000-4000-8000-{n:012}"))
        })
        .collect();
    name_files(&mut t, "r1", &dirs);
    let out = t.settings(&t.guest("sam", "acceptEdits"), "").unwrap();
    let size = out.settings.unwrap().to_string().len();
    // macOS takes 1 MiB of arguments and environment for a process.
    assert!(size < 512 * 1024, "{size} bytes of settings");
}

#[test]
fn the_owners_run_takes_no_room_folder_from_the_environment() {
    let mut t = Tree::new();
    let dir = upload(&t, "r1", UPLOAD);
    name_files(&mut t, "r1", std::slice::from_ref(&dir));
    let out = t.settings(&Member::owner(), "").unwrap();
    assert!(!out.add_dirs.contains(&dir), "{:?}", out.add_dirs);
}

#[test]
fn only_the_owners_own_run_keeps_claude_codes_git_block() {
    let mut t = Tree::new();
    t.put(
        "kith/agents/echo/role/settings.json",
        r#"{"includeGitInstructions": true, "env": {"A": "1", "CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS": "0"}}"#,
    );
    let owner = t.settings(&Member::owner(), "").unwrap();
    let s = owner.settings.unwrap();
    assert!(!owner.isolated);
    assert_eq!(s["includeGitInstructions"], json!(true));
    assert_eq!(s["env"]["CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS"], json!("0"));

    let guest = t.settings(&t.guest("sam", "default"), "").unwrap();
    let s = guest.settings.unwrap();
    assert!(guest.isolated);
    assert_eq!(s["includeGitInstructions"], json!(false));
    assert_eq!(s["env"]["A"], json!("1"));
    assert!(
        s["env"]
            .get("CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS")
            .is_none()
    );

    // With other people in the room the owner's run answers them.
    t.env.push(("KITH_ROOM_MEMBERS", "sam".to_owned()));
    let room = t.settings(&Member::owner(), "").unwrap();
    assert!(room.isolated);
    assert_eq!(
        room.settings.unwrap()["includeGitInstructions"],
        json!(false)
    );
}
