//! Which run may act on the launchd job (the systemd unit, the Windows Run key) with a command a person typed. The rule
//! itself is `kith_kernel::hostlocal::which::may_restart`, or `may_install` for the commands that write the job (which a
//! first install with a moved `KITH_SERVE_HOME` passes); this only words the refusal. The updater's own stop and start do
//! not ask: they run for the host that is already installed.

use super::guard;
use anyhow::{Result, bail};
use kith_kernel::hostlocal::which::{NOT_MINE, account_home, elsewhere, may_install_for, may_restart_for};
use kith_kernel::paths::{Env, process_env};
use std::ffi::OsString;
use std::path::Path;

const NAMED: &str = "KITH_SERVE_DIR names a folder that is not this account's own ~/.kith/serve, and the background \
                     service is that host's: unset it to act on the service";
const NOT_YOURS: &str = "HOME is not this account's home folder, so the background service is not this run's";

// The same words as kernel/lib/kith_hostlocal.py's MOVED.
const MOVED: &str = "KITH_SERVE_HOME names a folder the background service does not use: unset it to act on the \
                     service; to move the service there, uninstall it first";

/// Why this run may not act on the job; `None` when it may. `install`: the command writes the job.
fn refusal(home: &Path, account: Option<&Path>, kernel: &Path, env: Env<'_>, install: bool) -> Option<&'static str> {
    let may = if install { may_install_for } else { may_restart_for };
    let unmoved = |k: &str| env(k).filter(|_| k != "KITH_SERVE_HOME");
    if may(home, account, kernel, env) {
        None
    } else if may(home, account, kernel, &unmoved) {
        // Only the folder is wrong: the older refusals come first.
        Some(MOVED)
    } else if elsewhere(home, kernel, env) {
        Some(NOT_MINE)
    } else if env("KITH_SERVE_DIR").is_some_and(|v| !v.is_empty()) {
        Some(NAMED)
    } else {
        Some(NOT_YOURS)
    }
}

/// A `KITH_SERVE_HOME` that is not UTF-8, as a relative path, which the rule refuses: `process_env` would drop it, and
/// `data_dir` uses it all the same.
fn unreadable_folder(name: &str, value: Option<OsString>) -> Option<String> {
    let dropped = name == "KITH_SERVE_HOME" && value.is_some_and(|v| v.to_str().is_none());
    dropped.then(|| "not-utf-8".to_owned())
}

/// Call before anything a refused command must not change.
pub(crate) fn may_touch_job() -> Result<()> {
    asked_of_this_run(false)
}

/// [`may_touch_job`] for the commands that write the job: install and a typed update.
pub(crate) fn may_install_job() -> Result<()> {
    asked_of_this_run(true)
}

fn asked_of_this_run(install: bool) -> Result<()> {
    // A test's own job: `guard` checks the label, and it is never the account's.
    if std::env::var_os("KITH_SERVE_TEST_LABEL").is_some_and(|v| !v.is_empty()) {
        return guard();
    }
    let home = kith_kernel::paths::process_home();
    // With no kernel found, the one `folders` assumes: an empty path would make the current folder the default.
    let kernel = crate::kernel::current_kernel().unwrap_or_else(|| home.join("kith/kernel"));
    let env = |k: &str| unreadable_folder(k, std::env::var_os(k)).or_else(|| process_env(k));
    match refusal(&home, account_home().as_deref(), &kernel, &env, install) {
        None => Ok(()),
        Some(why) if why == NOT_YOURS => {
            // `guard` names both homes; a `HOME` it accepts is still refused.
            guard()?;
            bail!("{NOT_YOURS}")
        }
        Some(why) if why == MOVED => bail!("{MOVED}"),
        Some(why) => bail!("No host for this run: {why}"),
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use kith_kernel::hostlocal::which::{Find, Use, find_own_for};
    use std::os::unix::ffi::OsStringExt as _;

    // Asks the rule only: nothing here touches a job or a host.
    fn asked(home: &Path, set: &[(&str, &str)]) -> Option<&'static str> {
        let env = |k: &str| set.iter().find(|(n, _)| *n == k).map(|(_, v)| (*v).to_owned());
        refusal(home, account_home().as_deref(), Path::new("/nonexistent-kernel"), &env, false)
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

    struct Account(std::path::PathBuf);

    impl Drop for Account {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A throwaway account whose job file names its own `~/.kith/serve`, or none. The real one is never read.
    fn account_with_job(tag: &str, installed: bool) -> Account {
        let account = Account(std::env::temp_dir().join(format!("kith-jobrule-{tag}-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&account.0);
        let live = account.0.join(".kith/serve");
        std::fs::create_dir_all(&live).unwrap();
        if installed {
            let (file, text) = if cfg!(target_os = "macos") {
                let dict = format!("<dict><key>KITH_SERVE_HOME</key><string>{}</string></dict>", live.display());
                let text = format!("<plist><dict><key>EnvironmentVariables</key>{dict}</dict></plist>\n");
                ("Library/LaunchAgents/dev.kith.serve.plist", text)
            } else {
                let text = format!("[Service]\nEnvironment=\"KITH_SERVE_HOME={}\"\n", live.display());
                (".config/systemd/user/kith-serve.service", text)
            };
            let file = account.0.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        account
    }

    #[test]
    fn a_folder_the_job_does_not_use_is_refused_after_the_older_refusals() {
        let installed = account_with_job("refused", true);
        let account = installed.0.as_path();
        let ask = |home: &Path, set: &[(&str, &str)], install: bool| {
            let env = |k: &str| set.iter().find(|(n, _)| *n == k).map(|(_, v)| (*v).to_owned());
            refusal(home, Some(account), Path::new("/nonexistent-kernel"), &env, install)
        };
        let sandbox = ("KITH_SERVE_HOME", "/nonexistent-sandbox");
        let live = account.join(".kith/serve").to_string_lossy().into_owned();
        for install in [false, true] {
            assert_eq!(ask(account, &[sandbox], install), Some(MOVED));
            assert_eq!(ask(account, &[("KITH_SERVE_HOME", &live)], install), None);
            assert_eq!(ask(account, &[sandbox, ("KITH_SERVE_DIR", &live)], install), Some(MOVED));
            let named = [("KITH_SERVE_HOME", live.as_str()), ("KITH_SERVE_DIR", "/nonexistent-dir")];
            assert_eq!(ask(account, &named, install), Some(NAMED));
            assert_eq!(ask(account, &[sandbox, ("KITH_HOME", "/nonexistent-elsewhere")], install), Some(NOT_MINE));
            assert_eq!(ask(Path::new("/nonexistent-home"), &[sandbox], install), Some(NOT_YOURS));
        }
    }

    #[test]
    fn with_no_job_only_a_command_that_writes_it_takes_a_moved_folder() {
        let bare = account_with_job("bare", false);
        let env = |k: &str| (k == "KITH_SERVE_HOME").then(|| "/nonexistent-moved".to_owned());
        let ask = |install| refusal(&bare.0, Some(&bare.0), Path::new("/nonexistent-kernel"), &env, install);
        assert_eq!(ask(true), None);
        assert_eq!(ask(false), Some(MOVED));
    }

    #[test]
    fn a_folder_that_is_not_utf8_is_refused() {
        let bad = OsString::from_vec(vec![b'/', 0xff]);
        let stand_in = unreadable_folder("KITH_SERVE_HOME", Some(bad.clone())).unwrap();
        assert!(!Path::new(&stand_in).is_absolute());
        assert_eq!(unreadable_folder("KITH_SERVE_DIR", Some(bad)), None);
        assert_eq!(unreadable_folder("KITH_SERVE_HOME", Some("/fine".into())), None);

        let installed = account_with_job("utf8", true);
        let env = |k: &str| (k == "KITH_SERVE_HOME").then(|| stand_in.clone());
        let kernel = Path::new("/nonexistent-kernel");
        assert_eq!(refusal(&installed.0, Some(&installed.0), kernel, &env, false), Some(MOVED));
    }
}
