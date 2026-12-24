//! Every device of a vehicle that has a row in the list of devices.
//! Git keeps the lines of both branches in this file.

use super::*;

pub(super) const DEVICES: &[&Device] = &[
    // One entry on each line.
    &noise::HORN,
    &noise::STEREO,
    &noise::CHIMES,
    &generators::SWITCH,
    &generators::FUEL,
    &security::SECURITY,
    &doors::DOOR_MOTORS,
    &CRUISE,
    &AUTOPILOT,
    &REMOTE,
];
