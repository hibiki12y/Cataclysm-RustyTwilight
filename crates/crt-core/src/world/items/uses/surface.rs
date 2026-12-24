//! Surface handling tools (`misc-surface-tools`, BN `src/iuse.cpp` &
//! `src/iuse_actor.cpp`): `MOP`, `inscribe`, `paint_stuff`, and `LADDER`.
//!
//! Item inscriptions reuse `NativeItemState::vars["description"]` (`B22:carrier`).
//! Square graffiti and paint colours are stored in `SurfaceMarks` (omitted from
//! checkpoints when empty, `deny_unknown_fields`, deterministic `BTreeMap` only).
//! Gated strictly on `gates::MISC_SURFACE_TOOLS`.

use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::world::World;
use crate::{gates, Point, MOVES_PER_TURN};

const MOP_MOVES_PER_TILE: u32 = 150;
const LADDER_MOVES: u32 = 5 * MOVES_PER_TURN;
const LADDER_FURN: &str = "f_ladder";
const INSCRIPTION_VAR: &str = "description";
const MAX_MARK_LEN: usize = 256;

fn valid_mark_text(text: &str) -> bool {
    !text.is_empty() && text.len() <= MAX_MARK_LEN && !text.chars().any(char::is_control)
}

fn tile_key(pos: Point) -> String {
    format!("{},{}", pos.x, pos.y)
}

fn valid_tile_key(key: &str) -> bool {
    let Some((x, y)) = key.split_once(',') else {
        return false;
    };
    !x.is_empty() && !y.is_empty() && x.parse::<u16>().is_ok() && y.parse::<u16>().is_ok()
}

/// Graffiti text and/or paint colour recorded on one map square.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct TileMark {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paint: Option<String>,
}

impl TileMark {
    pub fn is_empty(&self) -> bool {
        self.text.is_none() && self.paint.is_none()
    }
}

/// Per-zone saved square graffiti and paint colour records.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(in crate::world) struct SurfaceMarks {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    tiles: BTreeMap<String, BTreeMap<String, TileMark>>,
}

impl SurfaceMarks {
    pub(in crate::world) fn is_empty(&self) -> bool {
        self.tiles.values().all(BTreeMap::is_empty)
    }

    pub(in crate::world) fn validate(&self) -> Result<()> {
        for (zone, rows) in &self.tiles {
            ensure!(
                !zone.trim().is_empty() && !rows.is_empty(),
                "invalid surface zone"
            );
            for (key, mark) in rows {
                ensure!(
                    valid_tile_key(key)
                        && !mark.is_empty()
                        && mark.text.as_deref().map_or(true, valid_mark_text)
                        && mark.paint.as_deref().map_or(true, valid_mark_text),
                    "invalid surface mark record"
                );
            }
        }
        Ok(())
    }

    fn get(&self, zone: &str, pos: Point) -> Option<&TileMark> {
        self.tiles.get(zone)?.get(&tile_key(pos))
    }

    fn entry_mut(&mut self, zone: &str, pos: Point) -> &mut TileMark {
        self.tiles
            .entry(zone.to_owned())
            .or_default()
            .entry(tile_key(pos))
            .or_default()
    }
}

