//! A person's one monthly limit over all their agents, checked where a turn starts (package J). It sits next to the
//! per-agent budget in `plan.rs`: both apply, and either one stops the turn. Only the start is checked, so a turn that
//! is running finishes, and two turns starting together may overshoot by one turn each.

use super::assemble::plain_number;

/// The line for a person at their cap. The host reads it back (`limits.rs`, `refused_at`) to tell this cap from the
/// per-agent one, so the words " has used $" and " this month across their agents" are its contract.
pub fn over_text(person: &str, spent: f64, cap: &str) -> String {
    format!(
        "kith: {person} has used ${spent:.2} of their ${cap} this month across their agents; the owner can raise it (kith auth person-cap {person} ..)"
    )
}

/// The line for a person whose spend can't be read, under either limit. It reaches them in the app after "Couldn't run this
/// agent for you: " (the host drops "kith: "), so it is plain words and names no cause. It must not hold " has used $",
/// which the host reads as a limit (`limits.rs`, `refused_at`).
pub(super) fn unread_text(person: &str) -> String {
    format!(
        "kith: {person}'s spending this month can't be checked right now, so this message was not run; try again in a minute"
    )
}

/// What the check says, and whether it ends the launch.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Said {
    pub text: String,
    pub stops: bool,
}

/// Whether `person` may start a turn under `cap` (their `person_budget`, dollars a month as text; empty for none).
/// `spent` reads this month's cost over every agent of theirs (their bots' and old ids too) and gives the ledger's text,
/// None when the ledger does not answer. Anyone but the owner stops on a cap or a spend that can't be read (it is not
/// "no limit"); the owner is never stopped, only told.
pub(super) fn check(
    person: &str,
    owner: bool,
    cap: &str,
    spent: impl FnOnce() -> Option<String>,
) -> Option<Said> {
    if cap.is_empty() {
        return None;
    }
    if !owner && !plain_number(cap) {
        return Some(Said {
            text: format!(
                "kith: {person}'s spending limit across their agents can't be read; ask the owner to set it again"
            ),
            stops: true,
        });
    }
    let unread = || Said {
        text: unread_text(person),
        stops: true,
    };
    let spent = match spent() {
        None if owner => "0".to_owned(),
        None => return Some(unread()),
        Some(t) if !owner && !plain_number(&t) => return Some(unread()),
        Some(t) => t,
    };
    let f = |x: &str| x.trim().parse::<f64>().ok();
    let (sp, bu) = (f(&spent)?, f(cap)?);
    (sp >= bu).then(|| Said {
        text: over_text(person, sp, cap),
        stops: !owner,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn spent(t: &'static str) -> impl FnOnce() -> Option<String> {
        move || Some(t.to_owned())
    }

    #[test]
    fn no_cap_asks_nothing() {
        assert_eq!(check("sam", false, "", || panic!("read the ledger")), None);
    }

    #[test]
    fn at_or_over_the_cap_stops_a_guest_and_only_tells_the_owner() {
        let said = check("sam", false, "20", spent("20.0000")).unwrap();
        assert!(said.stops);
        assert_eq!(
            said.text,
            "kith: sam has used $20.00 of their $20 this month across their agents; the owner can raise it (kith auth person-cap sam ..)"
        );
        assert_eq!(check("sam", false, "20", spent("19.9999")), None);
        let said = check("kai", true, "20", spent("25.5")).unwrap();
        assert!(!said.stops, "the owner is never stopped");
    }

    #[test]
    fn a_cap_that_cant_be_read_stops_a_guest_but_not_the_owner() {
        for bad in ["nan", "inf", "-5", "1e3", "abc", "1.2.3"] {
            let said = check("sam", false, bad, || panic!("no spend to compare")).unwrap();
            assert!(said.stops && said.text.contains("can't be read"), "{bad}");
            // the owner is never stopped, whatever the cap says
            assert!(
                check("kai", true, bad, spent("0")).is_none_or(|s| !s.stops),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_spend_that_cant_be_read_stops_a_guest_but_not_the_owner() {
        // the words a guest reads in the app: no cause, and nothing the host takes for a limit
        let words = Said {
            text: "kith: sam's spending this month can't be checked right now, so this message was not run; try again in a minute".to_owned(),
            stops: true,
        };
        assert_eq!(check("sam", false, "20", || None).as_ref(), Some(&words));
        assert_eq!(check("sam", false, "20", spent("oops")), Some(words));
        assert_eq!(check("kai", true, "20", || None), None);
        assert_eq!(check("kai", true, "20", spent("oops")), None);
    }
}
