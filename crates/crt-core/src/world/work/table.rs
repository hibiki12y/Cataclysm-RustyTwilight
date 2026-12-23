//! Jobs with an item, a body or the worker alone. [`super`] explains the entry.
//! Git keeps the lines of both branches here, so add nothing but rows.
//! A row can only name a constant that is visible from `world::work`. In a
//! private module, write `pub(in crate::world)` before the constant and before
//! each `mod` on the way to it.
use super::Job;

/// One row per job, in the order of the menu.
#[rustfmt::skip]
pub(super) const JOBS: &[&Job] = &[
    // One row per line.
    &super::super::items::modifications::sawing::BARREL,
    &super::super::items::modifications::sawing::STOCK,
];
