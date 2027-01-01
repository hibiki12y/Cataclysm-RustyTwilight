//! What somebody wrote on a mount of a vehicle (BN `vpart_position::get_label`).
//! The text is a state of the frame, so it moves with the mount and goes when
//! its last part leaves.

use super::{
    systems::{Case, System},
    Vehicle, VehiclePart, World,
};
use crate::{mapgen::annotations::without_colors, world::gates, Point};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeSet;

/// At most this many characters are kept of a text from BN, which has no
/// limit.
const LENGTH: usize = 100;

pub(super) const LABEL: System = System {
    name: "label",
    wave: gates::B_VEHICLE_PARTS,
    check: Some(check),
    ..System::NONE
};

pub(super) const CUSTOM_NAME: System = System {
    name: "custom_name",
    wave: gates::B_VEHICLE_PARTS,
    check: Some(check_name),
    ..System::NONE
};

/// The text that CRT can keep, or `None` if nothing is left of it: without
/// colour tags and control characters, trimmed and cut.
pub(in crate::world) fn readable(text: &str) -> Option<String> {
    let plain: String = without_colors(text)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let cut: String = plain.trim().chars().take(LENGTH).collect();
    let cut = cut.trim_end();
    (!cut.is_empty()).then(|| cut.to_owned())
}

/// Removing a color tag can join two fragments into a second tag.
/// Player edits must already match the text accepted on the next load.
fn edited(text: &str) -> Option<String> {
    let mut value = readable(text)?;
    loop {
        let next = readable(&value)?;
        if value == next {
            return Some(value);
        }
        value = next;
    }
}

/// A part is leaving `v`. Its text stays with another part of the mount.
pub(super) fn keep(v: &mut Vehicle, leaving: &VehiclePart) {
    let Some(text) = &leaving.systems.label else {
        return;
    };
    if let Some(part) = v.parts.iter_mut().find(|p| p.offset == leaving.offset) {
        part.systems.label = Some(text.clone());
    }
}

impl Vehicle {
    /// The survivor's chosen name takes precedence over [`Self::saved_name`].
    pub fn custom_name(&self) -> Option<&str> {
        self.systems.custom_name.as_deref()
    }

    /// The name that the vehicle had in a save of BN. Anything can stand in
    /// that file, so read it with the limits of a name that a player types.
    pub fn saved_name(&self) -> Option<String> {
        edited(self.identity.as_ref()?.name.as_deref()?)
    }
}

impl World<'_> {
    /// Reading a vehicle does not authorize a change of someone else's labels.
    /// A remote control link does not put the survivor beside the vehicle.
    pub fn can_label_vehicle(&self, id: u32) -> bool {
        self.scenario_origin().is_some() && self.can_edit_vehicle(id)
    }

    /// The vehicle must be visible, in reach and ours to work on. Unlike a
    /// running inspection, changes to the fittings require a stopped vehicle.
    pub fn can_service_vehicle(&self, id: u32) -> bool {
        self.can_edit_vehicle(id)
            && !self.conjured_vehicle(id)
            && self
                .vehicle(id)
                .is_some_and(|v| self.lead_deck(v).speed == 0)
    }

    fn can_edit_vehicle(&self, id: u32) -> bool {
        self.in_wave(gates::B_VEHICLE_PARTS)
            && self.hp > 0
            && self.vehicle_claimant(id).is_none()
            && self.vehicle(id).is_some_and(|v| {
                v.zone == self.active_zone()
                    && v.folded_item.is_none()
                    && v.systems.racked.is_none()
                    && v.parts
                        .iter()
                        .filter_map(|p| v.position(p.offset))
                        .any(|at| {
                            self.player.x.abs_diff(at.x) <= 1
                                && self.player.y.abs_diff(at.y) <= 1
                                && self.can_see(at)
                                && !self.vehicle_wall(self.player, at)
                        })
            })
    }

    /// An empty vehicle name cancels the rename. Leave the imported identity
    /// intact so snapshot validation can still detect a changed source name.
    pub fn rename_vehicle(&mut self, id: u32, text: &str) -> Result<bool> {
        ensure!(self.can_label_vehicle(id), "cannot rename this vehicle");
        let Some(name) = edited(text) else {
            return Ok(false);
        };
        // All decks have the name of the lowest one.
        let base = self.vehicle(id).map_or(id, Vehicle::base);
        let vehicle = self.vehicle_mut(base);
        if vehicle.custom_name() == Some(&name) {
            return Ok(false);
        }
        vehicle.systems.custom_name = Some(name);
        Ok(true)
    }

    /// A label belongs to an entire mount. Clearing it removes any text
    /// held by a different part on the same frame, including imported text.
    pub fn relabel_vehicle_mount(&mut self, id: u32, part: usize, text: &str) -> Result<bool> {
        ensure!(self.can_label_vehicle(id), "cannot label this vehicle");
        let vehicle = self.vehicle_mut(id);
        let offset = vehicle.parts.get(part).context("missing mount")?.offset;
        let label = edited(text);
        let current = vehicle
            .parts
            .iter()
            .filter(|p| p.offset == offset)
            .find_map(|p| p.systems.label());
        if current == label.as_deref() {
            return Ok(false);
        }
        for p in vehicle.parts.iter_mut().filter(|p| p.offset == offset) {
            p.systems.label = None;
        }
        vehicle.parts[part].systems.label = label;
        Ok(true)
    }

    /// The label of the vehicle mount at `at`.
    pub fn vehicle_label(&self, at: Point) -> Option<&str> {
        let v = self.vehicle_at(at)?;
        v.parts
            .iter()
            .filter(|p| v.position(p.offset) == Some(at))
            .find_map(|p| p.systems.label.as_deref())
    }
}

