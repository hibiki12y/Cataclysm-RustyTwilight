//! Every list that the shared list screen can show.
//! Git keeps the lines of both branches in this file.

use super::*;

pub(crate) const PANELS: &[&PanelDef] = &[
    // One entry on each line.
    &uses::PANEL,
    &console::PANEL,
    &vehicles::DEVICE_LIST,
    &messages::PANEL,
    &mobility::actions::PANEL,
    &zones::PANEL,
    &crate::view::butchery::PANEL,
];
