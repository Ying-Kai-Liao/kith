//! M3 lane: conversations. The claim code (M3-2) is `claims`: the start protocol of runtime-design section 4 over the
//! tables of migration 80. The wire paths (holder pipes, the warm runner, `terminal.open`) call it later.

pub(crate) mod basis;
#[cfg(test)]
mod basis_tests;
pub(crate) mod claims;
pub(crate) mod detached;
#[cfg(test)]
mod detached_tests;
pub(crate) mod external;
#[cfg(test)]
mod props;
#[cfg(test)]
mod reaper_tests;
pub(crate) mod reconcile;
#[cfg(test)]
mod reconcile_tests;
pub(crate) mod sched_run;
pub(crate) mod share_off;
#[cfg(test)]
mod tests;
pub(crate) mod warm;
#[cfg(test)]
mod warm_tests;
