//! Jobs on a neighbouring square. The rule of each one is a file below
//! `worksite/`, and [`super::work`] explains the entry.
//! Git keeps the lines of both branches here, so add nothing but rows and `mod`
//! lines.
use super::work::Job;

/// One row per job, in the order of the menu.
#[rustfmt::skip]
pub(super) const JOBS: &[&Job] = &[
    // One row per line.
];
