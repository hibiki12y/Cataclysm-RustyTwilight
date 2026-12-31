//! Reconstruct transformed actors from the regenerated zone. The save
//! supplies no replacement monster stats or replacement loot tables.

use super::{
    births::{BodyReplay, SlotRange},
    ensure, Context, Lifecycle, Result, World, DAY, MAX_STAGES,
};
use crate::world::{bionics::whole_water, gates};
use std::collections::BTreeSet;

/// Net changes in the population alone do not equal the survivor's kill count.
#[derive(Default)]
pub(in crate::world) struct DeathCounts {
    pub(in crate::world) revivals: u64,
    pub(in crate::world) non_player_deaths: u64,
    pub(in crate::world) deactivations: u64,
}

impl World<'_> {
    pub(in crate::world) fn restore_lifecycle<'b>(
        &mut self,
        saved: Option<&Lifecycle>,
        zones: impl Iterator<Item = &'b str>,
    ) -> Result<DeathCounts> {
        ensure!(
            self.lifecycle.as_ref().map(Lifecycle::rules) == saved.map(Lifecycle::rules)
                && self.lifecycle.as_ref().and_then(|s| s.death_rules)
                    == saved.and_then(|s| s.death_rules)
                && self.lifecycle.as_ref().and_then(|s| s.offspring_rules)
                    == saved.and_then(|s| s.offspring_rules)
                && self.lifecycle.as_ref().and_then(|s| s.blast_rules)
                    == saved.and_then(|s| s.blast_rules)
                && self.lifecycle.as_ref().and_then(|s| s.yield_rules)
                    == saved.and_then(|s| s.yield_rules)
                && self.lifecycle.as_ref().and_then(|s| s.native_evolution)
                    == saved.and_then(|s| s.native_evolution),
            "monster lifecycle rules changed"
        );
        let Some(saved) = saved else {
            return Ok(DeathCounts::default());
        };
        ensure!(
            saved.zones.keys().map(String::as_str).eq(zones),
            "invalid lifecycle zones"
        );
        ensure!(
            saved
                .flames
                .iter()
                .all(|death| saved.blast_rules.is_some() && death.possible(self.map.catalog())),
            "invalid fire death report"
        );
        let seed = self.lifecycle.as_ref().expect("enabled").seed;
        let mut counts = DeathCounts::default();
        for fate in saved.zones.values().flat_map(|z| z.changed.values()) {
            counts.revivals += u64::from(fate.revivals);
            counts.non_player_deaths += u64::from(fate.non_player_deaths);
            counts.deactivations += u64::from(fate.deactivated);
        }
        for (id, zone) in &saved.zones {
            let fresh = self.lifecycle.as_ref().and_then(|s| s.zones.get(id));
            zone.check_bodies(self, saved, fresh.map_or(&[], |z| &z.bodies))
                .with_context(|| format!("bodies in zone {id}"))?;
        }
        let hordes = saved.restored_hordes(
            self.lifecycle.as_ref().expect("enabled"),
            self.elapsed_moves,
        )?;
        self.lifecycle = Some(Lifecycle {
            seed,
            hordes,
            ..saved.clone()
        });
        Ok(counts)
    }

    pub(in crate::world) fn restore_population(
        &self,
        id: &str,
        initial: &mut World<'_>,
        now: u64,
        live: impl Iterator<Item = usize>,
        caught: &BTreeSet<usize>,
        map_slots: &BTreeSet<usize>,
    ) -> Result<u64> {
        let Some(s) = &self.lifecycle else {
            return Ok(0);
        };
        let z = s.zones.get(id).context("missing population")?;
        ensure!(
            z.arrived <= now && (id != self.initial_zone_id() || z.arrived == 0),
            "invalid arrival time"
        );
        // This is the source zone's last active move. A dose may have
        // left no live actor here, even when it released several spores.
        ensure!(
            z.spores.map_or(true, |release| release.at < now),
            "spore release after zone closed"
        );
        ensure!(
            z.deployments.last().map_or(true, |birth| {
                if self.in_wave(crate::world::gates::ROBOT_DEPLOY) && birth.is_non_manual() {
                    birth.at <= now
                } else {
                    birth.at < now
                }
            }),
            "robot deployed after zone closed"
        );
        z.check_births(now)?;
        let present: BTreeSet<_> = live.collect();
        let mut total_bursts = 0u64;
        for actor in &mut initial.zombies {
            let bursts = self.restore_actor_fate(
                s,
                z,
                id,
                &initial.map,
                now,
                (&present, caught, map_slots),
                actor,
                false,
            )?;
            total_bursts = total_bursts.saturating_add(bursts);
        }
        for &slot in z.changed.keys() {
            if initial
                .zombies
                .binary_search_by_key(&slot, |m| m.spawn_index)
                .is_ok()
            {
                continue;
            }
            let spec = self
                .debug_spawned_slot(id, slot)
                .context("unknown dead monster slot")?;
            let mut actor = self.restore_debug_monster(spec)?;
            let bursts = self.restore_actor_fate(
                s,
                z,
                id,
                &initial.map,
                now,
                (&present, caught, map_slots),
                &mut actor,
                true,
            )?;
            total_bursts = total_bursts.saturating_add(bursts);
        }
        z.validate_parents(initial, now, self.in_wave(gates::COMBAT_SWARM_ATTACKS))?;
        Ok(total_bursts)
    }

    #[allow(clippy::too_many_arguments)]
    fn restore_actor_fate<'a>(
        &self,
        s: &Lifecycle,
        z: &super::Population,
        id: &str,
        map: &crate::Map<'a>,
        now: u64,
        (present, caught, map_slots): (&BTreeSet<usize>, &BTreeSet<usize>, &BTreeSet<usize>),
        actor: &mut crate::world::Monster<'a>,
        debug_spawned: bool,
    ) -> Result<u64> {
        let slot = actor.spawn_index;
        let base_born = if debug_spawned {
            z.arrived
        } else {
            z.born(slot)
        };
        let (home, original, born) = super::migration::origin(&z.visitors, id, slot, base_born);
        let born = actor.mission_pet.as_ref().map_or(born, |p| p.at);
        // Since wave 2 a body can fall to a map that the survivor left,
        // or had not even seen, before the death.
        let falls = self.in_wave(2);
        let now = if falls && z.changed.get(&slot).is_some_and(|f| f.dead) {
            self.elapsed_moves
        } else {
            now
        };
        ensure!(
            (born >= z.arrived || actor.mission_pet.is_none() || z.visitors.contains_key(&slot))
                && born <= now,
            "invalid monster origin date"
        );
        if !debug_spawned {
            // A horde member has its place in the roster as its number.
            SlotRange::check(original, actor)?;
            // A catch was never alive here. A changed save must not wake it.
            if z.body_only(slot) {
                let fate = z.changed.get(&slot);
                ensure!(
                    !present.contains(&slot)
                        && fate.is_some_and(|f| f.dead && f.revivals == 0 && f.stages.is_empty()),
                    "a creature that was only caught"
                );
            }
            // A lab reader removes its turrets without a kill or a corpse.
            // The settlement record was checked against this generated zone.
            if self.is_retired(id, slot) || self.rescued_slot(id) == Some(slot) {
                let in_rescue_carrier = self.rescued_slot(id) == Some(slot)
                    && self.in_wave(crate::world::gates::W_RESCUE_CARRIER)
                    && caught.contains(&slot)
                    && !map_slots.contains(&slot);
                ensure!(
                    (in_rescue_carrier || !present.contains(&slot))
                        && !z.changed.contains_key(&slot),
                    "invalid history for an evacuated creature or deactivated turret"
                );
                return Ok(0);
            }
        }
        let Some(f) = z.changed.get(&slot) else {
            ensure!(
                actor.hp > 0 && present.contains(&slot),
                "missing monster history"
            );
            return Ok(0);
        };
        ensure!(
            (actor.hp > 0 || f.dead || f.revivals > 0)
                && f.dead != present.contains(&slot)
                && (f.dead || f.remains.is_none())
                && (f.dead
                    || f.evolved
                    || !f.native_checks.is_empty()
                    || f.revivals > 0
                    || f.fungus.is_some()),
            "inconsistent mortality"
        );
        let pace = self.growth_pace();
        let lua_hooks = self.in_wave(gates::LUA_CREATURE_HOOKS);
        let mut max_bursts = f.restore_native(
            actor,
            map.catalog(),
            s.native_evolution,
            now,
            (home, original),
            lua_hooks,
        )?;
        let data = map.catalog();
        // A fish of a trap died before the birth that records it.
        let risen = if z.body_only(slot) { z.arrived } else { born };
        let mut history = BodyReplay::new(f, risen, now)?;
        let advanced = self.advanced_tactics_enabled();
        ensure!(
            f.stages.len() <= MAX_STAGES
                && if advanced {
                    f.evolved != f.stages.is_empty()
                } else {
                    f.stages.is_empty()
                },
            "invalid evolution stages"
        );
        // Days since the cataclysm, or since the birth without a delay.
        let mut due = 0;
        let lived = |due: u64| due.saturating_sub(pace.delay);
        let lifetime = f
            .remains
            .as_ref()
            .map_or(now, |c| c.died_at)
            .saturating_sub(born);
        // The legacy format records a single transformation with no date.
        let legacy = (f.evolved && !advanced).then_some(None);
        if let Some(turn) = f.fungus {
            ensure!(
                s.fungus.is_some()
                    && usize::from(turn.stage) <= f.stages.len()
                    && turn.at >= born
                    && turn.at - born <= lifetime,
                "invalid fungal conversion time"
            );
        }
        let mut could_revive = false;
        ensure!(
            f.native_checks.is_empty()
                || f.forms.keys().all(|&stage| stage < f.native_checks.len()),
            "invalid evolution redirect"
        );
        if f.native_checks.is_empty() {
            let total = if advanced {
                f.stages.len()
            } else {
                usize::from(f.evolved)
            };
            ensure!(
                (f.forms.is_empty() || lua_hooks) && f.forms.keys().all(|&stage| stage < total),
                "invalid evolution redirect"
            );
        }
        for (index, recorded) in f.stages.iter().copied().map(Some).chain(legacy).enumerate() {
            history.advance(self, actor, data, index, lived(due))?;
            if let Some(turn) = f.fungus.filter(|t| usize::from(t.stage) == index) {
                ensure!(
                    (turn.at - born) / DAY >= lived(due),
                    "fungal conversion before evolution"
                );
                history.convert(turn.at)?;
                could_revive = actor.restore_fungus(data, turn)?;
                max_bursts = max_bursts.max(
                    actor
                        .definition
                        .map_or(0, crate::MonsterDefinition::bile_bursts),
                );
            }
            history.advance(self, actor, data, index, lived(due))?;
            history.alive()?;
            // Checked after revival so a native creature that died and rose
            // on CRT's clock may evolve, while an unrevived one may not.
            ensure!(
                !actor.native.as_ref().is_some_and(|m| m.evolution.is_some()),
                "mixed evolution clocks"
            );
            let (days, def) = data
                .growth(actor.kind.id(), s.seed, home, original, &pace)
                .context("missing upgrade")?;
            due += days;
            ensure!(
                due <= lifetime / DAY + pace.delay && recorded.map_or(true, |day| day == due),
                "premature evolution"
            );
            let def = match f.forms.get(&index) {
                Some(name) => data
                    .monster_definition(name)
                    .context("unknown redirected monster")?,
                None => def,
            };
            max_bursts = max_bursts.max(def.bile_bursts());
            actor.transform(def);
        }
        let upgrades = f.upgrades();
        history.advance(self, actor, data, upgrades, lived(due))?;
        if let Some(turn) = f.fungus.filter(|t| usize::from(t.stage) == f.stages.len()) {
            ensure!(
                (turn.at - born) / DAY >= lived(due),
                "fungal conversion before evolution"
            );
            history.convert(turn.at)?;
            could_revive = actor.restore_fungus(data, turn)?;
            max_bursts = max_bursts.max(
                actor
                    .definition
                    .map_or(0, crate::MonsterDefinition::bile_bursts),
            );
        }
        history.advance(self, actor, data, upgrades, lived(due))?;
        let body_bursts = history.finish(self, f, actor)?;
        let def = map.catalog().monster_definition(actor.kind.id());
        let revives = def.is_some_and(|d| d.flags.contains("REVIVES"));
        if f.non_player_deaths > 0 {
            ensure!(
                u64::from(f.non_player_deaths) <= u64::from(f.revivals) + u64::from(f.dead)
                    && (self.monster_guns_enabled()
                        || self.robot_pulses_enabled()
                        || self.death_blasts_enabled()
                        || self.faction_fights()
                        || self.in_wave(gates::COMBAT_SUPPORT_ATTACKS)
                        || self.native_companions_enabled()
                            && def.is_some_and(|d| self.native_companion_actions_enabled()
                                || d.animal_mount()
                                || d.rideable_mech())),
                "invalid creature death history"
            );
        }
        if f.deactivated {
            let vanished = self.in_wave(crate::world::gates::COMBAT_UNCANNY_ATTACKS)
                && def.is_some_and(|d| d.tactics.declared.contains_key("DISAPPEAR"))
                || self.in_wave(crate::world::gates::ROBOT_SOCIAL)
                    && def.is_some_and(|d| {
                        d.flags.contains("POLICE_EYEBOT")
                            && d.tactics.declared.contains_key("PHOTOGRAPH")
                    });
            ensure!(
                (vanished
                    || self.native_robot_controls_enabled()
                    || self.robot_pulses_enabled()
                        && def.is_some_and(
                            |d| d.flags.contains("ELECTRONIC") && d.combat.size_penalty > 0
                        ))
                    && f.dead
                    && f.remains.is_none()
                    && f.revivals == 0
                    && f.non_player_deaths == 0
                    && (vanished
                        || def.is_some_and(|d| {
                            d.revert_to_itype.is_some() && !d.flags.contains("PAY_BOT")
                        })),
                "invalid robot deactivation history"
            );
        }
        // Older games only counted revivals and had just one cause.
        if f.revivals > 0 && f.body.is_empty() {
            ensure!(
                (revives || f.evolved || could_revive)
                    && u64::from(f.revivals) <= (now - born) / self.revival_wait(),
                "invalid revival history"
            );
            let def = def.context("unknown revived monster")?;
            max_bursts = max_bursts.max(def.bile_bursts());
            actor.transform(def);
            actor.loot.clear();
            actor.held.clear();
            actor.native = None;
        }
        let actor_bursts = if f.body.is_empty() {
            f.ended_lives().saturating_mul(max_bursts)
        } else {
            body_bursts
        };
        if let Some(c) = &f.remains {
            // Live growth attacks (`TRIFFID_GROWTH`, fungal growth) persist on
            // `timers.grown_form` while alive, so validate the corpse against
            // the same allowed targets once the actor is gone (#488).
            let grown_corpse = c.monster != actor.kind.id()
                && f.body.is_empty()
                && !f.evolved
                && f.native_checks.is_empty()
                && f.fungus.is_none()
                && f.revivals == 0
                && !f.deactivated
                && crate::world::tactics::plants::valid_grown_form(
                    self,
                    actor.kind.id(),
                    &c.monster,
                );
            let def = if grown_corpse {
                map.catalog().monster_definition(&c.monster)
            } else {
                def
            };
            let revives = if grown_corpse {
                def.is_some_and(|d| d.flags.contains("REVIVES"))
            } else {
                revives
            };
            ensure!(
                c.slot == slot
                    && (c.monster == actor.kind.id() || (grown_corpse && def.is_some()))
                    && map.at(c.position).is_some()
                    && c.died_at
                        >= if z.body_only(slot) {
                            // A fish of a trap died before it was hauled.
                            z.arrived
                        } else if falls {
                            born
                        } else {
                            z.arrived.max(born)
                        }
                    && c.died_at <= now
                    && def.map_or(true, |d| d.can_leave_corpse(s.corpse_rules())),
                "invalid corpse"
            );
            // A partial draw leaves some water, less than the whole body.
            ensure!(
                c.water_left.map_or(true, |left| {
                    self.in_wave(gates::SM_BIONIC_SURVIVAL)
                        && left > 0
                        && def.is_some_and(|d| left < whole_water(d.volume_ml))
                }),
                "invalid water in a corpse"
            );
            ensure!(
                c.burnt == 0
                    || (self.zombify_corpses_enabled()
                        && def.map_or(true, |d| {
                            u64::from(c.burnt) < (d.volume_ml / 250).max(1) * 3
                        })),
                "invalid burn damage in a corpse"
            );
            let rots = s.decay_rules.is_some()
                && def.is_some_and(|d| map.catalog().corpse_shelf_seconds(d) > 0);
            // Actors stop at paused_at, but a parked body keeps aging
            // with the global weather clock until the save is taken.
            c.validate_age(
                self.elapsed_moves,
                rots,
                self.food_temperature_enabled(),
                self.fastest_rot_options(),
                f.rots_from,
            )?;
            let nogib = def.is_some_and(|d| d.flags.contains("NOGIB"));
            c.check_damage(s.yield_rules.is_some(), nogib)?;
            self.check_zlave(c)?;
            ensure!(
                if self.butchery_methods_enabled() {
                    c.carved.check(c.died_at, self.elapsed_moves)
                } else {
                    c.carved.is_empty()
                },
                "invalid cuts of a corpse"
            );
            let deadline = if revives && c.can_rise() {
                f.waits_from(c.died_at).checked_add(self.revival_wait())
            } else {
                None
            };
            ensure!(c.revive_at == deadline, "invalid revival deadline");
        }
        Ok(actor_bursts)
    }
}
