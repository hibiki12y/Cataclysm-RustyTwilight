//! Electronic warfare changes combat allegiance without granting the
//! ownership permissions used for riding, unloading or dismantling.

mod machines;

use super::{PulseState, Random, PULSE_SEED};
use crate::{
    DamageReport, DamageType, Item, Monster, Outcome, Point, PulseRadii, World, MOVES_PER_TURN,
};
use anyhow::{ensure, Result};

const SECOND: u64 = MOVES_PER_TURN as u64;
const MIN_SECONDS: u64 = 5;
const MAX_SECONDS: u64 = MIN_SECONDS + 25 + 20;
const EMP_FIELD_INITIAL_SECONDS: u32 = 3 * 60;
const EMP_FIELD_REFRESH_SECONDS: u32 = 60;

impl Monster<'_> {
    pub(in crate::world) fn change_target_side(&mut self) {
        self.last_seen = None;
        self.timers.release_grip();
        self.lose_gun_target();
    }

    pub(in crate::world) fn expire_friendship(&mut self, now: u64) {
        if self.timers.friendly_until.is_some_and(|t| t <= now) {
            self.timers.friendly_until = None;
            self.change_target_side();
        }
    }

    pub(in crate::world) fn electronic(&self) -> bool {
        self.definition.is_some() && self.has_monster_flag("ELECTRONIC")
    }

    pub(in crate::world) fn electric_field(&self) -> bool {
        self.definition.is_some() && self.has_monster_flag("ELECTRIC_FIELD")
    }
}

