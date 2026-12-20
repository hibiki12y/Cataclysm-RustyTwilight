//! BN's pet and friendly-monster menus both call monexamine::push.
//! It pays for the attempt and asks the animal to take one ordinary step.
use super::{Monster, World, MOVES_PER_TURN};
use crate::{world::items::has_flag, Cell, Direction, Outcome, Point};
use anyhow::{ensure, Context, Result};

const PUSH: u32 = 30;
const SCALE: u64 = MOVES_PER_TURN as u64;

impl Monster<'_> {
    /// Remaining cost of a forced step or a negative BN move balance.
    /// One hundred units here equal one move in the BN save.
    pub fn move_debt_hundredths(&self) -> u64 {
        self.timers.pet_push_debt
    }

    /// Forced movement can consume more credit than the pet has. Repay the
    /// remainder at the actor's own speed, including across a stair landing.
    pub(in crate::world) fn earn_moves(&mut self, credit: u64) {
        let paid = credit.min(self.timers.pet_push_debt);
        self.timers.pet_push_debt -= paid;
        self.credit += credit - paid;
    }

    fn pay_for_push(&mut self, moves: u32) {
        let cost = u64::from(moves) * SCALE;
        let paid = self.credit.min(cost);
        self.credit -= paid;
        self.timers.pet_push_debt = self.timers.pet_push_debt.saturating_add(cost - paid);
    }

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
        let def = m.definition?;
        let flag = |id| m.has_monster_flag(id);
        let tile = |id| has_flag(cell, id);
        let fly = flag("FLIES");
        let tiny = def.combat.size_penalty == 30;
        let complex = flag("PATH_AVOID_DANGER_2");
        let simple = complex || flag("PATH_AVOID_DANGER_1");
        if !self.free_square(to)
            || flag("STATIONARY")
            || !def.allows_water_depth(cell)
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
            || simple && !fly && !tiny && tile("SHARP")
            || complex
                && flag("SEES")
                && !tile("NO_FLOOR")
                && self.unsafe_stair_trap(self.active_zone(), &self.map, to)
            || self.hazard_fields_enabled() && self.avoids_field(m, to)
        {
            return None;
        }
        let cost = m.push_cost(self.map.at(m.position)?, cell)?;
        (cost > 0).then_some((to, cost))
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
            pet.pay_for_push(cost);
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

    pub(in crate::world) fn validate_pet_push(&self, m: &Monster<'_>) -> Result<()> {
        let debt = m.move_debt_hundredths();
        let initial = m.native.as_ref().map_or(0, |n| n.move_debt);
        // Even the most expensive swimming step can charge at most twice
        // 50 times a u16 endpoint. Each push costs at least one clock unit.
        let maximum = u64::from(u16::MAX) * 100 * SCALE;
        ensure!(
            (debt == 0 || self.pet_push && m.friendly_animal() && m.credit == 0)
                && debt <= initial.saturating_add(self.elapsed_moves.saturating_mul(maximum))
                && debt
                    >= initial
                        .saturating_sub(self.elapsed_moves.saturating_mul(u64::from(u16::MAX))),
            "invalid saved pet push cost"
        );
        Ok(())
    }
}
