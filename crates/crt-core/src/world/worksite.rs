//! Jobs on a neighbouring square. The rule of each one is a file below
//! `worksite/`, and [`super::work`] explains the entry.
//! Git keeps the lines of both branches here, so add nothing but rows and `mod`
//! lines.

pub(in crate::world) mod alien;
mod bars;
pub(in crate::world) mod dig;
mod examine;
mod forage;
mod hacking;
pub(in crate::world) mod interior;
mod ledge;
pub(in crate::world) mod locks;
mod logging;
pub(in crate::world) mod machines;
mod marloss;
mod payment;
pub(in crate::world) mod portal;
mod pry;
mod temple;

use super::work::Job;

/// One row per job, in the order of the menu.
#[rustfmt::skip]
pub(super) const JOBS: &[&Job] = &[
    // One row per line.
    &super::fishing::FISH,
    &super::fishing::SET_TRAP,
    &super::items::LIGHT,
    &super::items::FINGER,
    &super::settlement::cutting::HACKSAW,
    &super::settlement::cutting::BOLT_CUTTERS,
    &super::settlement::cutting::TORCH,
    &pry::PRY,
    &pry::NAILS,
    &locks::PICK,
    &locks::FINGERPICK,
    &locks::CRACK,
    &locks::DIAL,
    &forage::PICK,
    &forage::SEARCH,
    &forage::HICKORY_ROOT,
    &forage::DAHLIA,
    &forage::POPPY,
    &forage::TAP,
    &forage::VESSEL,
    &forage::VESSEL_TAKE,
    &forage::UNTAP,
    &forage::FERTILIZE,
    &logging::CHOP_TREE,
    &logging::CHOP_LOGS,
    &logging::CHOP_PLANKS,
    &super::vehicles::HOTWIRE,
    &temple::FSWITCH,
    &temple::PEDESTAL_TEMPLE,
    &temple::PEDESTAL_WYRM,
    &interior::PEEPHOLE,
    &interior::CURTAIN_PEEK,
    &interior::CURTAIN_TEAR,
    &interior::LIGHT_SWITCH,
    &interior::SIGN,
    &interior::OPEN_SAFE,
    &interior::TRANSFORM,
    &payment::ATM,
    &payment::VENDING,
    &payment::SLOT,
    &payment::GAS_PAY,
    &payment::GAS_PUMP,
    &alien::NERVES,
    &alien::SPORES,
    &bars::SLIP,
    &marloss::HARVEST,
    &ledge::LEAP,
    &ledge::CLIMB_DOWN,
    &ledge::CLIMB_UP,
    &ledge::PULL_UP,
    &dig::DIG_PIT,
    &dig::DIG_CHANNEL,
    &dig::FILL_PIT,
    &dig::COVER_PIT,
    &dig::UNCOVER_PIT,
    &dig::CLEAR_RUBBLE,
    &dig::PICKAXE,
    &dig::JACKHAMMER,
    &super::settlement::fluid::dispense::DRINK,
    &super::settlement::fluid::dispense::FILL,
    &super::settlement::fluid::dispense::CONNECT,
    &super::settlement::fluid::dispense::DISCONNECT,
    &super::settlement::fluid::fixtures::DRINK,
    &super::settlement::fluid::fixtures::FILL,
    &super::settlement::fluid::fixtures::ASSIGN,
    &super::settlement::fluid::fixtures::UNASSIGN,
    &super::settlement::fluid::sources::DRINK,
    &super::settlement::fluid::sources::FILL,
    &super::settlement::fluid::sources::POUR,
    &super::settlement::fluid::plumbing::ASSIGN,
    &super::settlement::fluid::plumbing::UNASSIGN,
    &machines::NANOFAB,
    &machines::NANOFORGE,
    &machines::VAT_START,
    &machines::VAT_CANCEL,
    &machines::VAT_TAKE,
    &machines::EGG_SACK,
    &machines::GENOME,
    &hacking::HACK,
    &hacking::SWIPE,
    &hacking::PRESS_MASK,
    &hacking::LOCK_DOORS,
    &interior::EXTINGUISH,
    &portal::CLOSE,
    &portal::SACRIFICE,
];