impl World<'_> {
    /// Bind the data before the first action, separately from the legacy
    /// explosion records that also describe explosive ammunition.
    pub fn enable_robot_pulses(&mut self, seed: u64) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && self.ranged_enabled() && !self.robot_pulses_enabled(),
            "robot pulses require a new world with ranged weapons"
        );
        let pulse_rules = self.map.catalog().pulse_rules()?;
        self.ranged_state().pulses = Some(PulseState {
            pulse_rules,
            rolls: Random(seed ^ PULSE_SEED),
        });
        Ok(())
    }

    pub fn robot_pulses_enabled(&self) -> bool {
        self.ranged.as_ref().is_some_and(|s| s.pulses.is_some())
    }

    fn pulse_rolls(&mut self) -> &mut Random {
        &mut self
            .ranged_state()
            .pulses
            .as_mut()
            .expect("enabled pulses")
            .rolls
    }

    /// Inspect a throwable's electronic effects without arming it.
    pub fn pulse_radii(&self, item: Item) -> Option<PulseRadii> {
        if !self.robot_pulses_enabled() {
            return None;
        }
        self.map.catalog().pulse_tool(item).map(|tool| tool.radii)
    }

    /// Temporary allegiance counts down in world moves, including time
    /// spent away on another floor. A permanent ally has no deadline.
    pub fn temporary_friendship_moves(&self, actor: &Monster<'_>) -> Option<u64> {
        actor
            .timers
            .friendly_until?
            .checked_sub(self.elapsed_moves)
            .filter(|&n| n != 0)
    }

    pub(in crate::world) fn validate_friendship(
        &self,
        actor: &Monster<'_>,
        now: u64,
    ) -> Result<()> {
        let imported = actor
            .native
            .as_ref()
            .and_then(|m| m.temporary_friendship)
            .map(|n| u64::from(n) * SECOND)
            .or_else(|| actor.offspring.and_then(|o| o.truce()))
            .map(|end| end + actor.timers.held);
        let permanent = actor.bn_friendly() || actor.tamed_by_feeding();
        if let Some(until) = actor.timers.friendly_until {
            let refreshed = self.robot_pulses_enabled()
                && actor.electronic()
                && actor.summon.is_none()
                && actor.mission_pet.is_none()
                && now > 0
                && until >= MIN_SECONDS * SECOND
                && until <= now.saturating_add(MAX_SECONDS * SECOND)
                && until >= imported.unwrap_or(0);
            const MAX_CHARM_SECONDS: u64 = 24 * 3600;
            let charmed = self.in_wave(crate::gates::SM_SPELL_BODY)
                && imported.is_none()
                && !actor.electronic()
                && actor.summon.is_none()
                && actor.mission_pet.is_none()
                && until <= now.saturating_add(MAX_CHARM_SECONDS * SECOND);
            ensure!(
                !permanent
                    && (until > now || self.hp == 0)
                    && (Some(until) == imported || refreshed || charmed),
                "invalid temporary allegiance"
            );
        } else {
            ensure!(
                permanent || !imported.is_some_and(|t| t > now),
                "missing temporary allegiance"
            );
        }
        Ok(())
    }

    /// Only an expiry or another detonation can change the first deadline
    /// during a long wait. Avoid scanning the population twice per second.
    pub(in crate::world) fn next_friendship_expiry(&self) -> Option<u64> {
        self.zombies
            .iter()
            .filter_map(|m| m.timers.friendly_until)
            .min()
    }

    /// A new pulse can extend protection. Never shorten an existing
    /// contract or convert a pet into a temporary ally.
    fn scramble(&mut self, index: usize, now: u64) {
        let m = &self.zombies[index];
        if m.bn_friendly() || m.tamed_by_feeding() || m.mission_pet.is_some() || m.is_passing() {
            return;
        }
        let rolls = self.pulse_rolls();
        let seconds = MIN_SECONDS + rolls.below(26) + rolls.below(21);
        let until = now.saturating_add(seconds * SECOND);
        let m = &mut self.zombies[index];
        if m.timers.friendly_until.is_none() {
            m.change_target_side();
        }
        m.timers.friendly_until = Some(m.timers.friendly_until.unwrap_or(0).max(until));
    }

    /// Returns true if the actor left the population. Damage bypasses
    /// armor, but uses the ordinary loss, loot and combat-report paths.
    fn emp_robot(&mut self, index: usize, now: u64, on_ground: bool) -> bool {
        let size = self.zombies[index]
            .definition
            .expect("electronic")
            .combat
            .size_penalty;
        let shutdown = match size {
            30 => self.pulse_rolls().below(6) == 0,
            15 => self.pulse_rolls().below(3) == 0,
            _ => false,
        };
        if shutdown && self.emp_shutdown(index) {
            return true;
        }
        let rolls = self.pulse_rolls();
        let damage = (0..10).map(|_| 1 + rolls.below(10) as u16).sum();
        let mut report = super::explosion::blast_report(crate::Combatant::Monster(
            self.zombies[index].kind.id().to_owned(),
        ));
        report.damage.push(DamageReport {
            kind: DamageType::Electric,
            raw: damage,
            blocked: 0,
            dealt: damage,
            flared: crate::world::Flared::None,
        });
        let mut blasts = super::BlastQueue::default();
        blasts.drops_first = on_ground;
        // BN `emp_blast` damages without a source.
        let credit = crate::world::death::KillCredit::Shared;
        let outcome = self.damage_monster_bare(index, &mut report, credit, &mut blasts);
        // A death that this blast causes in turn runs its own blast first.
        blasts.drops_first = false;
        if outcome == Outcome::Blocked {
            return false;
        }
        self.combat_state().record(report);
        blasts.resolve(self);
        if outcome == Outcome::Killed {
            return true;
        }
        if self.pulse_rolls().below(6) == 0 {
            self.scramble(index, now);
        }
        false
    }

    /// The last action drained bionic power with an EMP, which BN tells.
    pub fn pulse_drained(&self) -> bool {
        self.pulse_drained
    }

    fn emp_power(&mut self) {
        let available = (self.bionic_power_j() / 1000).min(1000);
        if available > 0 {
            let minimum = available / 3 + 1;
            let lost = minimum + self.pulse_rolls().below(available - minimum + 1);
            self.change_implant_power(-(lost as i64) * 1000);
            self.pulse_drained = true;
        }
    }

    /// BN `emp_blast` (`src/explosion.cpp:1954-1970`) against `MF_ELECTRIC_FIELD`:
    /// first hit disables the electrical field with `effect_emp` (`3_minutes`,
    /// capped by `effects.json` `max_duration`), and subsequent hits while active
    /// deal `3d5` damage and refresh `effect_emp` (`1_minutes`).
    fn emp_electric_field(&mut self, index: usize, on_ground: bool) {
        let slot = self.zombies[index].spawn_index;
        let now = self.elapsed_moves;
        if !self.zombies[index].has_state(crate::MonsterCondition::Emp, now) {
            let _ = self.afflict_monster(
                slot,
                crate::MonsterCondition::Emp,
                EMP_FIELD_INITIAL_SECONDS,
                1,
            );
            return;
        }
        let rolls = self.pulse_rolls();
        let damage = (0..3).map(|_| 1 + rolls.below(5) as u16).sum();
        let _ = self.afflict_monster(
            slot,
            crate::MonsterCondition::Emp,
            EMP_FIELD_REFRESH_SECONDS,
            1,
        );
        let mut report = super::explosion::blast_report(crate::Combatant::Monster(
            self.zombies[index].kind.id().to_owned(),
        ));
        report.damage.push(DamageReport {
            kind: DamageType::Electric,
            raw: damage,
            blocked: 0,
            dealt: damage,
            flared: crate::world::Flared::None,
        });
        let mut blasts = super::BlastQueue::default();
        blasts.drops_first = on_ground;
        // BN `emp_blast` damages without a source.
        let credit = crate::world::death::KillCredit::Shared;
        let outcome = self.damage_monster_bare(index, &mut report, credit, &mut blasts);
        // A death that this blast causes in turn runs its own blast first.
        blasts.drops_first = false;
        if outcome == Outcome::Blocked {
            return;
        }
        self.combat_state().record(report);
        blasts.resolve(self);
    }

    /// `on_ground` says that the charge lay on the ground or in a vehicle.
    pub(in crate::world) fn apply_pulses(
        &mut self,
        center: Point,
        radii: PulseRadii,
        now: u64,
        on_ground: bool,
    ) {
        self.see_pulses(center, radii);
        let emp_fields =
            radii.emp.is_some() && self.in_wave(crate::gates::COMBAT_EMP_ELECTRIC_FIELD);
        // A robot that explodes can burst a boomer, which pushes others aside.
        // The pulse still finds everybody where they stood when it went off.
        let targets: Vec<_> = self
            .zombies
            .iter()
            .filter(|m| m.electronic() || (emp_fields && m.electric_field()))
            .map(|m| (m.spawn_index, m.position))
            .collect();
        for (slot, at) in targets {
            let Some(index) = self.monster_index(slot) else {
                continue;
            };
            if self.zombies[index].electronic() {
                if radii
                    .emp
                    .is_some_and(|r| self.exposed(center, at, r).is_some())
                    && self.emp_robot(index, now, on_ground)
                {
                    continue;
                }
                if radii
                    .scrambler
                    .is_some_and(|r| self.exposed(center, at, r).is_some())
                {
                    self.scramble(index, now);
                }
            } else if radii
                .emp
                .is_some_and(|r| self.exposed(center, at, r).is_some())
            {
                self.emp_electric_field(index, on_ground);
            }
        }
        if let Some(radius) = radii.emp {
            self.emp_machines(center, radius);
            if self.exposed(center, self.player, radius).is_some() {
                self.emp_power();
                self.pulse_cuffs();
            }
            self.drain_ground_tools(center, radius);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calendar, FieldKind, MapSpec, Survivor, Wave};
    use serde_json::json;

    fn arena(rows: &[&str], wave: Wave) -> World<'static> {
        let data = crate::catalog::checkout::data();
        let spec: MapSpec = serde_json::from_value(json!({
            "fill_ter": "t_floor",
            "rows": rows,
            "terrain": { ".": "t_floor", "#": "t_wall" }
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.enable_robot_pulses(42).unwrap();
        w.enable_environment(Calendar::default(), 42).unwrap();
        w
    }

    fn emp_remaining(w: &World<'_>, index: usize) -> Option<u64> {
        w.monster_conditions(&w.zombies[index])
            .into_iter()
            .find(|c| c.kind == crate::MonsterCondition::Emp)
            .map(|c| c.remaining_moves)
    }

    /// What: EMP blasts against `ELECTRIC_FIELD` monsters (`mon_zombie_nullfield`,
    /// `mon_stormbringer_electric_ball`) disable their shock emission with `emp`
    /// (`30 s` max duration) on the first hit, deal `3d5` damage and refresh `emp`
    /// on subsequent hits while active, survive snapshot restore, and reset once
    /// `emp` expires.
    /// Why: matches BN `src/explosion.cpp:1954-1970` (`emp_blast`) and
    /// `src/monster.cpp:3575` (`emit_shock_cloud` suppression).
    /// How: spawn real BN `ELECTRIC_FIELD` monsters on an open floor, fire
    /// deterministic EMP pulses before/during/after `emp`, verify emissions, HP,
    /// damage bounds, kill behavior, and snapshot round-trip.
    #[test]
    fn emp_disables_and_damages_electric_field_monsters() {
        let mut w = arena(&["................"; 5], Wave::CURRENT);
        let center = Point { x: 10, y: 2 };
        let null_at = Point { x: 12, y: 2 };
        w.spawn_monster(null_at, "mon_zombie_nullfield").unwrap();
        let start_hp = w.zombies[0].hp;
        assert_eq!(start_hp, 200);
        assert_eq!(emp_remaining(&w, 0), None);

        // Before EMP, `mon_zombie_nullfield` emits `fd_electricity`.
        w.advance_emissions(0);
        assert!(
            w.field_at(null_at, FieldKind::Electricity) > 0,
            "nullfield should emit electricity before EMP"
        );

        let emp = PulseRadii {
            emp: Some(4),
            scrambler: None,
        };

        // First EMP hit: applies `emp` (3 min capped to 30 s by effects.json), 0 damage.
        w.apply_pulses(center, emp, w.elapsed_moves, true);
        assert_eq!(w.zombies[0].hp, start_hp);
        assert_eq!(emp_remaining(&w, 0), Some(30 * SECOND));

        // While `emp` is active, snapshot/restore preserves `emp` and `emit_shock_cloud` stays suppressed.
        let snap = w.snapshot().unwrap();
        let mut restored = arena(&["................"; 5], Wave::CURRENT);
        restored
            .spawn_monster(null_at, "mon_zombie_nullfield")
            .unwrap();
        restored
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap();
        assert_eq!(emp_remaining(&restored, 0), Some(30 * SECOND));

        // Move nullfield to a clean square far from prior cloud and tick 10 s: no shock cloud emitted while EMPed.
        let clean = Point { x: 2, y: 2 };
        assert_eq!(w.field_at(clean, FieldKind::Electricity), 0);
        w.zombies[0].position = clean;
        w.elapsed_moves += 10 * SECOND;
        w.advance_emissions(w.elapsed_moves);
        assert_eq!(
            w.field_at(clean, FieldKind::Electricity),
            0,
            "emit_shock_cloud must be suppressed while emp is active"
        );
        assert_eq!(emp_remaining(&w, 0), Some(20 * SECOND));

        // Second EMP hit while `emp` is active: deals 3d5 (3..=15) damage and refreshes `emp` to 30 s.
        let near_clean = Point { x: 3, y: 2 };
        w.apply_pulses(near_clean, emp, w.elapsed_moves, true);
        let dealt = start_hp - w.zombies[0].hp;
        assert!(
            (3..=15).contains(&dealt),
            "expected 3d5 damage (3..=15), got {dealt}"
        );
        assert_eq!(emp_remaining(&w, 0), Some(30 * SECOND));
        let recorded = w
            .combat_report()
            .expect("combat report")
            .attacks
            .iter()
            .any(|a| {
                matches!(&a.defender, crate::Combatant::Monster(id) if id == "mon_zombie_nullfield")
                    && a.damage
                        .iter()
                        .any(|d| d.kind == DamageType::Electric && d.dealt == dealt)
            });
        assert!(recorded, "EMP polarity reversal damage must be recorded");

        // Wait past 30 s + 1 s linger so `emp` expires: emissions resume and next EMP deals 0 damage.
        w.elapsed_moves += 32 * SECOND;
        assert_eq!(emp_remaining(&w, 0), None);
        w.advance_emissions(w.elapsed_moves);
        assert!(
            w.field_at(clean, FieldKind::Electricity) > 0,
            "emit_shock_cloud must resume after emp expires"
        );
        let hp_after_expiry = w.zombies[0].hp;
        w.apply_pulses(near_clean, emp, w.elapsed_moves, true);
        assert_eq!(w.zombies[0].hp, hp_after_expiry);
        assert_eq!(emp_remaining(&w, 0), Some(30 * SECOND));

        // Repeated EMP blasts can kill a 10 HP `mon_stormbringer_electric_ball`.
        let mut ball_world = arena(&["................"; 5], Wave::CURRENT);
        ball_world
            .spawn_monster(Point { x: 6, y: 2 }, "mon_stormbringer_electric_ball")
            .unwrap();
        assert_eq!(ball_world.zombies[0].hp, 10);
        ball_world.apply_pulses(Point { x: 5, y: 2 }, emp, 0, true);
        assert_eq!(ball_world.zombies.len(), 1);
        assert_eq!(ball_world.zombies[0].hp, 10);
        assert_eq!(emp_remaining(&ball_world, 0), Some(30 * SECOND));
        for _ in 0..4 {
            if ball_world.zombies.is_empty() {
                break;
            }
            ball_world.apply_pulses(Point { x: 5, y: 2 }, emp, ball_world.elapsed_moves, true);
        }
        assert!(
            ball_world.zombies.is_empty(),
            "repeated EMP blasts should kill 10 HP mon_stormbringer_electric_ball"
        );
    }

    /// What: non-`ELECTRIC_FIELD` monsters (ordinary zombies and `mon_zombie_electric`),
    /// scrambler grenades, wall-occluded targets, and pre-gate saves are unaffected
    /// by the `ELECTRIC_FIELD` EMP rule.
    /// Why: BN only triggers the `MF_ELECTRIC_FIELD` branch for EMP blasts on
    /// exposed `ELECTRIC_FIELD` targets, and older waves must keep replay determinism.
    /// How: test `mon_zombie`, `mon_zombie_electric`, scrambler-only pulses, a
    /// wall-blocked `mon_zombie_nullfield`, and a `0.284.0` wave world.
    #[test]
    fn emp_electric_field_preserves_other_monsters_scramblers_occlusion_and_old_waves() {
        let center = Point { x: 5, y: 2 };
        let emp = PulseRadii {
            emp: Some(4),
            scrambler: None,
        };
        let scrambler = PulseRadii {
            emp: None,
            scrambler: Some(4),
        };

        // Ordinary zombie and ELECTRIC-only zombie (no ELECTRIC_FIELD) are unaffected by EMP.
        let mut w = arena(&["............"; 5], Wave::CURRENT);
        w.spawn_monster(Point { x: 6, y: 2 }, "mon_zombie").unwrap();
        w.spawn_monster(Point { x: 7, y: 2 }, "mon_zombie_electric")
            .unwrap();
        let hps: Vec<u16> = w.zombies.iter().map(|m| m.hp).collect();
        w.apply_pulses(center, emp, 0, true);
        w.apply_pulses(center, emp, 0, true);
        assert_eq!(w.zombies.iter().map(|m| m.hp).collect::<Vec<_>>(), hps);
        assert_eq!(emp_remaining(&w, 0), None);
        assert_eq!(emp_remaining(&w, 1), None);

        // Scrambler pulse leaves ELECTRIC_FIELD monsters untouched.
        let mut scram = arena(&["............"; 5], Wave::CURRENT);
        scram
            .spawn_monster(Point { x: 6, y: 2 }, "mon_zombie_nullfield")
            .unwrap();
        scram.apply_pulses(center, scrambler, 0, true);
        assert_eq!(scram.zombies[0].hp, 200);
        assert_eq!(emp_remaining(&scram, 0), None);
        assert_eq!(scram.temporary_friendship_moves(&scram.zombies[0]), None);

        // Walls block EMP from hitting an occluded ELECTRIC_FIELD monster.
        let mut blocked = arena(
            &[
                "............",
                "............",
                "......#.....",
                "............",
                "............",
            ],
            Wave::CURRENT,
        );
        blocked
            .spawn_monster(Point { x: 7, y: 2 }, "mon_zombie_nullfield")
            .unwrap();
        blocked.apply_pulses(center, emp, 0, true);
        blocked.apply_pulses(center, emp, 0, true);
        assert_eq!(blocked.zombies[0].hp, 200);
        assert_eq!(emp_remaining(&blocked, 0), None);

        // Earlier rule wave preserves pre-fix replay behavior.
        let mut old = arena(&["............"; 5], Wave::of_release("0.284.0").unwrap());
        old.spawn_monster(Point { x: 6, y: 2 }, "mon_zombie_nullfield")
            .unwrap();
        old.apply_pulses(center, emp, 0, true);
        old.apply_pulses(center, emp, 0, true);
        assert_eq!(old.zombies[0].hp, 200);
        assert_eq!(emp_remaining(&old, 0), None);
    }
}
