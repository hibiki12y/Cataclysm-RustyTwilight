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
    &crate::world::chores::farm::FARM,
    &crate::world::chores::build::BUILD,
    &crate::world::chores::gather::BUTCHER,
    &crate::world::chores::gather::DISSECT,
    &crate::world::chores::gather::MINE,
    &crate::world::chores::gather::TREES,
    &crate::world::chores::gather::PLANKS,
    &crate::world::chores::gather::FISH,
    &crate::world::lifecycle::thralls::BIND,
    &crate::world::lifecycle::butchery::QUICK,
    &crate::world::lifecycle::butchery::FULL,
    &crate::world::lifecycle::butchery::DRESS,
    &crate::world::lifecycle::butchery::SKIN,
    &crate::world::lifecycle::butchery::QUARTER,
    &crate::world::lifecycle::butchery::DISMEMBER,
    &crate::world::lifecycle::dissection::DISSECT,
    &crate::world::lifecycle::dissection::BLEED,
    &super::super::injuries::remedies::CAUTERIZE_AT,
    &super::super::items::modifications::sawing::BARREL,
    &super::super::items::modifications::sawing::STOCK,
    &crate::world::items::CUT_UP,
    &crate::world::items::CUT_UP_ALL,
    &crate::world::hygiene::WASH,
    &crate::world::hygiene::CLEAN,
    &crate::world::hygiene::SHAVE,
    &crate::world::hygiene::HAIRCUT,
    &crate::world::devices::OPEN_CORRUPTED,
    &super::burrow::BURROW,
    &super::burrow::CHURN,
    &super::communion::TREE_COMMUNION,
    &super::devices::HAND_CRANK,
    &super::devices::SCAN_BOOK,
    &crate::world::settlement::fluid::plumbing::LINK,
    &crate::world::recreation::jobs::PLAY_GAME,
    &crate::world::recreation::jobs::PORTABLE_GAME,
    &crate::world::recreation::jobs::MEDITATE,
    &crate::world::exercise::jobs::TRAIN_ITEM,
    &crate::world::vehicles::mend::MEND_FAULT,
];
