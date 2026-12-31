//! Ramps: BN `check_ramp_low`, `check_ramp_high`, `done_ramp_low` and
//! `done_ramp_high` of `src/construction.cpp`, and the change of floor of
//! `avatar_action::move` onto a `RAMP_UP` or `RAMP_DOWN` square.
//!
//! Gated on `gates::ITEMS_CONSTRUCTION_LEVELS_RAMPS`. No new saved state: the
//! tiles of both floors persist like any other built tile.

use anyhow::{ensure, Context, Result};

use super::World;
use crate::{catalog::flags::TileFlags, overmap::Vertical, world::gates, Cell, Point};

/// The two ends of a ramp. A crossing needs both, side by side.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RampKind {
    /// `t_ramp_up_low` below `t_ramp_down_low`. The way down.
    Low,
    /// `t_ramp_up_high` below `t_ramp_down_high`. The way up.
    High,
}

impl RampKind {
    /// Map BN `pre_special` / `post_special`. The second value says that
    /// `pre_special` also asks `check_empty`.
    pub fn from_special(pre: Option<&str>, post: Option<&str>) -> Option<(Self, bool)> {
        match (pre?, post?) {
            ("check_ramp_low", "done_ramp_low") => Some((Self::Low, false)),
            ("check_empty_ramp_low", "done_ramp_low") => Some((Self::Low, true)),
            ("check_ramp_high", "done_ramp_high") => Some((Self::High, false)),
            ("check_empty_ramp_high", "done_ramp_high") => Some((Self::High, true)),
            _ => None,
        }
    }

    /// The terrain on the floor of the builder and on the floor above.
    pub fn terrains(self) -> (&'static str, &'static str) {
        match self {
            Self::Low => ("t_ramp_up_low", "t_ramp_down_low"),
            Self::High => ("t_ramp_up_high", "t_ramp_down_high"),
        }
    }
}

/// One built end of a ramp.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RampReport {
    pub kind: RampKind,
    pub at: Point,
    pub from_zone: String,
    pub to_zone: String,
}

/// BN reads the flag of the terrain or of the furniture.
pub(in crate::world) fn has_ramp(cell: Cell<'_>, dir: Vertical) -> bool {
    let flag = match dir {
        Vertical::Up => TileFlags::RAMP_UP,
        Vertical::Down => TileFlags::RAMP_DOWN,
    };
    cell.terrain.flag_bits.has(flag) || cell.furniture.is_some_and(|f| f.flag_bits.has(flag))
}

impl<'a> World<'a> {
    /// The floor above, where the top of a ramp goes.
    fn ramp_floor(&self) -> Result<String> {
        ensure!(
            self.level_coord()
                .and_then(|c| c.neighbor(Vertical::Up))
                .is_some(),
            "cannot build a ramp past the map height limit"
        );
        match self.floor_joined(self.active_zone(), Vertical::Up) {
            Some(zone) => Ok(zone),
            None => self.floor_to_raise(Vertical::Up, None),
        }
    }

    /// BN `check_ramp_low` and `check_ramp_high`, asked when a job starts.
    pub(super) fn ramp_ready(&self, p: Point, kind: RampKind) -> Result<()> {
        let to_zone = self.ramp_floor()?;
        if kind == RampKind::High {
            let above = self
                .zone_map(&to_zone)
                .context("build the high end next to a low end of a ramp")?;
            let beside = [(0, -1), (1, 0), (0, 1), (-1, 0)]
                .into_iter()
                .filter_map(|(dx, dy)| {
                    Some(Point {
                        x: p.x.checked_add_signed(dx)?,
                        y: p.y.checked_add_signed(dy)?,
                    })
                })
                .any(|at| {
                    above
                        .at(at)
                        .is_some_and(|cell| has_ramp(cell, Vertical::Down))
                });
            ensure!(beside, "build the high end next to a low end of a ramp");
        }
        if self.zone_map(&to_zone).is_none() {
            return Ok(());
        }
        self.keeps_stairs(p, &to_zone, kind.terrains().1)
    }

