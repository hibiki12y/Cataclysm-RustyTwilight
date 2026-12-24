//! The switches, stains and labels that BN saves on the parts of a vehicle
//! (`savegame_json.cpp`, `vehicle_part::serialize` and `vehicle::serialize`).
//! No value here can refuse a save: BN writes all of them.

use crate::{
    vehicles::{PartDefinition, VehicleCatalog, VehiclePart},
    world::vehicles::{arrive, readable},
};
use serde::Deserialize;

/// One entry of BN `labels`, at mount coordinates.
#[derive(Deserialize)]
pub(super) struct Label {
    x: i32,
    y: i32,
    #[serde(default)]
    z: i32,
    #[serde(default)]
    text: String,
}

/// Take over the switches and stains of one part. `true` if the part is a
/// device that BN had on and CRT leaves off.
pub(super) fn read(
    part: &mut VehiclePart,
    def: &PartDefinition,
    enabled: bool,
    open: bool,
    blood: i64,
) -> bool {
    // BN writes `open` for every part. It means something only on these.
    if open && def.flags.contains("OPENABLE") {
        part.systems.set_open(true);
    }
    part.systems.blood = blood.clamp(0, i64::from(i32::MAX)) as u32;
    // `enabled` is also true on many parts where it means nothing.
    enabled && !arrive(part, def)
}

/// Put each label on its mount, on the frame if there is one. BN keeps the
/// first of two labels of a mount and stores empty ones. `true` if a text has
/// no part to stay on.
pub(super) fn attach(
    parts: &mut [VehiclePart],
    labels: Vec<Label>,
    [px, py]: [i16; 2],
    data: &VehicleCatalog,
) -> bool {
    let mut seen = std::collections::BTreeSet::new();
    let mut lost = false;
    for label in labels {
        if !seen.insert((label.x, label.y, label.z)) {
            continue;
        }
        let Some(text) = readable(&label.text) else {
            continue;
        };
        let offset = label
            .x
            .checked_sub(i32::from(px))
            .zip(label.y.checked_sub(i32::from(py)))
            .and_then(|(x, y)| Some([i16::try_from(x).ok()?, i16::try_from(y).ok()?]))
            .filter(|_| label.z == 0);
        let structure = |p: &VehiclePart| data.parts()[&p.part].location == "structure";
        let on = |p: &VehiclePart| Some(p.offset) == offset;
        let at = parts
            .iter()
            .position(|p| on(p) && structure(p))
            .or_else(|| parts.iter().position(on));
        match at {
            Some(at) => parts[at].systems.label = Some(text),
            None => lost = true,
        }
    }
    lost
}
