//! Every list that the shared list screen can show.
//! Git keeps the lines of both branches in this file.

use super::*;

pub(crate) const PANELS: &[&PanelDef] = &[
    // One entry on each line.
    &community::TALK,
    &community::orders::ORDERS,
    &community::orders::GEAR,
    &uses::PANEL,
    &unfinished::PANEL,
    &console::PANEL,
    &containers::CONTENTS,
    &containers::PUT_IN,
    &toolmods::PANEL,
    &vehicles::DEVICE_LIST,
    &vehicles::handling::PANEL,
    &turrets::PANEL,
    &messages::PANEL,
    &mobility::actions::PANEL,
    &zones::PANEL,
    &sleep::PANEL,
    &arrest::PANEL,
    &dormant::PANEL,
    &statistics::PANEL,
    &crate::view::memorial::PANEL,
    &body::PANEL,
    &transfer::PANEL,
    &look::PANEL,
    &crate::view::butchery::PANEL,
    &homestead::work::PANEL,
    &throws::PANEL,
    &extraction::PANEL,
    &powers::blood::PANEL,
    &diary::PANEL,
    &crate::safe_mode::PANEL,
    &pickup_rules::PANEL,
    &layers::PANEL,
    &minirose::PANEL,
    &translocator::PANEL,
    &crate::view::achievements::PANEL,
];
