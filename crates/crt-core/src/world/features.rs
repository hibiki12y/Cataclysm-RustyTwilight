//! What whole subsystems of a game remember. A subsystem implements
//! [`Subsystem`](subsystem::Subsystem) beside its own rules and adds one line
//! at the end of the table below. The world, its save, its restore and its
//! clock then need no further code. An unused subsystem is not written, so a
//! game without any of this state saves as it did before the table existed.
//!
//! Branches that each add a line merge without a conflict, because Git keeps
//! the lines of both. So keep an entry on one line, its `cfg` included, name
//! the type by its path from `super::`, and put all other code in
//! `subsystem.rs`. The macro writes the `serde` attributes. The order of the
//! lines is the order of the steps in time and of the fields in a save. A
//! released line never moves.

#[macro_use]
pub(super) mod subsystem;
#[cfg(test)]
mod tests;

subsystems! {
    breeding: super::lifecycle::Breeding,
    #[cfg(test)] bell: tests::Bell,
    #[cfg(test)] tally: tests::Tally,
    work: super::work::engine::Record,
    tools: super::items::active::Tools,
    terminals: super::console::Terminals,
    fish_traps: super::fishing::Traps,
    heals: super::mood::Heals,
    statistics: super::statistics::Statistics,
    broken_weapon: super::items::Breakage,
    haul: super::items::Haul,
    diet: super::consumption::history::History,
    last_dream: super::dreams::LastDream,
    smoke: super::consumption::Smoke,
    translocators: super::translocation::Translocators,
    recreation: super::recreation::Recreation,
    devices: super::devices::Devices,
    perks: super::perks::Perks,
    pickup_rules: super::items::auto_pickup::Rules,
    addictions: super::addiction::Addictions,
    processing: super::settlement::processing::Processing,
    mill_smoker: super::settlement::processing::mill::Timers,
    signs: super::worksite::interior::Signs,
    vats: super::settlement::processing::vats::Vats,
    atlas: super::atlas::Atlas,
    cookers: super::settlement::processing::multicooker::Cookers,
    fluid_fixtures: super::settlement::fluid::fixtures::Fixtures,
    conjured: super::magic::Conjured,
    cloning_vats: super::worksite::machines::Vats,
    ownership: super::ownership::Ownership,
    control: super::community::Control,
    grip: super::settlement::drag::Grip,
    settings: super::settings::Settings,
    victory: super::worksite::portal::Victory,
    pocket_dims: super::pocket_dim::PocketDimensions,
    book_chapters: super::items::BookChapters,
    debug_mode: super::debug_tools::DebugMode,
}
