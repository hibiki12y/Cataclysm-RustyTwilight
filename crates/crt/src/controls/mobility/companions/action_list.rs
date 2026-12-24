//! Every action of the list of animals and robots, in the order of BN's menus.
//! Git keeps the lines of both branches in this file.

use super::*;

pub(in crate::controls::mobility) const ACTIONS: &[&AnimalAction] = &[
    // One entry on each line.
    &robots::CARD,
    &robots::PAY,
    &pets::PUSH,
    &pets::LEAD,
    &pets::RENAME,
    &pets::BAG,
    &pets::ARMOR,
    &pets::PLAY,
    &pets::TRAIN,
    &pets::TIE,
    &pets::LEASH,
    &pets::MILK,
    &pets::SHEAR,
    &pets::SADDLE,
    &pets::MOUNT,
    &robots::BATTERY,
    &robots::RELOAD,
    &robots::UNLOAD,
    &pets::ORDERS,
    &robots::DEACTIVATE,
    &thrall::LOAD,
    &thrall::SLAUGHTER,
];
