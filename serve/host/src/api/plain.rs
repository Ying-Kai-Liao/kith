//! The words a person reads when an owner call fails on the host's own plumbing. kith-auth's stderr, the core-call
//! passthrough ("authority moved to the core, ...: core-call: x is not one of ...") and the like are for host.log and
//! terminals; the app shows one plain sentence. Text written for the person (`UserError` and the other user-facing
//! errors) never comes here.

/// Pieces of text that only a program, a crate or the core's method list says.
const INTERNAL: &[&str] =
    &["kith-auth", "core-call", "kith-core", "authority moved", "is not one of", "core method", "auth.json"];

/// Whether `message` carries words of the plumbing.
pub fn leaks(message: &str) -> bool {
    let lower = message.to_lowercase();
    INTERNAL.iter().any(|w| lower.contains(w))
}

/// `Couldn't {verb} {thing}.` for the call `method`; `Couldn't do that.` where the call can't be named. No "Nothing
/// changed." here: the boundary doesn't know whether a step ran.
pub fn sentence(method: &str) -> &'static str {
    match method {
        "removeConnector" => "Couldn't remove the connector.",
        "setPersonAccess" | "enforcePersonAccess" => "Couldn't change access.",
        "revokePerson" => "Couldn't remove access.",
        "unrevokePerson" => "Couldn't restore access.",
        "removeGrant" => "Couldn't take that access back.",
        "createInvite" | "createBotInvite" => "Couldn't make the invite.",
        "revokeInvite" | "revokeBotInvite" => "Couldn't cancel the invite.",
        "revokeBot" => "Couldn't remove the bot.",
        "decideBot" => "Couldn't answer the bot.",
        "setBotLimits" => "Couldn't change the bot's limits.",
        "setAutoAllowBots" | "setGuestAccounts" => "Couldn't change the setting.",
        "myAccountConnect" => "Couldn't connect the account.",
        "myAccountDisconnect" => "Couldn't disconnect the account.",
        "myAccountUse" => "Couldn't switch the account.",
        "shareAgent" => "Couldn't share the agent.",
        _ => "Couldn't do that.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_core_call_passthrough_is_internal() {
        let said = "kith-auth: authority moved to the core, and it gave no answer: core-call: people.secretClose is not one of terminal.open";
        assert!(leaks(said));
        assert!(!leaks("Couldn't connect Linear. Nothing changed."));
    }

    #[test]
    fn every_sentence_is_plain() {
        for m in ["removeConnector", "revokePerson", "myAccountUse", "nothingNamed"] {
            let s = sentence(m);
            assert!(s.starts_with("Couldn't ") && s.ends_with('.') && !leaks(s), "{s}");
        }
    }
}