impl World<'_> {
    pub(in crate::world) fn surface_marks_snapshot(&self) -> Option<SurfaceMarks> {
        self.in_wave(gates::MISC_SURFACE_TOOLS)
            .then_some(&self.items.surface_marks)
            .filter(|marks| !marks.is_empty())
            .cloned()
    }

    pub(in crate::world) fn restore_surface_marks(
        &mut self,
        saved: Option<&SurfaceMarks>,
    ) -> Result<()> {
        let Some(marks) = saved else {
            self.items.surface_marks = SurfaceMarks::default();
            return Ok(());
        };
        ensure!(
            self.in_wave(gates::MISC_SURFACE_TOOLS),
            "surface marks require wave rules"
        );
        marks.validate()?;
        self.items.surface_marks = marks.clone();
        Ok(())
    }

    fn check_surface_wave(&self) -> Result<()> {
        ensure!(
            self.in_wave(gates::MISC_SURFACE_TOOLS),
            "surface tool rules are not active in this world"
        );
        Ok(())
    }

    fn check_adjacent_tile(&self, at: Point) -> Result<()> {
        let dx = self.player.x.abs_diff(at.x);
        let dy = self.player.y.abs_diff(at.y);
        ensure!(dx.max(dy) <= 1, "target square is out of reach");
        ensure!(self.map.at(at).is_some(), "target square is off the map");
        Ok(())
    }

    fn has_carried_tool_action(&self, id: u64, action: &str) -> bool {
        let Some(it) = self.instance(id).filter(|it| it.position.is_none()) else {
            return false;
        };
        self.item_definition(it.kind).is_some_and(|def| {
            def.use_actions.contains(action) || def.uses.values().any(|u| u.action == action)
        })
    }

    /// Mop all liquid/spill fields in the 3x3 area around the survivor
    /// (BN `iuse::mop`). Spends `150` moves per cleared tile and returns the
    /// number of tiles mopped.
    pub fn use_mop(&mut self, id: u64) -> Result<u32> {
        self.check_surface_wave()?;
        ensure!(
            self.has_carried_tool_action(id, "MOP"),
            "item cannot be used as a mop"
        );
        let mut mopped = 0_u32;
        let p = self.player;
        for y in p.y.saturating_sub(1)..=p.y.saturating_add(1).min(self.map.height() - 1) {
            for x in p.x.saturating_sub(1)..=p.x.saturating_add(1).min(self.map.width() - 1) {
                if self.mop_spills_at(Point { x, y }) {
                    mopped += 1;
                }
            }
        }
        if mopped > 0 {
            self.advance_time(mopped * MOP_MOVES_PER_TILE)?;
        }
        Ok(mopped)
    }

    /// Inscribe text onto a carried or accessible item using `tool_id`.
    /// Stored in `NativeItemState::vars["description"]` (`B22:carrier`).
    pub fn inscribe_item(&mut self, tool_id: u64, target_id: u64, text: &str) -> Result<()> {
        self.check_surface_wave()?;
        ensure!(tool_id != target_id, "cannot inscribe a tool onto itself");
        ensure!(
            self.has_carried_tool_action(tool_id, "inscribe"),
            "item cannot be used to inscribe"
        );
        let target = self.instance(target_id).context("target item not found")?;
        ensure!(
            target
                .position
                .map_or(true, |pos| self.can_access_items(pos)),
            "target item is out of reach"
        );
        let trimmed = text.trim();
        ensure!(!trimmed.is_empty(), "inscription text cannot be empty");
        self.update_item_state(target_id, |state| {
            state
                .vars
                .insert(INSCRIPTION_VAR.to_owned(), trimmed.to_owned());
        })?;
        Ok(())
    }

    /// Read the inscription stored on `id`, if any.
    pub fn item_inscription(&self, id: u64) -> Option<&str> {
        self.item_state(id)?
            .vars
            .get(INSCRIPTION_VAR)
            .map(String::as_str)
    }

    /// Write graffiti/inscription text onto an adjacent square.
    pub fn inscribe_tile(&mut self, tool_id: u64, at: Point, text: &str) -> Result<()> {
        self.check_surface_wave()?;
        self.check_adjacent_tile(at)?;
        ensure!(
            self.has_carried_tool_action(tool_id, "inscribe"),
            "item cannot be used to inscribe"
        );
        let trimmed = text.trim();
        ensure!(
            valid_mark_text(trimmed),
            "inscription text must be non-empty, bounded and free of control characters"
        );
        let zone = self.active_zone().to_owned();
        self.items.surface_marks.entry_mut(&zone, at).text = Some(trimmed.to_owned());
        Ok(())
    }

    /// Paint an adjacent square with `color`.
    pub fn paint_tile(&mut self, tool_id: u64, at: Point, color: &str) -> Result<()> {
        self.check_surface_wave()?;
        self.check_adjacent_tile(at)?;
        ensure!(
            self.has_carried_tool_action(tool_id, "paint_stuff"),
            "item cannot be used to paint"
        );
        let trimmed = color.trim();
        ensure!(
            valid_mark_text(trimmed),
            "paint color must be non-empty, bounded and free of control characters"
        );
        let zone = self.active_zone().to_owned();
        self.items.surface_marks.entry_mut(&zone, at).paint = Some(trimmed.to_owned());
        Ok(())
    }

    /// Read any saved inscription/paint mark on `at`.
    pub fn tile_mark(&self, at: Point) -> Option<&TileMark> {
        self.items.surface_marks.get(self.active_zone(), at)
    }

    /// Place a ladder (`f_ladder`) on an empty adjacent square (BN `iuse::ladder`).
    /// Consumes the ladder item and spends 5 seconds.
    pub fn place_ladder(&mut self, tool_id: u64, at: Point) -> Result<()> {
        self.check_surface_wave()?;
        self.check_adjacent_tile(at)?;
        ensure!(
            self.settlement_enabled(),
            "placing a ladder requires settlement rules"
        );
        let tool = self.instance(tool_id).context("ladder item not found")?;
        ensure!(
            tool.position.map_or(true, |p| self.can_access_items(p)),
            "ladder item is out of reach"
        );
        ensure!(
            self.item_definition(tool.kind)
                .is_some_and(|def| def.use_actions.contains("LADDER")),
            "item cannot be placed as a ladder"
        );
        let cell = self.map.at(at).context("target square is off the map")?;
        ensure!(
            cell.furniture.is_none() && cell.terrain.cost > 0,
            "cannot place ladder on an occupied or impassable square"
        );
        let ladder = self
            .map
            .catalog()
            .furniture(LADDER_FURN)
            .context("missing f_ladder definition")?;
        let next_cell = crate::Cell {
            furniture: Some(ladder),
            ..cell
        };
        self.set_site_tile(at, next_cell);
        self.dismiss_item(tool_id);
        self.advance_time(LADDER_MOVES)?;
        Ok(())
    }
}
