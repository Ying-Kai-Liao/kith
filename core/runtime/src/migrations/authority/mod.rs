//! M2 lane A: authority (people, grants, access requests, revoke). Versions 10-19, one file per step (`m0010_<what>.rs` holding a `pub(super) const MIGRATION`),
//! listed in `STEPS` below in version order, first step 10, no gaps (`migrations::check`).

use super::Migration;

mod m0010_authority_read;
mod m0011_authority_write;
mod m0012_access_requests;
mod m0013_agent_access;
mod m0014_open_removals;
mod m0015_person_handles;
mod m0016_helper_since;
mod m0017_person_budget;
mod m0018_own_accounts;
mod m0019_routines;

pub(super) const STEPS: &[Migration] = &[
    m0010_authority_read::MIGRATION,
    m0011_authority_write::MIGRATION,
    m0012_access_requests::MIGRATION,
    m0013_agent_access::MIGRATION,
    m0014_open_removals::MIGRATION,
    m0015_person_handles::MIGRATION,
    m0016_helper_since::MIGRATION,
    m0017_person_budget::MIGRATION,
    m0018_own_accounts::MIGRATION,
    m0019_routines::MIGRATION,
];