    /// BN `done_ramp_low` and `done_ramp_high`: the end of a ramp at `p` and
    /// its counterpart on the floor above. A refusal changes nothing.
    pub fn build_ramp(&mut self, p: Point, kind: RampKind) -> Result<RampReport> {
        ensure!(
            self.in_wave(gates::ITEMS_CONSTRUCTION_LEVELS_RAMPS),
            "ramp construction is not enabled"
        );
        self.ramp_ready(p, kind)?;
        let from_zone = self.active_zone().to_owned();
        let to_zone = self.ramp_floor()?;
        let furniture_above = match self.zone_map(&to_zone) {
            Some(above) => {
                above
                    .at(p)
                    .context("ramp square is outside the floor above")?
                    .furniture
            }
            None => None,
        };
        let (from, to) = kind.terrains();
        let data = self.map.catalog();
        let terrain = |id: &str| {
            data.terrain(id)
                .with_context(|| format!("unknown ramp terrain {id}"))
        };
        let from = Cell {
            terrain: terrain(from)?,
            furniture: self.map.at(p).context("work square")?.furniture,
        };
        let to = Cell {
            terrain: terrain(to)?,
            furniture: furniture_above,
        };
        ensure!(
            to.move_cost().is_some(),
            "impassable furniture blocks the landing"
        );
        let mut next = self.clone();
        if next.zone_map(&to_zone).is_none() {
            next.raise_floor(Vertical::Up, None, p)?;
        }
        next.edit_floor(&from_zone, p, from)?;
        next.edit_floor(&to_zone, p, to)?;
        next.refresh_senses();
        *self = next;
        Ok(RampReport {
            kind,
            at: p,
            from_zone,
            to_zone,
        })
    }

    /// Whether `cell` is a ramp that joins its floor to the one in `dir`.
    pub(crate) fn ramp_connects(&self, cell: Cell<'_>, dir: Vertical) -> bool {
        self.in_wave(gates::ITEMS_CONSTRUCTION_LEVELS_RAMPS) && has_ramp(cell, dir)
    }

    /// The visited floor right above or below this one, for a ramp. In a world
    /// that BN's rules lay out, the origins of the areas tell which one it is.
    pub(in crate::world) fn floor_joined(&self, zone: &str, dir: Vertical) -> Option<String> {
        if self.in_wave(gates::FURNITURE_ZONES) {
            self.floor_past_ledge(zone, dir)
        } else {
            self.floor_beside(zone, dir)
        }
    }

    /// The way that a step onto this square goes, up or down.
    pub(in crate::world) fn ramp_way(&self, cell: Cell<'_>) -> Option<Vertical> {
        [Vertical::Up, Vertical::Down]
            .into_iter()
            .find(|&dir| self.ramp_connects(cell, dir))
    }

    /// The floor that a step onto `target` leads to. `None` is a plain step.
    /// CRT makes no floor on a walk, so the floor must have been visited.
    pub(in crate::world) fn ramp_exit(&self, target: Point) -> Option<String> {
        self.ramp_leads(self.active_zone(), self.map.at(target)?)
    }

    /// The same for a square of any visited floor.
    pub(in crate::world) fn ramp_leads(&self, zone: &str, cell: Cell<'_>) -> Option<String> {
        self.floor_joined(zone, self.ramp_way(cell)?)
    }

    /// The squares that a route must not pass through, for a step onto one
    /// leaves the floor. The destination itself stays open.
    pub(in crate::world) fn ramps_in_the_way(&self, to: Point) -> Vec<Point> {
        let joined = self.in_wave(gates::ITEMS_CONSTRUCTION_LEVELS_RAMPS)
            && [Vertical::Up, Vertical::Down]
                .into_iter()
                .any(|dir| self.floor_joined(self.active_zone(), dir).is_some());
        if !joined {
            return Vec::new();
        }
        (0..self.map.height())
            .flat_map(|y| (0..self.map.width()).map(move |x| Point { x, y }))
            .filter(|&p| p != to && self.ramp_exit(p).is_some())
            .collect()
    }

    /// Walk or ride onto a ramp and arrive on the same square of `floor`.
    /// Returns the moves of the step, or `None` if blocked.
    pub(in crate::world) fn ramp_walk(&mut self, floor: &str, target: Point) -> Option<u32> {
        let base = if self.in_wave(gates::VEH_ACCESS_DOORS) {
            self.walk_cost(self.player, target)
        } else {
            self.map.step_cost(self.player, target, self.distance)
        }?;
        let diagonal = self.player.x != target.x && self.player.y != target.y;
        let moves = self.step_moves(target, base, diagonal);
        #[cfg(feature = "lua")]
        if !self.lua_try_move_player(self.player, target, true) {
            return None;
        }
        if self.is_riding() {
            self.transfer_mount_at(floor, None, target, Some((target, target)))
                .ok()?;
        } else {
            self.place_via_ramp(floor, target).ok()?;
        }
        Some(moves)
    }
}

#[cfg(test)]
#[path = "ramps/tests.rs"]
mod tests;
