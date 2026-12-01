//! `kith kernel rename OLD NEW`: `kith rename` as a client of the core's `agents.rename` row (`kith-kernel`'s `rename` module).
//! Like `wake_cmd`, this is the one place that reaches the core, because the crate never does: each call is `core-call`'s own, in
//! this process (`core_front::core_call_within`). `kernel/bin/kith` routes `kith rename` here when the program lists `rename`.

use std::time::Duration;

use kith_kernel::paths::process_env;
use kith_kernel::rename::run;
use kith_kernel::wake::{Call, Fail};
use serde_json::Value;

use crate::core_front::{self, CallEnd};

/// The rename waits for the package facts of both folders (a disk read) before it takes the core lock.
const CALL_SECS: u64 = 30;

/// `agents.rename` reaches the owner socket through `core-call`'s own list (`core_front::CORE_CALL_METHODS`). A call whose
/// answer was lost is safe to make again: the same rename answers its own record.
fn call(method: &str, params: &Value) -> Result<Value, Fail> {
    match core_front::core_call_within(method, params, Duration::from_secs(CALL_SECS)) {
        CallEnd::Answered(v) if v.is_object() => Ok(v),
        CallEnd::Answered(_) => Err(Fail::NoAnswer("the answer is not a JSON object".to_owned())),
        CallEnd::Refused(why) => Err(Fail::Refused(if why.is_empty() { "refused".to_owned() } else { why })),
        CallEnd::NoAnswer(why, code) => {
            Err(Fail::NoAnswer(if why.is_empty() { format!("core-call exited {code}") } else { why }))
        }
    }
}

/// `kith kernel rename OLD NEW [--json]`; returns the exit code.
pub fn main(args: &[String]) -> i32 {
    let (mut out, mut err) = (std::io::stdout().lock(), std::io::stderr().lock());
    let c: &Call = &call;
    run(args, &process_env, c, &mut out, &mut err)
}
