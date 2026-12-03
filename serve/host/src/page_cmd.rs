//! `kith kernel page ...`: `kith page show|bind|fill` as a client of the core's `page.*` rows (`kith-kernel`'s `page` module).
//! Like `rename_cmd`, this is the one place that reaches the core, because the crate never does: each call is
//! `core_front::page_call`'s, in this process. `kernel/bin/kith` routes `kith page` here when the program lists `pages`.
//! A run's fill never comes through here: it is the crate's own `pageFill` on the host's run socket (`page::fill`).

use std::time::Duration;

use kith_kernel::permit::Env;
use kith_kernel::wake::{Call, Fail};
use serde_json::Value;

use crate::core_front::{self, CallEnd};

/// A fill waits for two short claim transactions and a few small files.
const CALL_SECS: u64 = 30;

fn call(method: &str, params: &Value) -> Result<Value, Fail> {
    match core_front::page_call(method, params, Duration::from_secs(CALL_SECS)) {
        CallEnd::Answered(v) if v.is_object() => Ok(v),
        CallEnd::Answered(_) => Err(Fail::NoAnswer("the answer is not a JSON object".to_owned())),
        CallEnd::Refused(why) => Err(Fail::Refused(if why.is_empty() { "refused".to_owned() } else { why })),
        // A daemon of an older table lacks the rows: the hello names them, and the client says what to do.
        CallEnd::NoAnswer(note, _) if note.contains("page.") => {
            Err(Fail::Refused("kith-core: no such method".to_owned()))
        }
        CallEnd::NoAnswer(why, code) => {
            Err(Fail::NoAnswer(if why.is_empty() { format!("the core exited {code}") } else { why }))
        }
    }
}

/// `kith kernel page ARGS...`; returns the exit code.
pub fn main(args: &[String]) -> i32 {
    let (mut out, mut err) = (std::io::stdout().lock(), std::io::stderr().lock());
    let c: &Call = &call;
    kith_kernel::page::run(args, &Env::from_process(), c, &mut std::io::stdin().lock(), &mut out, &mut err)
}
