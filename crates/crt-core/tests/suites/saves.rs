//! Saves and data packages: snapshots, migration, import and export of BN characters, mods and validation.
//! The import of whole BN worlds has an executable of its own, tests/bn_world.rs.
//! One entry per file of tests/, in alphabetical order.

#[path = "../bn_save.rs"]
mod bn_save;
#[path = "../determinism_parallel.rs"]
mod determinism_parallel;
#[path = "../migration.rs"]
mod migration;
#[path = "../modded_rows.rs"]
mod modded_rows;
#[path = "../mods.rs"]
mod mods;
#[path = "../snapshot.rs"]
mod snapshot;
#[path = "../ultra_long_play.rs"]
mod ultra_long_play;
#[path = "../validation.rs"]
mod validation;