/// Player names are separate from the immutable name of an imported vehicle.
fn check_name(case: &Case<'_, '_>) -> Result<()> {
    if let Some(name) = case.vehicle.custom_name() {
        ensure!(
            case.world.scenario_origin().is_some() && readable(name).as_deref() == Some(name),
            "invalid vehicle name"
        );
    }
    Ok(())
}

/// Only texts that the import could have kept, and one for each mount.
fn check(case: &Case<'_, '_>) -> Result<()> {
    let mut mounts = BTreeSet::new();
    for part in &case.vehicle.parts {
        let Some(text) = &part.systems.label else {
            continue;
        };
        ensure!(
            readable(text).as_deref() == Some(text.as_str()) && mounts.insert(part.offset),
            "an invalid vehicle label"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Texts that BN can hold but CRT cannot draw are cleaned, and cutting
    /// counts characters, not bytes. Cleaning twice changes nothing, which the
    /// check of a save relies on.
    #[test]
    fn a_label_is_made_readable() {
        assert_eq!(readable(""), None);
        assert_eq!(readable(" \n\t "), None);
        assert_eq!(readable("<color_red>gas</color>").as_deref(), Some("gas"));
        assert_eq!(readable(" a\nb ").as_deref(), Some("a b"));
        assert_eq!(edited("a<co</color>lor_red>b").as_deref(), Some("ab"));
        let long = "가".repeat(101);
        assert_eq!(readable(&long), Some("가".repeat(100)));
        let spaced = format!("{} b", "a".repeat(99));
        let cut = readable(&spaced).unwrap();
        assert_eq!(cut, "a".repeat(99));
        assert_eq!(readable(&cut), Some(cut.clone()));
    }

    /// Taking off the part that holds a text passes it to another part of the
    /// mount; with the last part it is gone. Call what the removal calls.
    #[test]
    fn a_label_leaves_with_the_last_part() {
        let mut v = Vehicle::new(1, "none", "", Point { x: 0, y: 0 }, crate::Direction::East);
        v.parts = ["roof", "frame"]
            .map(|id| VehiclePart::new(id, [0, 0], 1))
            .into();
        v.parts[0].systems.label = Some("door".into());
        let roof = v.parts.remove(0);
        keep(&mut v, &roof);
        assert_eq!(v.parts[0].systems.label(), Some("door"));
        let frame = v.parts.remove(0);
        keep(&mut v, &frame);
        assert!(v.parts.is_empty());
    }
}
