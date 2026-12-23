//! BN's pet and friendly-monster menus both call monexamine::push.
//! It pays for the attempt and asks the animal to take one ordinary step.
use super::{Monster, World};
use crate::{world::items::has_flag, Cell, Direction, Outcome, Point};
use anyhow::{ensure, Context, Result};

const PUSH: u32 = 30;

impl Monster<'_> {
    /// monster::calc_movecost uses the two endpoints even for a diagonal.
    /// A push always increases the lead distance, so it earns no catch-up bonus.
    fn push_cost(&self, from: Cell<'_>, to: Cell<'_>) -> Option<u32> {
        let flag = |id| self.has_monster_flag(id);
        if flag("FLIES") || flag("DIGS") && to.terrain.diggable {
            return Some(100);
        }
        let swims = flag("SWIMS");
        let submerges = (flag("NO_BREATHE") || flag("AQUATIC")) && !flag("ELECTRONIC");
        let price = |c| {
            if swims && has_flag(c, "SWIMMABLE") {
                Some(25)
            } else if submerges && has_flag(c, "SWIMMABLE") {
                Some(250)
            } else if !swims && !submerges && flag("CLIMBS") && has_flag(c, "CLIMBABLE") {
                Some(150)
            } else {
                Some(50 * u32::from(c.move_cost()?))
            }
        };
        Some((price(from)? + price(to)?) / if swims { 1 } else { 2 })
    }
}

impl World<'_> {
    pub fn enable_native_pet_push(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.native_mounted_combat_enabled()
                && self.native_pet_orders_enabled()
                && !self.pet_push,
            "pushing requires a new native campaign with pet orders and mounted combat"
        );
        self.pet_push = true;
        Ok(())
    }

    pub fn native_pet_push_enabled(&self) -> bool {
        self.pet_push
    }

    /// The menu checks only the adjacent animal. A wall or another creature
    /// behind it can block the step after the survivor has paid for the push.
    pub fn can_push_pet(&self, dir: Direction) -> bool {
        self.pet_push && self.order_target(dir).is_some()
    }

    fn push_destination(&self, m: &Monster<'_>, dir: Direction) -> Option<(Point, u32)> {
        let to = m.position.neighbor(dir)?;
        let cell = self.map.at(to)?;
        let stationary = m.has_monster_flag("STATIONARY");
        if stationary || !self.free_square(to) || !self.stands_on(m, to, true) {
            return None;
        }
        let cost = m.push_cost(self.map.at(m.position)?, cell)?;
        (cost > 0).then_some((to, cost))
    }

    /// The terrain, field and trap tests of BN's `monster::will_move_to` for a
    /// free square. `calm` is false for a creature that attacks, which does
    /// not mind sharp ground.
    pub(in crate::world) fn stands_on(&self, m: &Monster<'_>, to: Point, calm: bool) -> bool {
        let (Some(cell), Some(def)) = (self.map.at(to), m.definition) else {
            return false;
        };
        let flag = |id| m.has_monster_flag(id);
        let tile = |id| has_flag(cell, id);
        let fly = flag("FLIES");
        let tiny = def.combat.size_penalty == 30;
        let complex = flag("PATH_AVOID_DANGER_2");
        let simple = complex || flag("PATH_AVOID_DANGER_1");
        !(!def.allows_water_depth(cell)
            || flag("DIGS") && !cell.terrain.diggable && !tile("BURROWABLE")
            || flag("SUNDEATH") && self.map.outdoors(to) && self.ambient_light() >= 40
            || def.combat.size_penalty < 0 && cell.terrain.flags.contains("SMALL_PASSAGE")
            || (simple || flag("PATH_AVOID_FIRE")) && cell.terrain.id == "t_lava"
            || (simple || flag("PATH_AVOID_FALL"))
                && !fly
                && (tile("NO_FLOOR")
                    || !tiny
                        && !flag("CLIMBS")
                        && matches!(
                            cell.terrain.id.as_str(),
                            "t_pit" | "t_pit_spiked" | "t_pit_glass"
                        ))
            || simple && calm && !fly && !tiny && tile("SHARP")
            || complex
                && flag("SEES")
                && !tile("NO_FLOOR")
                && self.unsafe_stair_trap(self.active_zone(), &self.map, to)
            || self.hazard_fields_enabled() && self.avoids_field(m, to))
    }

    /// Return true when the pet entered the square, even if the landing
    /// triggered a trap. An unavailable menu command costs nothing.
    pub fn push_pet(&mut self, dir: Direction) -> Result<bool> {
        ensure!(self.pet_push, "pet pushing is not enabled");
        let index = self
            .order_target(dir)
            .context("no adjacent companion to push")?;
        let step = self.push_destination(&self.zombies[index], dir);
        let load = self.load();
        let elapsed = crate::world::movement::elapsed_at_speed(PUSH, self.speed_with_load(load));
        self.clear_action_feedback();
        self.reset_aim();
        if let Some((to, cost)) = step {
            let pet = &mut self.zombies[index];
            let slot = pet.spawn_index;
            pet.charge_moves(cost);
            pet.position = to;
            self.invalidate_visibility();
            self.on_monster_trap(index, self.elapsed_moves);
            if let Ok(i) = self.zombies.binary_search_by_key(&slot, |m| m.spawn_index) {
                self.check_leash_range(i);
            }
        }
        self.advance_clock(Outcome::Waited, PUSH, elapsed, load);
        Ok(step.is_some())
    }
}
