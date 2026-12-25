//! Surface handling tools (`misc-surface-tools`, BN `src/iuse.cpp` &
//! `src/iuse_actor.cpp`): `MOP`, `inscribe`, `paint_stuff`, and `LADDER`.
//!
//! Labels and notes of items are BN's `item_label` and `item_note` variables.
//! Square graffiti and paint colours are stored in `SurfaceMarks` (omitted from
//! checkpoints when empty, `deny_unknown_fields`, deterministic `BTreeMap` only).
//! Gated strictly on `gates::MISC_SURFACE_TOOLS`.

use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::random::Random;
use crate::world::{gates, World};
use crate::{Point, UseAction, UseDenial, MOVES_PER_TURN};

const MOP_MOVES_PER_TILE: u32 = 150;
const MOP_SALT: u64 = 0x4d4f_505f_5355_5246;
const LADDER_MOVES: u32 = 5 * MOVES_PER_TURN;
const LADDER_FURN: &str = "f_ladder";
const LABEL_VAR: &str = "item_label";
const NOTE_VAR: &str = "item_note";
/// BN `TINT_COLOR_VAR_NAME`, the paint on an item.
const TINT_VAR: &str = "tint_color";
/// BN iuse_paint_stuff_do_paint for one square.
const PAINT_MOVES: u32 = 30;
const MAX_MARK_LEN: usize = 256;

