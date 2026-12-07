//! `kith kernel steps <verb>`: a role's declared steps, run outside any sandbox with the granted service's secret
//! (`kith-kernel`'s `steps` module). The host's timer runs `steps run --all`; the grant is read through the same authority the
//! launch uses, so a Mac whose tables moved to the core asks the core.

use std::io::Write as _;
use std::path::PathBuf;

use kith_kernel::steps::{cli, run::Ctx};

use crate::kernel;

/// `kith kernel steps [--kernel DIR] <verb> ...`; returns the exit code.
pub fn run(kernel_dir: Option<PathBuf>, args: &[String]) -> i32 {
    let home = kith_kernel::paths::process_home();
    let kernel_dir = kernel_dir.or_else(kernel::current_kernel).unwrap_or_else(|| home.join("kith/kernel"));
    crate::launch_cmd::install_core();
    let ctx = Ctx::from_process(&kernel_dir);
    let env = |k: &str| std::env::var(k).ok();
    let out = cli::run(&ctx, &env, args);
    print!("{}", out.stdout);
    eprint!("{}", out.stderr);
    let _ = std::io::stdout().flush();
    out.code
}
