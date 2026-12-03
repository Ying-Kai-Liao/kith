//! Project pages lane. Versions 130-139, one file per step (`m0130_<what>.rs` holding a `pub(super) const MIGRATION`),
//! listed in `STEPS` below in version order, first step 130, no gaps (`migrations::check`).

use super::Migration;

mod m0130_pages;

pub(super) const STEPS: &[Migration] = &[m0130_pages::MIGRATION];
