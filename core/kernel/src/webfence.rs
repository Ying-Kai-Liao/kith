//! Stub.

use std::net::IpAddr;
use std::time::Duration;

use serde_json::Value;

pub const REFUSAL: &str = "This address is not reachable from this run: only public web pages can be fetched.";

pub fn allowed(_input: Option<&Value>, _resolve: &dyn Fn(&str) -> Option<Vec<IpAddr>>) -> bool {
    true
}

fn within<T: Send + 'static>(_limit: Duration, ask: impl FnOnce() -> Option<T> + Send + 'static) -> Option<T> {
    ask()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::time::Duration;

    use serde_json::{Value, json};

    use super::{REFUSAL, allowed, within};
    use crate::toolfence;

    #[test]
    fn the_table() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../tests/webfence_cases.json")).unwrap();
        let mut wrong = Vec::new();
        for case in &cases {
            let asked = RefCell::new(Vec::new());
            let got = allowed(Some(&json!({"url": case["url"]})), &|host| {
                asked.borrow_mut().push(host.to_owned());
                // Unless the case says otherwise every name is public, so a refusal is the URL's own doing.
                let answer = case.get("dns").cloned().unwrap_or(json!(["1.1.1.1"]));
                answer
                    .as_array()?
                    .iter()
                    .map(|a| a.as_str()?.split('%').next()?.parse().ok())
                    .collect()
            });
            if json!(got) != case["ok"] {
                wrong.push(format!("{}: {}", case["why"], case["url"]));
            }
            if let Some(host) = case.get("asks") {
                assert_eq!(json!(asked.into_inner()), json!([host]), "{}", case["url"]);
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn a_call_with_no_url_is_refused() {
        for input in [None, Some(json!(null)), Some(json!("x")), Some(json!({}))] {
            assert!(!allowed(input.as_ref(), &|_| None), "{input:?}");
        }
    }

    #[test]
    fn a_slow_lookup_is_given_up() {
        let slow = within(Duration::from_millis(10), || {
            std::thread::sleep(Duration::from_secs(5));
            Some(1)
        });
        assert_eq!(slow, None);
        assert_eq!(within(Duration::from_secs(5), || Some(1)), Some(1));
    }

    // Through the hook's entry point, on addresses that never reach the resolver.
    #[test]
    fn the_hook_refuses_the_call() {
        let call = |tool: &str, url: &str| {
            toolfence::run(
                json!({"tool_name": tool, "tool_input": {"url": url}})
                    .to_string()
                    .as_bytes(),
            )
        };
        for url in ["http://127.0.0.1/", "http://localhost:3000/", "nope"] {
            let out = call("WebFetch", url);
            assert!(out.contains("\"permissionDecision\": \"deny\""), "{url}: {out}");
            assert!(out.contains(REFUSAL), "{url}: {out}");
        }
        assert_eq!(call("WebFetch", "https://1.1.1.1/"), "");
        // Only WebFetch is judged by its URL.
        assert_eq!(call("Read", "http://127.0.0.1/"), "");
    }
}
