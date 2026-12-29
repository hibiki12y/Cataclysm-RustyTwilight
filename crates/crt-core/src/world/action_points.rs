//! Actor time is measured in hundredths of a move. At most one of
//! available credit and outstanding cost may be positive. Keeping them
//! separate lets a stun discard unused credit without forgiving a debt.
use super::{death::BURST_DAZE, Monster, World, MOVES_PER_TURN};
use anyhow::{ensure, Result};

const SCALE: u64 = MOVES_PER_TURN as u64;

impl Monster<'_> {
    /// Cost still to earn back, in hundredths of a move.
    pub fn move_debt_hundredths(&self) -> u64 {
        self.timers.move_debt
    }

    /// Pay outstanding costs before allowing the actor to act again.
    pub(super) fn earn_moves(&mut self, credit: u64) {
        let paid = credit.min(self.timers.move_debt);
        self.timers.move_debt -= paid;
        // A save refuses the mark on a creature that owes nothing.
        self.timers.script_owes &= self.timers.move_debt > 0;
        self.credit = self.credit.saturating_add(credit - paid);
    }

    /// Ordinary movement and melee wait until the full cost is available.
    pub(super) fn spend(&mut self, moves: u32) -> bool {
        let Some(remaining) = self.credit.checked_sub(u64::from(moves) * SCALE) else {
            return false;
        };
        self.credit = remaining;
        true
    }

    /// An action already in progress, such as a forced step, must finish
    /// even when the actor owes part of its cost at the end of the turn.
    pub(super) fn charge_moves(&mut self, moves: u32) {
        let cost = u64::from(moves) * SCALE;
        let paid = self.credit.min(cost);
        self.credit -= paid;
        self.timers.move_debt = self.timers.move_debt.saturating_add(cost - paid);
    }
}

impl World<'_> {
    /// `bursts` limits how often a boomer can have delayed this creature.
    pub(super) fn validate_move_balance(&self, m: &Monster<'_>, bursts: u64) -> Result<()> {
        let debt = m.move_debt_hundredths();
        let initial = m.native.as_ref().map_or(0, |n| n.move_debt);
        // A swimming step costs at most twice 50 times a u16 endpoint.
        // Each push advances the clock by at least one unit.
        let maximum = u64::from(u16::MAX) * 100 * SCALE;
        let push = self.pet_push && m.friendly_animal();
        // A gun may start only with positive credit. Its cost cannot
        // accumulate while the creature is paying for an earlier action.
        let gun_cost = self
            .firearms(m)
            .iter()
            .map(|gun| u64::from(gun.fire_cost.max(gun.aim.cost)) * SCALE)
            .max()
            .unwrap_or(0);
        // Every burst beside it can add to what it already owed.
        let daze = if self.in_wave(1) {
            bursts * u64::from(BURST_DAZE) * SCALE
        } else {
            0
        };
        // A tied monster pays a special attack although it may owe for it,
        // and it can be free again before the debt is paid.
        let special_cost = if m.owes_for_special() {
            self.monster_definition(m.kind)
                .into_iter()
                .flat_map(|d| {
                    d.tactics.available_with_projectiles(
                        self.advanced_tactics_enabled(),
                        self.combat_effects_enabled(),
                        self.native_companion_actions_enabled(),
                    )
                })
                .map(|(_, timing)| u64::from(timing.cost) * SCALE)
                .max()
                .unwrap_or(0)
        } else {
            0
        };
        let gait = self.gait_debt_limit(m);
        // An extinguisher spray penalizes a liquid creature by 200 moves.
        let extinguisher = if self.combat_tools_enabled() && m.timers.foam_slow > 0 {
            200 * SCALE
        } else {
            0
        };
        // A shove of a vehicle can leave a PUSH_VEH monster in debt.
        let shove = self.in_wave(crate::world::gates::COMBAT_MONSTER_VEHICLES)
            && self.gait_flag(m, "PUSH_VEH");
        let script_owes = m.timers.script_owes && self.in_wave(crate::world::gates::LUA_LIVE_API);
        ensure!(
            !m.timers.script_owes
                || script_owes && debt > 0 && debt <= crate::world::tactics::MAX_SCRIPT_MOVE_DEBT,
            "invalid saved monster move balance"
        );
        // A `mod_moves` spell can charge move debt onto any monster, up to
        // `i32::MIN.unsigned_abs()` moves per spell.
        let magic = self.in_wave(crate::world::gates::SM_SPELL_BODY) && self.magic.is_some();
        let maximum = if magic {
            maximum.max(u64::from(i32::MIN.unsigned_abs()) * SCALE)
        } else {
            maximum
        };
        // Each uncanny dodge of a shot or of a contact costs moves.
        let can_owe = push
            || script_owes
            || shove
            || magic
            || self.owes_for_uncanny(m, self.monster_definition(m.kind))
            || debt
                <= initial
                    .max(gun_cost)
                    .max(special_cost)
                    .max(extinguisher)
                    .max(gait)
                    .saturating_add(daze);
        let ceiling = if script_owes {
            crate::world::tactics::MAX_SCRIPT_MOVE_DEBT
        } else {
            initial.saturating_add(daze).saturating_add(
                self.elapsed_moves
                    .max(u64::from(magic))
                    .saturating_mul(maximum),
            )
        };
        ensure!(
            (debt == 0 || can_owe && m.credit == 0)
                && debt <= ceiling
                && debt
                    >= initial
                        .saturating_sub(self.elapsed_moves.saturating_mul(u64::from(u16::MAX))),
            "invalid saved monster move balance"
        );
        Ok(())
    }
}
