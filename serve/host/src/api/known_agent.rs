//! Whether this host has the agent a run asks an ask token for. An owner token opens permission cards, Feed posts,
//! routines, follow-ups and `ask_agent`, so it is given only for an agent in this host's own agents folder or a built-in
//! of its kernel: a run of an agent made in another Kith home that reaches this host gets none. A scratch agent that
//! shares a real agent's name still passes.

use anyhow::{Result, anyhow, bail};
use std::io::ErrorKind;
use std::path::Path;

/// Refuses `agent` when this host has no such agent, or cannot tell. Read from the disk on every call, so an agent made
/// a moment ago is known.
pub(super) async fn require(agent: &str) -> Result<()> {
    let agent = agent.to_owned();
    tokio::task::spawn_blocking(move || {
        let folders = crate::core_front::process_folders();
        let kernel = crate::kernel::current_kernel().unwrap_or_else(|| folders.home.join("kernel"));
        check(&folders.agents, &kernel, &agent)
    })
    .await?
}

/// The lookup of `kith_kernel::access::AgentFacts`, read here because it takes every IO error for "no such agent", which
/// is a false thing to say of a folder on a volume that is not mounted.
fn check(agents: &Path, kernel: &Path, agent: &str) -> Result<()> {
    // Before any path is built from it.
    if !crate::limits::valid_agent(agent) {
        bail!("`agent` is not an agent name, so this host gives no ask token");
    }
    // The kernel's own first: a built-in needs nothing from the agents folder.
    let builtin = has(&kernel.join("agents"), agent);
    if matches!(builtin, Ok(true)) {
        return Ok(());
    }
    let unknown = |path: &Path, why: std::io::Error| {
        anyhow!(
            "couldn't check whether this host has an agent named `{agent}` ({}: {why}), so it gives no ask token",
            path.display()
        )
    };
    // A missing root says nothing about one agent: ~/kith may be a link to a volume that is not mounted.
    std::fs::metadata(agents).map_err(|e| unknown(agents, e))?;
    if has(agents, agent).map_err(|(path, e)| unknown(&path, e))? {
        return Ok(());
    }
    builtin.map_err(|(path, e)| unknown(&path, e))?;
    bail!("this host has no agent named `{agent}`, so it gives no ask token")
}

/// Whether `root` holds `agent`'s package (`role/agent.md` or `agent.md`). Only "not there" is a no.
fn has(root: &Path, agent: &str) -> Result<bool, (std::path::PathBuf, std::io::Error)> {
    let dir = root.join(agent);
    // An agent folder that is a link to nowhere is one that cannot be read, not an agent that does not exist.
    if std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_symlink()) {
        std::fs::metadata(&dir).map_err(|e| (dir.clone(), e))?;
    }
    for file in [dir.join("role/agent.md"), dir.join("agent.md")] {
        match std::fs::metadata(&file) {
            Ok(m) if m.is_file() => return Ok(true),
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err((file, e)),
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A temp agents folder with `house`, beside this repo's own kernel (which ships `scratch`).
    fn folders() -> (PathBuf, PathBuf) {
        let agents = std::env::temp_dir().join(format!("kith-known-{}", uuid::Uuid::new_v4())).join("agents");
        std::fs::create_dir_all(agents.join("house")).unwrap();
        std::fs::write(agents.join("house/agent.md"), "# house\n").unwrap();
        (agents, PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../kernel"))
    }

    fn said(agents: &Path, kernel: &Path, agent: &str) -> String {
        check(agents, kernel, agent).unwrap_err().to_string()
    }

    #[test]
    fn only_an_agent_of_this_host_or_a_built_in_passes() {
        let (agents, kernel) = folders();
        check(&agents, &kernel, "house").unwrap();
        check(&agents, &kernel, "scratch").unwrap();
        std::fs::create_dir_all(agents.join("coder/role")).unwrap();
        std::fs::write(agents.join("coder/role/agent.md"), "# coder\n").unwrap();
        check(&agents, &kernel, "coder").unwrap();
        // A folder with no agent.md is no agent.
        std::fs::create_dir_all(agents.join("empty")).unwrap();
        for agent in ["tess", "empty"] {
            assert!(said(&agents, &kernel, agent).starts_with(&format!("this host has no agent named `{agent}`")));
        }
    }

    #[test]
    fn a_name_that_is_no_agent_name_is_refused_before_the_disk() {
        let (agents, kernel) = folders();
        for name in ["", ".", "..", "../agents/house", "house/", ".house", "a b", &"a".repeat(65)] {
            assert!(said(&agents, &kernel, name).starts_with("`agent` is not an agent name"), "{name:?}");
        }
        // Every shape the kernel accepts gets past the shape check.
        for name in ["a", "0.b_c-d", &"a".repeat(64)] {
            assert!(said(&agents, &kernel, name).starts_with("this host has no agent"), "{name:?}");
        }
    }

    #[test]
    fn a_missing_agents_folder_is_not_no_such_agent_and_a_built_in_still_passes() {
        let (agents, kernel) = folders();
        let gone = agents.join("unmounted/agents");
        assert!(said(&gone, &kernel, "house").starts_with("couldn't check"));
        check(&gone, &kernel, "scratch").unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn what_cannot_be_read_is_not_no_such_agent() {
        use std::os::unix::fs::PermissionsExt;
        let (agents, kernel) = folders();
        std::os::unix::fs::symlink(agents.join("nowhere"), agents.join("linked")).unwrap();
        assert!(said(&agents, &kernel, "linked").starts_with("couldn't check"));
        // A file where the agent's folder would be: an error other than "not there".
        std::fs::write(agents.join("notes"), "").unwrap();
        assert!(said(&agents, &kernel, "notes").starts_with("couldn't check"));
        let mode = |m| std::fs::set_permissions(&agents, std::fs::Permissions::from_mode(m)).unwrap();
        mode(0o000);
        // Root reads it all the same; nothing to test then.
        let closed = std::fs::read_dir(&agents).is_err();
        let house = check(&agents, &kernel, "house");
        let builtin = check(&agents, &kernel, "scratch");
        mode(0o755);
        builtin.unwrap();
        if closed {
            assert!(house.unwrap_err().to_string().starts_with("couldn't check"));
        }
    }

    /// The method itself refuses, before it looks for the run socket.
    #[cfg(unix)]
    #[tokio::test]
    async fn issue_ask_token_refuses_an_agent_this_host_does_not_have() {
        use crate::api::{devices::Caller, dispatch, rig::Rig};
        let r = Rig::new().await;
        // The unit tests' stand-in for this machine's agents folder, never the real one.
        let agents = crate::core_front::process_folders().agents;
        assert!(agents.starts_with(std::env::temp_dir()), "{}", agents.display());
        let id = uuid::Uuid::new_v4().simple().to_string();
        let (real, unknown) = (format!("real-{id}"), format!("tess-{id}"));
        std::fs::create_dir_all(agents.join(&real)).unwrap();
        std::fs::write(agents.join(&real).join("agent.md"), "# real\n").unwrap();
        let ask = |agent: &str| {
            let body = serde_json::json!({"agent": agent, "session": "s", "pid": std::process::id()});
            dispatch(&r.hub, &Caller::Local, "issueAskToken", body)
        };
        let err = format!("{:#}", ask(&unknown).await.unwrap_err());
        assert!(err.contains(&format!("this host has no agent named `{unknown}`")), "{err}");
        // A real one gets as far as the run socket, which may or may not be listening in this process.
        if let Err(e) = ask(&real).await {
            assert!(format!("{e:#}").contains("run socket"), "{e:#}");
        }
    }
}
