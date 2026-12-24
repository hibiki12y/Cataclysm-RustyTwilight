//! What somebody wrote on a mount of a vehicle (BN `vpart_position::get_label`).
//! The text is a state of the frame, so it moves with the mount and goes when
//! its last part leaves.

use super::{
    systems::{Case, System},
    Vehicle, VehiclePart, World,
};
use crate::{mapgen::annotations::without_colors, world::gates, Point};
use anyhow::{ensure, Result};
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

/// A part is leaving `v`. Its text stays with another part of the mount.
pub(super) fn keep(v: &mut Vehicle, leaving: &VehiclePart) {
    let Some(text) = &leaving.systems.label else {
        return;
    };
    if let Some(part) = v.parts.iter_mut().find(|p| p.offset == leaving.offset) {
        part.systems.label = Some(text.clone());
    }
}

impl World<'_> {
    /// The label of the vehicle mount at `at`.
    pub fn vehicle_label(&self, at: Point) -> Option<&str> {
        let v = self.vehicle_at(at)?;
        v.parts
            .iter()
            .filter(|p| v.position(p.offset) == Some(at))
            .find_map(|p| p.systems.label.as_deref())
    }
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
