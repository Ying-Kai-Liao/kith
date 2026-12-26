//! The reasoning effort to ask an engine for over ACP, given what its `thought_level` option lists. One rule for app
//! chats and one-shots; the terminal has its own flags (`tui`).

/// The levels Kith itself names (`kith <agent> set effort`, routines). An engine may list others, which `-e` passes on.
pub const EFFORT_LEVELS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// A value the engine lists goes as it is. `max` when it isn't listed becomes `xhigh`, the highest level of an engine
/// with no `max`. Nothing listed: the option takes any value. The caller checks the answer against `listed`.
pub fn effort_for<'a>(effort: &'a str, listed: &[&str]) -> &'a str {
    if effort == "max" && !listed.is_empty() && !listed.contains(&effort) {
        "xhigh"
    } else {
        effort
    }
}

#[cfg(test)]
mod tests {
    use super::effort_for;

    #[test]
    fn max_becomes_xhigh_only_when_the_engine_does_not_list_it() {
        assert_eq!(effort_for("max", &["low", "max"]), "max");
        assert_eq!(effort_for("max", &["low", "xhigh"]), "xhigh");
        assert_eq!(effort_for("max", &[]), "max");
        assert_eq!(effort_for("high", &["low"]), "high");
    }
}