/// Where BN's inscription of an item goes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Inscription {
    /// It takes the place of the name of the item.
    Label,
    Note,
}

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

    /// Change one square and forget it when nothing is left on it.
    fn change(&mut self, zone: &str, pos: Point, change: impl FnOnce(&mut TileMark)) {
        let rows = self.tiles.entry(zone.to_owned()).or_default();
        let key = tile_key(pos);
        let mut mark = rows.remove(&key).unwrap_or_default();
        change(&mut mark);
        if !mark.is_empty() {
            rows.insert(key, mark);
        }
        if rows.is_empty() {
            self.tiles.remove(zone);
        }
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

    /// Whether the use of a tool of BN asks for more than a row of the use
    /// menu. The client then calls the rule itself.
    pub(super) fn tool_listing(&self, id: u64, action: &UseAction) -> Option<Option<UseDenial>> {
        let needs_charge = match action.action.as_str() {
            "MOP" | "RADIO_MOD" | "RADIOCAR" | "RADIOCARON" => false,
            "inscribe" | "paint_stuff" => self.mark_charges(id) > 0,
            "RADIOCONTROL" => true,
            "LADDER" if self.settlement_enabled() => {
                return Some(self.is_riding().then_some(UseDenial::Mounted))
            }
            _ => return None,
        };
        let level = self.power(id).map_or(0, |(_, level)| level);
        Some((needs_charge && level == 0).then_some(UseDenial::NeedsCharges(1)))
    }

    /// Charges that one line of writing or one painted square takes.
    fn mark_charges(&self, id: u64) -> u32 {
        let Some(kind) = self.instance(id).map(|it| it.kind) else {
            return 0;
        };
        let per_use = self
            .item_definition(kind)
            .map_or(0, |def| def.charges_per_use);
        // BN spray cans pay by the square, not by `charges_per_use`.
        let painter = self.has_carried_tool_action(id, "paint_stuff");
        let holds =
            self.tool_capacity(id) > 0 || self.tool_cells(id).is_some_and(|c| !c.is_empty());
        per_use.max(u32::from(painter && holds))
    }

    /// A brush has no paint of its own: BN's holds solvent, which strips.
    pub fn paint_strips_only(&self, id: u64) -> bool {
        self.mark_charges(id) == 0
    }

    fn pay_mark(&mut self, id: u64) -> Result<()> {
        let charges = self.mark_charges(id);
        if charges > 0 {
            let (holder, level) = self.power(id).context("the tool has no charges")?;
            ensure!(
                level >= charges && self.drain(holder, charges),
                "the tool has no charges"
            );
        }
        Ok(())
    }

    fn mark_time(&mut self, moves: u32) -> Result<()> {
        if moves > 0 {
            self.work(self.elapsed_cost(moves))?;
        }
        Ok(())
    }

    /// Mop all liquid/spill fields in the 3x3 area around the survivor
    /// (BN `iuse::mop`). Spends `150` moves per cleared tile and returns the
    /// number of tiles mopped. A blind survivor hits one square in three.
    pub fn use_mop(&mut self, id: u64) -> Result<u32> {
        self.check_surface_wave()?;
        ensure!(
            self.has_carried_tool_action(id, "MOP"),
            "item cannot be used as a mop"
        );
        let blind = self.bile_blinded() || self.eyes_fail() || self.bionic_active("bio_blindfold");
        let seed = self.environment.as_ref().map_or(0, |e| e.seed);
        let mut rolls = Random(seed ^ self.elapsed_moves ^ id.rotate_left(32) ^ MOP_SALT);
        let mut mopped = 0_u32;
        let p = self.player;
        for y in p.y.saturating_sub(1)..=p.y.saturating_add(1).min(self.map.height() - 1) {
            for x in p.x.saturating_sub(1)..=p.x.saturating_add(1).min(self.map.width() - 1) {
                if (!blind || rolls.below(3) == 0) && self.mop_spills_at(Point { x, y }) {
                    mopped += 1;
                }
            }
        }
        self.mark_time(mopped * MOP_MOVES_PER_TILE)?;
        Ok(mopped)
    }

    /// BN `inscribe_actor::item_inscription`: a label or a note on a carried
    /// or reachable item. An empty text takes it off again.
    pub fn inscribe_item(
        &mut self,
        tool_id: u64,
        target_id: u64,
        what: Inscription,
        text: &str,
    ) -> Result<()> {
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
        let var = match what {
            Inscription::Label => LABEL_VAR,
            Inscription::Note => NOTE_VAR,
        };
        let trimmed = text.trim();
        if trimmed.is_empty() {
            ensure!(
                self.item_state(target_id)
                    .is_some_and(|s| s.vars.contains_key(var)),
                "inscription text cannot be empty"
            );
        } else {
            ensure!(valid_mark_text(trimmed), "invalid inscription text");
        }
        self.pay_mark(tool_id)?;
        self.update_item_state(target_id, |state| {
            if trimmed.is_empty() {
                state.vars.remove(var);
            } else {
                state.vars.insert(var.to_owned(), trimmed.to_owned());
            }
        })?;
        Ok(())
    }

    /// The label of `id`, or its note.
    pub fn item_inscription(&self, id: u64) -> Option<&str> {
        let state = self.item_state(id)?;
        state.label().or_else(|| state.note())
    }

    /// Write on an adjacent square or on the own one with a marker or a paint
    /// tool (BN `iuse::handle_ground_graffiti`). An empty text rubs the
    /// writing out. It takes 2 moves for each byte, 3 to rub one out.
    pub fn inscribe_tile(&mut self, tool_id: u64, at: Point, text: &str) -> Result<()> {
        self.check_surface_wave()?;
        self.check_adjacent_tile(at)?;
        ensure!(
            self.has_carried_tool_action(tool_id, "inscribe")
                || self.has_carried_tool_action(tool_id, "paint_stuff"),
            "item cannot be used to inscribe"
        );
        let trimmed = text.trim();
        let old = self.tile_mark(at).and_then(|mark| mark.text.as_ref());
        let moves = if trimmed.is_empty() {
            3 * old.context("there is nothing to rub out")?.len()
        } else {
            ensure!(
                valid_mark_text(trimmed),
                "inscription text must be bounded and free of control characters"
            );
            2 * trimmed.len()
        };
        self.pay_mark(tool_id)?;
        let zone = self.active_zone().to_owned();
        let text = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        self.items
            .surface_marks
            .change(&zone, at, |mark| mark.text = text);
        self.mark_time(u32::try_from(moves)?)
    }

    /// Paint an adjacent square with `color`. An empty colour is BN's paint
    /// solvent, which only a brush holds.
    pub fn paint_tile(&mut self, tool_id: u64, at: Point, color: &str) -> Result<()> {
        self.check_surface_wave()?;
        self.check_adjacent_tile(at)?;
        ensure!(
            self.has_carried_tool_action(tool_id, "paint_stuff"),
            "item cannot be used to paint"
        );
        let trimmed = color.trim();
        if self.paint_strips_only(tool_id) {
            ensure!(trimmed.is_empty(), "a brush has no paint");
            ensure!(
                self.tile_mark(at).is_some_and(|mark| mark.paint.is_some()),
                "there is no paint to remove"
            );
        } else {
            ensure!(
                valid_mark_text(trimmed),
                "paint color must be non-empty, bounded and free of control characters"
            );
        }
        self.pay_mark(tool_id)?;
        let zone = self.active_zone().to_owned();
        let paint = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        self.items
            .surface_marks
            .change(&zone, at, |mark| mark.paint = paint);
        self.mark_time(PAINT_MOVES)
    }

    /// The colour that an item is painted in.
    pub fn item_tint(&self, id: u64) -> Option<&str> {
        self.item_state(id)?.vars.get(TINT_VAR).map(String::as_str)
    }

    /// The items on `at` that paint sticks to (BN `item_painter::can_paint`):
    /// solid things that are no food.
    pub fn paintable_items(&self, at: Point) -> Vec<u64> {
        self.instances()
            .filter(|it| it.position == Some(at))
            .filter(|it| {
                self.item_definition(it.kind).is_some_and(|def| {
                    !def.liquid && def.kind != "COMESTIBLE" && !def.flags.contains("NO_PAINT")
                })
            })
            .map(|it| it.id)
            .collect()
    }

    /// Paint the items on an adjacent square, as BN's painting of items. Each
    /// unit takes the charges and 30 moves; an empty colour strips the paint.
    /// The paint stops where the charges end. Returns how many it changed.
    pub fn paint_items(&mut self, tool_id: u64, at: Point, color: &str) -> Result<usize> {
        self.check_surface_wave()?;
        self.check_adjacent_tile(at)?;
        ensure!(
            self.has_carried_tool_action(tool_id, "paint_stuff"),
            "item cannot be used to paint"
        );
        let color = color.trim();
        ensure!(
            color.is_empty() == self.paint_strips_only(tool_id),
            "this tool cannot do that"
        );
        ensure!(
            color.is_empty() || valid_mark_text(color),
            "invalid paint color"
        );
        let mut next = self.clone();
        let mut changed = 0;
        for id in next.paintable_items(at) {
            if next.item_tint(id) == Some(color).filter(|c| !c.is_empty())
                || color.is_empty() && next.item_tint(id).is_none()
            {
                continue;
            }
            let units = next.instance(id).map_or(1, |it| it.count);
            let mut paid = next.clone();
            if (0..units).any(|_| paid.pay_mark(tool_id).is_err()) {
                break;
            }
            paid.update_item_state(id, |state| {
                if color.is_empty() {
                    state.vars.remove(TINT_VAR);
                } else {
                    state.vars.insert(TINT_VAR.to_owned(), color.to_owned());
                }
            })?;
            next = paid;
            changed += usize::from(units);
        }
        ensure!(changed > 0, "there is nothing to paint");
        let moves = u32::try_from(changed)?
            .checked_mul(PAINT_MOVES)
            .context("too many painted items")?;
        next.mark_time(moves)?;
        *self = next;
        Ok(changed)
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
        ensure!(!self.is_riding(), "you cannot do that while mounted");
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
            cell.furniture.is_none() && self.free_square(at),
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
        self.edit_site(at, next_cell);
        self.dismiss_item(tool_id);
        self.mark_time(LADDER_MOVES)?;
        Ok(())
    }
}
