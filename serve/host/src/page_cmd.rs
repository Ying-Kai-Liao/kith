//! `kith kernel page ...`: `kith page show|bind|fill` as a client of the core's `page.*` rows (`kith-kernel`'s `page` module).
//! Like `rename_cmd`, this is the one place that reaches the core, because the crate never does. The rows are the daemon's
//! alone (no embedded run: a fill is two claim transactions beside the running core), so a missing daemon is no answer.
//! `kernel/bin/kith` routes `kith page` here when the program lists `pages`. The run socket's `pageFill` for a run's fill is
//! the crate's own route (`page::fill`); only the owner's shell comes through here.

use kith_kernel::paths::process_home;
use kith_kernel::permit::Env;
use kith_kernel::wake::{Call, Fail};
use serde_json::Value;

/// One owner call of a `page.*` row. A read may be sent again when the connection breaks; a bind or a fill may have run.
fn call(method: &str, params: &Value) -> Result<Value, Fail> {
    let folders = crate::kernel::folders(&process_home());
    match kith_core::reach(&folders, method, params, method == "page.get") {
        kith_core::Reached::Answered(v) if v.is_object() => Ok(v),
        kith_core::Reached::Answered(_) => Err(Fail::NoAnswer("the answer is not a JSON object".to_owned())),
        kith_core::Reached::Refused(kith_core::Error::Busy(why)) => Err(Fail::NoAnswer(why)),
        kith_core::Reached::Refused(e) => Err(Fail::Refused(e.to_string())),
        kith_core::Reached::NoDaemon => Err(Fail::NoAnswer("no core daemon answers".to_owned())),
        // A daemon of an older table lacks the rows: the hello names them, and the client says what to do.
        kith_core::Reached::Mismatch(note) if note.contains("page.") => {
            Err(Fail::Refused("kith-core: no such method".to_owned()))
        }
        kith_core::Reached::Mismatch(note) | kith_core::Reached::Lost(note) => Err(Fail::NoAnswer(note)),
    }
}

/// `kith kernel page ARGS...`; returns the exit code.
pub fn main(args: &[String]) -> i32 {
    let (mut out, mut err) = (std::io::stdout().lock(), std::io::stderr().lock());
    let c: &Call = &call;
    kith_kernel::page::run(args, &Env::from_process(), c, &mut std::io::stdin().lock(), &mut out, &mut err)
}
