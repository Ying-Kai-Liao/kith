//! The address check of `kith kernel toolfence` for `WebFetch`, in a run that is not the owner's. `WebFetch` runs in the
//! Claude process, outside the shell sandbox, so the sandbox's domain list does not cover it: without this a guest could
//! read what answers on the owner's Mac, home network or Tailscale network. Only an http(s) URL of a public address
//! passes, and anything this parser is not sure of is refused (there is no `url` crate here, and the Python twin,
//! `kernel/lib/kith_webfence.py`, has to agree byte for byte). `tests/webfence_cases.json` is the table both are held to.
//!
//! Not stopped: the fetch looks the name up again, so a name that answers publicly here and privately a moment later gets
//! through; and a redirect Claude Code follows by itself (same host, or one that only adds or drops `www.`) is not seen
//! by the hook. One to any other host is handed back to the model, whose next call comes through here:
//! <https://code.claude.com/docs/en/tools-reference#webfetch-tool-behavior>

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};
use std::sync::mpsc;
use std::time::Duration;

use serde_json::Value;

pub const REFUSAL: &str =
    "This address is not reachable from this run: only public web pages can be fetched.";

const LOOKUP_LIMIT: Duration = Duration::from_secs(3);

/// Names that only a local network answers.
const LOCAL: &[&str] = &[
    ".local",
    ".localhost",
    ".internal",
    ".lan",
    ".home",
    ".home.arpa",
    ".intranet",
    ".ts.net",
];

/// Whether only a local network answers this name: no dot, or one of `LOCAL`. A final dot, spaces and case do not count.
/// `tests/local_name_cases.json` is the table both languages are held to.
#[must_use]
pub fn local_name(host: &str) -> bool {
    let host = host.trim().to_ascii_lowercase();
    let host = host.strip_suffix('.').unwrap_or(&host);
    !host.contains('.') || LOCAL.iter().any(|end| host.ends_with(end))
}

/// The system resolver; none for no answer within [`LOOKUP_LIMIT`].
pub fn system(host: &str) -> Option<Vec<IpAddr>> {
    let host = host.to_owned();
    within(LOOKUP_LIMIT, move || {
        Some(
            (host.as_str(), 443)
                .to_socket_addrs()
                .ok()?
                .map(|a| a.ip())
                .collect(),
        )
    })
}

/// `ask` on a thread of its own, given up after `limit`: `getaddrinfo` has no timeout, and the hook process ends anyway.
fn within<T: Send + 'static>(
    limit: Duration,
    ask: impl FnOnce() -> Option<T> + Send + 'static,
) -> Option<T> {
    let (send, answer) = mpsc::channel();
    std::thread::spawn(move || send.send(ask()));
    answer.recv_timeout(limit).ok().flatten()
}

/// Whether this `WebFetch` input may pass. `resolve` is only asked about a name that passed every other rule.
pub fn allowed(input: Option<&Value>, resolve: &dyn Fn(&str) -> Option<Vec<IpAddr>>) -> bool {
    let url = input.and_then(|i| i.get("url")).and_then(Value::as_str);
    match url.and_then(host_of) {
        Some(Host::Address(ip)) => public(ip),
        Some(Host::Name(name)) => {
            resolve(&name).is_some_and(|all| !all.is_empty() && all.into_iter().all(public))
        }
        None => false,
    }
}

enum Host {
    Address(IpAddr),
    Name(String),
}

/// The host of an absolute http(s) URL with no user part; none for anything else.
fn host_of(url: &str) -> Option<Host> {
    // A parser that drops or rewrites one of these would read another host than this one does.
    if url
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return None;
    }
    let (scheme, rest) = url.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    if authority.contains('@') {
        return None;
    }
    if let Some(bracketed) = authority.strip_prefix('[') {
        let (inside, after) = bracketed.split_once(']')?;
        if !after.is_empty() {
            port(after.strip_prefix(':')?)?;
        }
        // No zone id.
        if !inside
            .bytes()
            .all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.')
        {
            return None;
        }
        return Some(Host::Address(IpAddr::V6(inside.parse().ok()?)));
    }
    let host = match authority.split_once(':') {
        Some((host, p)) => {
            port(p)?;
            host
        }
        None => authority,
    };
    named(&decoded(host)?)
}

