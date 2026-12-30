//! Which methods a session may send. Which tabs it may name with them is checked where they are routed (`commands`).
//!
//! `Target` and `Browser` reach past a tab wherever they are sent from, so they are default-deny on every session.
//! A browser session is default-deny altogether: `Fetch` or `Tracing` there would watch every tab. A tab's own session
//! keeps the rest of the protocol, less what signs everyone out of the shared profile or watches the whole browser.

/// What a client is told. A refusal is always a real CDP error, never a success that did nothing.
pub(crate) const REFUSED: &str = "Not allowed in a shared browser";

/// Allowed wherever they are sent from, subject to the ownership checks in `commands`.
const SHARED: &[&str] = &[
    "Browser.cancelDownload",
    "Browser.close",
    "Browser.getVersion",
    "Browser.getWindowBounds",
    "Browser.getWindowForTarget",
    "Browser.grantPermissions",
    "Browser.setContentsSize",
    "Browser.setDownloadBehavior",
    "Browser.setPermission",
    "Browser.setWindowBounds",
    "Target.activateTarget",
    "Target.attachToBrowserTarget",
    "Target.attachToTarget",
    "Target.closeTarget",
    "Target.createBrowserContext",
    "Target.createTarget",
    "Target.detachFromTarget",
    "Target.disposeBrowserContext",
    "Target.getBrowserContexts",
    "Target.getTargetInfo",
    "Target.getTargets",
    "Target.setAutoAttach",
    "Target.setDiscoverTargets",
];

/// The rest a browser session may send.
const BROWSER_SESSION: &[&str] = &["Storage.getCookies", "Storage.setCookies"];

/// Refused on a tab's session too.
const NEVER: &[&str] = &[
    "Network.clearBrowserCookies",
    "Storage.clearCookies",
    "Storage.clearDataForOrigin",
    "Storage.clearDataForStorageKey",
    "Tracing.start",
];

pub(crate) fn allowed(method: &str, browser_session: bool) -> bool {
    if SHARED.contains(&method) {
        return true;
    }
    if browser_session {
        return BROWSER_SESSION.contains(&method);
    }
    !(method.starts_with("Target.") || method.starts_with("Browser.") || NEVER.contains(&method))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_could_sign_everyone_out_or_reach_other_tabs_is_refused_on_every_session() {
        for method in [
            "Storage.clearCookies",
            "Network.clearBrowserCookies",
            "Storage.clearDataForOrigin",
            "Storage.clearDataForStorageKey",
            "Browser.resetPermissions",
            "Browser.crash",
            "Target.exposeDevToolsProtocol",
            "Target.setRemoteLocations",
            "Target.sendMessageToTarget",
            "Target.autoAttachRelated",
        ] {
            assert!(
                !allowed(method, true) && !allowed(method, false),
                "{method}"
            );
        }
    }

    #[test]
    fn a_browser_session_is_default_deny_and_a_tab_session_keeps_its_own_protocol() {
        for method in [
            "Fetch.enable",
            "Network.enable",
            "Tracing.start",
            "IO.read",
            "SomethingNew.do",
        ] {
            assert!(!allowed(method, true), "{method}");
        }
        for method in [
            "Fetch.enable",
            "Network.setCookies",
            "Network.getAllCookies",
            "Runtime.evaluate",
        ] {
            assert!(allowed(method, false), "{method}");
        }
        assert!(allowed("Storage.setCookies", true) && allowed("Storage.getCookies", true));
    }
}
