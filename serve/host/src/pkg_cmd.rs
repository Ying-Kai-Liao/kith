//! `kith kernel pkg <verb>`: `kernel/bin/kith-pkg resolve` (the pinned package folder a run starts from) from the `kith-kernel`
//! crate. The launch asks it (in-process in the Rust launch, through the router in `kernel/bin/kith`) while `pkg` is in `lib/core-switched.txt`; `KITH_CORE=python` is the rollback.

use std::io::Write as _;
use std::path::PathBuf;

use kith_kernel::pkg::{Ctx, cli, selfedit};

use crate::kernel;

/// `kith kernel pkg [--kernel DIR] <verb> ...`; returns the exit code.
pub fn run(kernel_dir: Option<PathBuf>, args: &[String]) -> i32 {
    print_out(&cli::run(&ctx(kernel_dir), args))
}

/// `kith kernel self [--kernel DIR] <verb> ...` (`kith self`); returns the exit code.
pub fn run_self(kernel_dir: Option<PathBuf>, args: &[String]) -> i32 {
    let env = kith_kernel::permit::Env::from_process();
    print_out(&selfedit::cli::run(&ctx(kernel_dir), &env, args))
}

fn ctx(kernel_dir: Option<PathBuf>) -> Ctx {
    let home = kith_kernel::paths::process_home();
    let kernel_dir = kernel_dir.or_else(kernel::current_kernel).unwrap_or_else(|| home.join("kith/kernel"));
    Ctx::from_process(&kernel_dir)
}

fn print_out(out: &cli::Out) -> i32 {
    print!("{}", out.stdout);
    eprint!("{}", out.stderr);
    let _ = std::io::stdout().flush();
    out.code
}
