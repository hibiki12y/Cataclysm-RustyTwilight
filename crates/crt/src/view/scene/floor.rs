//! Vertical LOOK uses the exact openings already shown in the survivor's
//! scene. No tile outside those openings can supply live objects or terrain.
use std::collections::BTreeMap;

use super::{Cell, Contents, Scene, Seen};

impl Scene {
    /// Return the floor under the cursor. Keep the survivor's absolute
    /// position as the camera origin, even when the avatar isn't drawn.
    pub(in crate::view) fn look_floor(&self, seen: &Seen, dz: i8) -> Option<Self> {
        let mut window = self.window?;
        let floor = self.floor.checked_add(dz)?;
        window.look_dz = dz;
        let mut cells = BTreeMap::new();
        seen.world().remembered_plane(floor, |pos, glyph| {
            if let Some(at) = window.project(pos) {
                cells.insert((at.y, at.x), Cell::Memory { at, glyph });
            }
        });
        let mut bodies = Vec::new();
        let mut npcs = Vec::new();
        let mut monsters = Vec::new();
        for tile in self
            .below
            .iter()
            .filter(|tile| -i16::from(tile.depth) == i16::from(dz))
        {
            let at = tile.at;
            cells.insert(
                (at.y, at.x),
                Cell::Shown {
                    at,
                    terrain: tile.terrain,
                    furniture: tile.furniture,
                    contents: Some(Contents {
                        vehicle: tile.vehicle.clone(),
                        item: tile.item,
                        more_items: tile.more_items,
                        ..Default::default()
                    }),
                    dim: false,
                },
            );
            bodies.extend(tile.body);
            npcs.extend(tile.npc.clone());
            monsters.extend(tile.monster);
        }
        let marks = self
            .marks
            .last()
            .filter(|mark| Some(mark.at) == self.focus)
            .copied()
            .into_iter()
            .collect();
        Some(Self {
            zone: self.zone.clone(),
            floor,
            width: self.width,
            height: self.height,
            window: Some(window),
            ids: self.ids.clone(),
            looks: self.looks.clone(),
            cells: cells.into_values().collect(),
            bodies,
            npcs,
            below: Vec::new(),
            monsters,
            player: self.player.clone(),
            marks,
            guided: 0,
            focus: self.focus,
            flashes: None,
        })
    }
}
