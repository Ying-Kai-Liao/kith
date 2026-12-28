//! Which run may act on the launchd job (the systemd unit, the Windows Run key) with a command a person typed. The rule
//! itself is `kith_kernel::hostlocal::which::may_restart`; this only words the refusal. The updater's own stop and start
//! do not ask: they run for the host that is already installed.

use super::guard;
use anyhow::{Result, bail};
use kith_kernel::hostlocal::which::{NOT_MINE, elsewhere, may_restart};
use kith_kernel::paths::Env;
use std::path::Path;

const NAMED: &str = "KITH_SERVE_DIR names a folder that is not this account's own ~/.kith/serve, and the background \
                     service is that host's: unset it to act on the service";
const NOT_YOURS: &str = "HOME is not this account's home folder, so the background service is not this run's";

/// Why this run may not act on the job; `None` when it may.
fn refusal(home: &Path, kernel: &Path, env: Env<'_>) -> Option<&'static str> {
    if may_restart(home, kernel, env) {
        None
    } else if elsewhere(home, kernel, env) {
        Some(NOT_MINE)
    } else if env("KITH_SERVE_DIR").is_some_and(|v| !v.is_empty()) {
        Some(NAMED)
    } else {
        Some(NOT_YOURS)
    }
}

/// Call before anything a refused command must not change.
pub(crate) fn may_touch_job() -> Result<()> {
    // A test's own job: `guard` checks the label, and it is never the account's.
    if std::env::var_os("KITH_SERVE_TEST_LABEL").is_some_and(|v| !v.is_empty()) {
        return guard();
    }
    let home = kith_kernel::paths::process_home();
    // With no kernel found, the one `folders` assumes: an empty path would make the current folder the default.
    let kernel = crate::kernel::current_kernel().unwrap_or_else(|| home.join("kith/kernel"));
    let env = &kith_kernel::paths::process_env;
    match refusal(&home, &kernel, env) {
        None => Ok(()),
        Some(why) if why == NOT_YOURS => {
            // `guard` names both homes; a `HOME` it accepts is still refused.
            guard()?;
            bail!("{NOT_YOURS}")
        }
        Some(why) => bail!("No host for this run: {why}"),
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use kith_kernel::hostlocal::which::{Find, Use, account_home, find_own_for};

    // Asks the rule only: nothing here touches a job or a host.
    fn asked(home: &Path, set: &[(&str, &str)]) -> Option<&'static str> {
        let env = |k: &str| set.iter().find(|(n, _)| *n == k).map(|(_, v)| (*v).to_owned());
        refusal(home, Path::new("/nonexistent-kernel"), &env)
    }

    #[test]
    fn default_folders_keep_the_job_and_the_socket() {
        let account = account_home().unwrap();
        assert_eq!(asked(&account, &[]), None);
        let env = |_: &str| None;
        let kernel = Path::new("/nonexistent-kernel");
        assert_eq!(
            find_own_for(&account, Some(&account), kernel, &env, 19224, Use::Socket),
            Find::Host { data: account.join(".kith/serve"), port: "19224".to_owned(), said: true }
        );
    }

    #[test]
    fn another_home_and_another_named_host_are_refused() {
        let account = account_home().unwrap();
        for var in ["KITH_HOME", "KITH_AGENTS", "KITH_STATE"] {
            assert_eq!(asked(&account, &[(var, "/nonexistent-elsewhere")]), Some(NOT_MINE), "{var}");
        }
        assert_eq!(asked(&account, &[("KITH_SERVE_DIR", "/nonexistent-sandbox")]), Some(NAMED));
        let own = account.join(".kith/serve").to_string_lossy().into_owned();
        assert_eq!(asked(&account, &[("KITH_SERVE_DIR", &own)]), None);
        assert_eq!(asked(Path::new("/nonexistent-home"), &[]), Some(NOT_YOURS));
    }
}
