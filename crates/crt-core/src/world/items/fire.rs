//! Physical fuel, ignition tools and water used at an adjacent work site.

pub(in crate::world) mod jobs;

use super::{has_flag, World};
use crate::{Direction, FieldKind::Fire, Point, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};

impl World<'_> {
    pub(super) fn nearby_fire(&self) -> bool {
        self.environment.is_some()
            && Direction::ALL
                .into_iter()
                .filter_map(|d| self.player.neighbor(d))
                .chain([self.player])
                .any(|p| self.can_access_items(p) && self.field_at(p, Fire) > 0)
    }

    /// Ignite one loose piece of firewood with an accessible, charged tool.
    /// Validate every input before consuming anything or advancing the clock.
    pub fn ignite_at(&mut self, p: Point) -> Result<()> {
        let cell = self.work_square(p)?;
        ensure!(
            self.environment.is_some()
                && self.field_at(p, Fire) == 0
                && self.can_access_items(p)
                && !has_flag(cell, "SWIMMABLE")
                && cell.terrain.id != "t_lava",
            "cannot light a fire here"
        );
        let fuel = self
            .instances()
            .find(|it| {
                it.position == Some(p)
                    && !self.holds_items(it.id)
                    && self
                        .item_definition(it.kind)
                        .is_some_and(|d| d.flags.contains("FIREWOOD"))
            })
            .context("place firewood on the selected square")?;
        let ignition = self
            .instances()
            .filter_map(|it| {
                if it.position.is_some_and(|q| !self.can_access_items(q)) {
                    return None;
                }
                let def = self.item_definition(it.kind)?;
                let moves = def.firestarter_moves?;
                let charges = def.charges_per_use.max(1);
                (it.id != fuel.id
                    && def.flags.contains("FIRESTARTER")
                    && !def.flags.contains("REQUIRES_TINDER")
                    && self.tool_charges(it.id)? >= charges)
                    .then_some((it.id, moves, charges))
            })
            .min_by_key(|&(id, time, _)| (time, id));
        let by_tool = ignition.is_some();
        let moves = if let Some((tool, moves, charges)) = ignition {
            self.spend_tool_charges(tool, charges);
            moves
        } else {
            let b = self
                .map
                .catalog()
                .bionic("bio_lighter")
                .filter(|b| {
                    self.has_bionic(&b.id) && self.bionic_power_j() >= u64::from(b.activation_j)
                })
                .context("missing charged firestarter")?;
            self.change_implant_power(-i64::from(b.activation_j));
            MOVES_PER_TURN
        };
        self.consume_material(fuel.id, 1);
        self.add_field(p, Fire, 1)?;
        if by_tool {
            self.fire_lit_by_tool();
        } else {
            self.fire_lit_by_bionic();
        }
        self.work(moves)
    }

    /// One serving reduces the fire by one intensity. Prefer raw water, and
    /// leave the vessel and the identity of any remaining contents intact.
    pub fn extinguish_at(&mut self, p: Point) -> Result<()> {
        let cell = self.work_square(p)?;
        ensure!(
            self.field_at(p, Fire) > 0 && cell.terrain.id != "t_lava" && self.can_access_items(p),
            "no accessible fire here"
        );
        let (_, id) = self
            .instances()
            .filter_map(|it| {
                if it.position.is_some_and(|q| !self.can_access_items(q)) {
                    return None;
                }
                let clean = match self.item_id(self.contents(it.id)?.kind) {
                    "water" => false,
                    "water_clean" => true,
                    _ => return None,
                };
                Some((clean, it.id))
            })
            .min()
            .context("need water to extinguish a fire")?;
        self.remove_liquid_portions(id, 1);
        self.reduce_fire(p);
        self.work(MOVES_PER_TURN)
    }
}
