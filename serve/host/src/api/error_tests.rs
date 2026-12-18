//! What a failed call shows: the owner the full text unless it is words of the plumbing (then one plain sentence, the
//! error still under it), a guest only the words written for them.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::devices::{Forbidden, NotAllowed};
use super::hide_internals;
use anyhow::anyhow;

#[test]
fn internal_errors_are_replaced_for_guests_and_plumbing_text_for_the_owner() {
    let internal = || Err(anyhow!("No such file or directory").context("starting `npx kith-auth` in /Users/kai/x"));
    let owner = hide_internals(true, "m", internal()).unwrap_err();
    assert_eq!(format!("{owner:#}"), "starting `npx kith-auth` in /Users/kai/x: No such file or directory");
    let guest = hide_internals(false, "m", internal()).unwrap_err();
    let text = format!("{guest:#}");
    assert!(text.starts_with("Something went wrong on the host. (ref "), "{text}");
    assert!(!text.contains("/Users") && !text.contains("npx"), "{text}");
    // The core's method list or kith-auth's passthrough is never shown, even to the owner; the error is still the same one.
    let plumbing = || {
        Err(anyhow!(
            "kith-auth: authority moved to the core, and it gave no answer: core-call: people.x is not one of a, b"
        )
        .context(super::authority::CoreDown("down".into())))
    };
    let shown = hide_internals(true, "removeConnector", plumbing()).unwrap_err();
    assert!(shown.is::<super::authority::CoreDown>(), "a refusal stays the refusal it was");
    assert_eq!(super::error_status(&shown).1, "Couldn't remove the connector.");
    // Each failure gets its own id, so a report can be matched to one log line.
    let other = format!("{:#}", hide_internals(false, "m", internal()).unwrap_err());
    assert_ne!(text, other);
}

#[test]
fn errors_written_for_the_person_keep_their_text() {
    let denied = hide_internals(false, "m", Err(NotAllowed("Not yours.".into()).into())).unwrap_err();
    assert_eq!(denied.to_string(), "Not yours.");
    let local = hide_internals(false, "m", Err(Forbidden.into())).unwrap_err();
    assert_eq!(local.to_string(), "This can only be done at the computer itself.");
    assert!(hide_internals(false, "m", Ok(serde_json::json!(1))).is_ok());
}
