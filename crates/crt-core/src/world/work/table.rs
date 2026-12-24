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
    &crate::world::chores::sorting::SORT,
    &crate::world::chores::tidy::TIDY,
    &crate::world::lifecycle::butchery::QUICK,
    &crate::world::lifecycle::butchery::FULL,
    &crate::world::lifecycle::butchery::DRESS,
    &crate::world::lifecycle::butchery::SKIN,
    &crate::world::lifecycle::butchery::QUARTER,
    &crate::world::lifecycle::butchery::DISMEMBER,
    &super::super::injuries::remedies::CAUTERIZE_AT,
    &super::super::items::modifications::sawing::BARREL,
    &super::super::items::modifications::sawing::STOCK,
    &crate::world::items::CUT_UP,
    &crate::world::items::CUT_UP_ALL,
    &super::burrow::BURROW,
    &super::burrow::CHURN,
    &super::communion::TREE_COMMUNION,
    &super::devices::HAND_CRANK,
    &super::devices::SCAN_BOOK,
];