fn port(p: &str) -> Option<u16> {
    if p.len() > 5 || !p.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    p.parse().ok()
}

/// `host` percent-decoded and in lower case. ASCII only: turning another alphabet into the name that is looked up takes
/// IDNA tables neither side has, so such a host is refused.
fn decoded(host: &str) -> Option<String> {
    let mut bytes = host.bytes();
    let mut out = String::new();
    while let Some(mut b) = bytes.next() {
        if b == b'%' {
            let mut hex = || char::from(bytes.next()?).to_digit(16);
            b = u8::try_from(hex()? * 16 + hex()?).ok()?;
        }
        if !(b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')) {
            return None;
        }
        out.push(char::from(b.to_ascii_lowercase()));
    }
    Some(out)
}

fn named(host: &str) -> Option<Host> {
    let host = host.strip_suffix('.').unwrap_or(host);
    if host.split('.').any(str::is_empty) {
        return None;
    }
    let last = host.rsplit('.').next()?;
    // A last label like this makes clients read the whole host as an IPv4 address, in decimal, hex, octal or short form.
    // Only the plain dotted quad is taken (`Ipv4Addr` refuses leading zeros).
    if last.starts_with("0x") || last.bytes().all(|b| b.is_ascii_digit()) {
        return Some(Host::Address(IpAddr::V4(host.parse().ok()?)));
    }
    if !host.contains('.') || LOCAL.iter().any(|end| host.ends_with(end)) {
        return None;
    }
    Some(Host::Name(host.to_owned()))
}

fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => public_v4(a),
        IpAddr::V6(a) => public_v6(a),
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !matches!(
        (a, b, c),
        (0 | 10 | 127 | 224.., _, _)
            | (100, 64..=127, _)
            | (169, 254, _)
            | (172, 16..=31, _)
            | (192, 0, 0 | 2)
            | (192, 168, _)
            | (198, 18 | 19, _)
            | (198, 51, 100)
            | (203, 0, 113)
    )
}

/// An address that carries an IPv4 one is judged by it. Otherwise only global unicast (`2000::/3`) passes, which leaves out
/// loopback, unique local, link local, multicast and whatever is not handed out; Teredo (`2001::/32`, which carries an IPv4
/// address in a scrambled form) and the documentation block are refused too.
fn public_v6(ip: Ipv6Addr) -> bool {
    let segments = ip.segments();
    let v4 =
        |high: u16, low: u16| public_v4(Ipv4Addr::from(u32::from(high) << 16 | u32::from(low)));
    match segments {
        // ::a.b.c.d, ::ffff:a.b.c.d and 64:ff9b::a.b.c.d (NAT64).
        [0, 0, 0, 0, 0, 0 | 0xffff, high, low] | [0x64, 0xff9b, 0, 0, 0, 0, high, low] => {
            v4(high, low)
        }
        // 6to4.
        [0x2002, high, low, ..] => v4(high, low),
        [0x2001, 0 | 0xdb8, ..] => false,
        _ => segments[0] & 0xe000 == 0x2000,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::cell::RefCell;
    use std::time::Duration;

    use serde_json::{Value, json};

    use super::{REFUSAL, allowed, local_name, within};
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
    fn local_names() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../tests/local_name_cases.json")).unwrap();
        for case in &cases {
            let host = case["host"].as_str().unwrap();
            assert_eq!(json!(local_name(host)), case["local"], "{host:?}");
        }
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
            assert!(
                out.contains("\"permissionDecision\": \"deny\""),
                "{url}: {out}"
            );
            assert!(out.contains(REFUSAL), "{url}: {out}");
        }
        assert_eq!(call("WebFetch", "https://1.1.1.1/"), "");
        // Only WebFetch is judged by its URL.
        assert_eq!(call("Read", "http://127.0.0.1/"), "");
    }
}
