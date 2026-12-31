//! Jobs that a piece of furniture offers when it is examined.
//! [`crate::work`] explains the entry.
//! Git keeps the lines of both branches here, so add nothing but rows and `mod`
//! lines.

mod analyzer;
mod fuel;
mod tools;

use crate::work::Job;

/// One row per job, in the order of the menu.
#[rustfmt::skip]
pub(in crate::world) const JOBS: &[&Job] = &[
    // One row per line.
    &fuel::REFUEL,
    &fuel::UNLOAD,
    &tools::REPAIR,
    &tools::NOISE,
    &crate::world::exercise::jobs::TRAIN_FURNITURE,
    &analyzer::ANALYZE,
    &tools::CLOSED,
    &super::deployables::FOLD_FURNITURE,
    &super::deployables::FOLD_TENT,
    &crate::world::devices::smelter::SMELT_START,
    &crate::world::devices::smelter::SMELT_CHECK,
    &crate::world::devices::cvd::COAT,
    &crate::world::injuries::autodoc::SPLINT,
    &crate::world::injuries::autodoc::WOUNDS,
    &crate::world::injuries::autodoc::RADIATION,
    &crate::world::injuries::autodoc::BLOOD,
    &super::processing::furnaces::LIGHT,
    &super::processing::furnaces::COLLECT,
    &super::processing::furnaces::COMPACT,
    &super::processing::vats::POUR,
    &super::processing::vats::FERMENT,
    &super::processing::vats::CHECK,
    &super::processing::vats::DRAW,
    &super::processing::vats::DRINK,
    &super::processing::multicooker::START,
    &super::processing::multicooker::STOP,
    &super::processing::multicooker::TAKE,
    &super::processing::mill::INSPECT,
    &super::processing::mill::LOAD,
    &super::processing::mill::START,
    &super::processing::mill::UNLOAD,
    &super::processing::mill::BRAKE,
    &super::processing::smoker::INSPECT,
    &super::processing::smoker::LOAD,
    &super::processing::smoker::FUEL,
    &super::processing::smoker::START,
    &super::processing::smoker::UNLOAD,
    &super::processing::smoker::RAKE,
    &super::processing::smoker::QUENCH,
];
