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
    &pump::PUMP,
    &security::SECURITY,
    &doors::DOOR_MOTORS,
    &CRUISE,
    &CRUISE_SPEED,
    &BRAKE_HOLD,
    &engines::ENGINES,
    &AUTOPILOT,
    &REMOTE,
    &fittings::COMFORT,
    &fittings::FARMING,
    &fittings::BIKE_RACK,
    &fittings::HARNESS,
    &fittings::CARRIER,
    &fittings::CREW,
    &fittings::BELT,
    &fittings::GLOW_PLUG,
    &fittings::IMMOBILISER,
    &fittings::DIESEL_PUMP,
    &fittings::AIR_FILTER,
    &fittings::FUEL_FILTER,
    &fittings::FUEL_PUMP,
    &fittings::WATER_PUMP,
    &fittings::STARTER,
    &lamps::HEADLIGHT,
];
