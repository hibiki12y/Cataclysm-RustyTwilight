//! Native actors preserve the BN distinction between batch_turns and
//! process_turn. A regular creature ages on reactivation. A pet can also
//! grow up in sight of the survivor.
use super::{Fate, Monster, World, MAX_STAGES, MOVES_PER_TURN};
use crate::Wave;
use crate::{fingerprint::Fingerprint, world::bn_save::NativeEvolution, Catalog};
use anyhow::{ensure, Context, Result};
use std::sync::Arc;

/// Which attacks a new form starts anew.
#[derive(Clone, Copy)]
struct Resets {
    effects: bool,
    projectiles: bool,
    /// None for a replay, where the saved clocks replace the named ones.
    wave: Option<Wave>,
}

fn identity(home: &str, slot: usize) -> [i32; 3] {
    let mut h = Fingerprint::new();
    h.record(&(home, slot)).expect("stable native origin");
    let hash = h.finish();
    [hash as i32, (hash >> 32) as i32, 0]
}

impl<'a> Monster<'a> {
    /// Keep each source clock with its original spawn slot even when the
    /// creature follows the player through several map boundaries.
    fn age_native(
        &mut self,
        data: &'a Catalog,
        clock: NativeEvolution,
        at: u64,
        origin: [i32; 3],
        resets: Resets,
        max_bursts: &mut u64,
    ) -> bool {
        let Some(native) = self.native.as_ref() else {
            return false;
        };
        let Some(mut state) = native.evolution else {
            return false;
        };
        let Some(def) = self.definition else {
            return false;
        };
        let fed = if self.timers.pet_training.is_some() {
            self.well_fed_until() > at
        } else {
            native
                .well_fed
                .is_some_and(|n| at < u64::from(n) * u64::from(MOVES_PER_TURN))
        };
        let forms = clock.grow(data, def, &mut state, at, origin, fed);
        if forms.is_empty() && Some(state) == native.evolution {
            return false;
        }
        for form in forms {
            *max_bursts = (*max_bursts).max(form.bile_bursts());
            let fraction = f64::from(self.hp) / f64::from(self.max_hp());
            let timers = self.timers.clone();
            self.transform(form);
            self.hp = (fraction * f64::from(self.max_hp())) as u16;
            self.timers.stunned_until = timers.stunned_until;
            self.timers.down_until = timers.down_until;
            self.timers.sap_until = timers.sap_until;
            self.timers.marked_until = timers.marked_until;
            self.timers.webbed = timers.webbed;
            self.timers.docile =
                timers.docile && (self.responds_to_whistle() || self.accepts_pet_orders());
            self.timers
                .reset_attacks(form, at, resets.effects, resets.projectiles);
            self.restart_named_attacks(data, at, resets.wave);
            if self.hp == 0 {
                break;
            }
        }
        Arc::make_mut(self.native.as_mut().expect("native origin")).evolution = Some(state);
        true
    }
}

impl World<'_> {
    /// A change during initial placement is already present in the
    /// regenerated source. Only later checks belong in a slot's history.
    pub(super) fn advance_native(&mut self, clock: NativeEvolution, at: u64, reenter: bool) {
        let resets = Resets {
            effects: self.combat_effects_enabled(),
            projectiles: self.native_companion_actions_enabled(),
            wave: self.wave,
        };
        let id = self.active_zone().to_owned();
        #[cfg(feature = "lua")]
        let mut lua_session = self.lua_session.take();
        #[cfg(feature = "lua")]
        let ask = self.in_wave(crate::world::gates::LUA_CREATURE_HOOKS);
        let mut lost = Vec::new();
        let population = std::sync::Arc::make_mut(
            self.lifecycle
                .as_mut()
                .expect("enabled")
                .zones
                .get_mut(&id)
                .expect("current population"),
        );
        for actor in &mut self.zombies {
            let Some(native) = actor.native.as_ref() else {
                continue;
            };
            let Some(state) = native.evolution.filter(|s| s.upgrades) else {
                continue;
            };
            if at == 0 {
                if !native.archived || state.last_updated >= i64::from(clock.turn) {
                    continue;
                }
            } else if !(reenter || actor.bn_friendly() && actor.bn_pet_effect()) {
                continue;
            }
            let slot = actor.spawn_index;
            if population
                .changed
                .get(&slot)
                .is_some_and(|f| f.fungus.is_some() || f.native_checks.len() > MAX_STAGES)
            {
                continue;
            }
            let (home, original, _) =
                super::migration::origin(&population.visitors, &id, slot, population.born(slot));
            let key = identity(home, original);
            let mut next = actor.clone();
            if !next.age_native(self.map.catalog(), clock, at, key, resets, &mut 0) {
                continue;
            }
            // A refused upgrade stays due. The placement of an import is not
            // asked: a restored world rebuilds it without scripts.
            #[allow(unused_mut)]
            let mut redirected: Option<String> = None;
            #[cfg(feature = "lua")]
            if at > 0 && next.kind.id() != actor.kind.id() {
                let (from, into) = (actor.kind.id(), next.kind.id());
                let session = lua_session.as_mut().filter(|_| ask);
                let Some(named) = crate::world::lua_creature_evolve(session, from, from, into)
                else {
                    continue;
                };
                let data = self.map.catalog();
                if let Some(def) = data.monster_definition(&named).filter(|d| d.id != into) {
                    next.transform(def);
                    next.timers
                        .reset_attacks(def, at, resets.effects, resets.projectiles);
                    next.restart_named_attacks(data, at, resets.wave);
                    redirected = Some(def.id.clone());
                }
            }
            if next.hp == 0 {
                lost.push((slot, key));
                continue;
            }
            *actor = next;
            if at > 0 {
                let fate = population.changed.entry(slot).or_default();
                if let Some(name) = redirected {
                    fate.forms.insert(fate.native_checks.len(), name);
                }
                fate.native_checks.push(at);
            }
        }
        #[cfg(feature = "lua")]
        {
            self.lua_session = lua_session;
        }
        let mut blasts = Default::default();
        for (slot, key) in lost.into_iter().rev() {
            let index = self.monster_index(slot).expect("pending evolution");
            // The burst of an earlier one may have moved or delayed this
            // actor. Only the change itself may be taken back below.
            let actor = &mut self.zombies[index];
            let before = actor.clone();
            actor.age_native(self.map.catalog(), clock, at, key, resets, &mut 0);
            let body = (at == 0).then(|| self.zombies[index].clone());
            if self.hit_in(
                index,
                0,
                crate::world::death::KillCredit::Shared,
                &mut blasts,
            ) == crate::Outcome::Blocked
            {
                // An overflowing loot stack cancels the whole change.
                self.zombies[index] = before;
            } else if let Some(body) = body {
                Arc::make_mut(&mut self.zones.initial_losses).push(body);
            } else {
                std::sync::Arc::make_mut(
                    self.lifecycle
                        .as_mut()
                        .expect("enabled")
                        .zones
                        .get_mut(&id)
                        .expect("current population"),
                )
                .changed
                .entry(slot)
                .or_default()
                .native_checks
                .push(at);
            }
        }
        blasts.resolve(self);
    }
}

impl World<'_> {
    /// Every life that ended, counted from the slots alone. A restored world
    /// knows them before its kill counter, which `creature_deaths` needs.
    pub(in crate::world) fn ended_lives(&self) -> u64 {
        let zones = self.lifecycle.iter().flat_map(|s| s.zones.values());
        zones
            .flat_map(|zone| zone.changed.values())
            .map(Fate::ended_lives)
            .sum()
    }
}

impl Fate {
    pub(super) fn ended_lives(&self) -> u64 {
        u64::from(self.dead) + u64::from(self.revivals)
    }

    /// Checks record only action times. Replay each change from the
    /// unmodified source so a checkpoint cannot supply species or stats.
    pub(super) fn restore_native<'a>(
        &self,
        actor: &mut Monster<'a>,
        data: &'a Catalog,
        clock: Option<NativeEvolution>,
        at: u64,
        origin: (&str, usize),
        lua_hooks: bool,
    ) -> Result<u64> {
        let mut max_bursts = actor
            .definition
            .map_or(0, crate::MonsterDefinition::bile_bursts);
        if self.native_checks.is_empty() {
            return Ok(max_bursts);
        }
        let clock = clock.ok_or_else(|| anyhow::anyhow!("missing native evolution clock"))?;
        let last = self.remains.as_ref().map_or(at, |body| body.died_at);
        let last = self.fungus.map_or(last, |turn| turn.at.min(last));
        ensure!(
            self.native_checks.len() <= MAX_STAGES + 1
                && self
                    .native_checks
                    .windows(2)
                    .all(|times| times[0] < times[1])
                && self.native_checks.last().is_some_and(|&t| t <= last)
                && !self.evolved
                && (self.forms.is_empty() || lua_hooks)
                && self
                    .forms
                    .keys()
                    .all(|&stage| stage < self.native_checks.len()),
            "invalid native evolution history"
        );
        let key = identity(origin.0, origin.1);
        let replay = Resets {
            effects: false,
            projectiles: false,
            wave: None,
        };
        for (index, &when) in self.native_checks.iter().enumerate() {
            ensure!(
                when >= u64::from(MOVES_PER_TURN),
                "invalid initial BN evolution"
            );
            ensure!(
                actor.age_native(data, clock, when, key, replay, &mut max_bursts),
                "invalid native evolution time"
            );
            if let Some(name) = self.forms.get(&index) {
                let def = data
                    .monster_definition(name)
                    .context("unknown redirected monster")?;
                max_bursts = max_bursts.max(def.bile_bursts());
                actor.transform(def);
                actor
                    .timers
                    .reset_attacks(def, when, replay.effects, replay.projectiles);
                actor.restart_named_attacks(data, when, replay.wave);
            }
        }
        Ok(max_bursts)
    }
}

impl World<'_> {
    /// The world options of an imported BN world, or those that a new world
    /// was set up with, before any change of the player, see
    /// `World::world_options`.
    pub(in crate::world) fn first_world_options(&self) -> crate::world::bn_save::NativeOptions {
        let imported = self.lifecycle.as_ref().and_then(|l| l.native_evolution);
        match imported {
            Some(clock) if self.in_wave(crate::world::gates::B_WORLD_OPTIONS) => clock.options,
            Some(_) => Default::default(),
            None => crate::world::bn_save::NativeOptions::of_new_world(
                self.map.catalog().options(),
                self.in_wave(crate::world::gates::UI_WORLD_SETUP),
            ),
        }
    }

    pub(in crate::world) fn start_native_evolution(&mut self, clock: NativeEvolution) {
        if let Some(life) = &mut self.lifecycle {
            life.native_evolution = Some(clock);
            if clock.factor > 0 {
                self.advance_native(clock, 0, true);
            }
        }
    }
}

impl Monster<'_> {
    /// Saved BN day on the current species' clock, or -1 before its first roll.
    pub fn native_upgrade_time(&self) -> Option<i32> {
        Some(self.native.as_ref()?.evolution?.upgrade_time)
    }

    /// A species can exhaust its upgrade rolls. The world multiplier
    /// independently controls whether its clock is processed.
    pub fn native_upgrades_enabled(&self) -> bool {
        self.native
            .as_ref()
            .and_then(|m| m.evolution)
            .is_some_and(|e| e.upgrades)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MapSpec, Point, Wave};
    use serde_json::json;
    use std::sync::OnceLock;

    const PUP: Point = Point { x: 3, y: 3 };

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            let rows = json!([
                {"type":"terrain","id":"t_dirt","name":"dirt","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
                {"type":"GENERIC","id":"coin","weight":"1 g","volume":"1 ml"},
                {"type":"MONSTER","id":"dog","hp":10,"speed":100},
                {"type":"MONSTER","id":"pup","hp":20,"speed":100,"upgrades":{"age_grow":1,"into":"dog"}},
                {"type":"MONSTER","id":"boomer","hp":10,"speed":100,"death_function":["BOOMER"]},
                {"type":"MONSTER","id":"fat","hp":20,"speed":100,"upgrades":{"age_grow":1,"into":"boomer"}}
            ]);
            Catalog::from_json(&rows.to_string()).unwrap()
        })
    }

    /// Two creatures with one health point, too few to live on in the next
    /// form. The pup drops a coin, and the world has no room for another one.
    fn yard(seed: u64) -> World<'static> {
        let rows = vec!["........"; 8];
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":rows,"fill_ter":"t_dirt"})).unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), Point { x: 0, y: 0 }).unwrap();
        // A later campaign holds more coins than a test can place.
        w.enable_wave(Wave::of_release("0.209.0").unwrap()).unwrap();
        w.enable_lifecycle(seed).unwrap();
        w.enable_death_effects().unwrap();
        let coin = data().item_kind("coin").unwrap();
        w.place_item(Point { x: 0, y: 7 }, coin, u16::MAX).unwrap();
        for (p, id) in [(PUP, "pup"), (Point { x: 4, y: 3 }, "fat")] {
            w.spawn_monster(p, id).unwrap();
            let actor = w.zombies.last_mut().unwrap();
            actor.hp = 1;
            let native = json!({
                "position":p,"kind":id,"speed":null,"credit":0,
                "mood":{"anger":null,"morale":null,"aggro_character":null,"player_anger":0,"friendly":false},
                "evolution":{"upgrades":true,"upgrade_time":0,"last_updated":0},
                "bleeding":0,"bleed_seconds":0,"stunned":0,"downed":0,"cooldowns":{},"disabled":[],
                "no_extra_death_drops":false,"items":[]
            });
            actor.native = Some(Arc::new(serde_json::from_value(native).unwrap()));
        }
        w.zombies[0].loot = vec![(coin, 1)];
        w
    }

    /// The boomer bursts first and may push the pup to another square. Then
    /// the coin of the pup finds no room, which cancels its change. The pup
    /// must stay the young animal that it was, but where the burst left it
    /// and with the moves that the burst cost, like any other neighbor.
    #[test]
    fn a_cancelled_change_keeps_what_a_burst_did() {
        let clock: NativeEvolution = serde_json::from_value(json!({
            "turn":0,"calendar_start":0,"day_offset":0,"factor":100,"max_iters":5,
            "always_evolve":false,"animal_scaling":0,"season_days":14
        }))
        .unwrap();
        let mut pushed = 0;
        for seed in 0..60 {
            let mut w = yard(seed);
            w.advance_native(clock, 100, true);
            let [pup] = &w.zombies[..] else {
                panic!("{seed}: only the boomer dies")
            };
            assert_eq!((pup.kind.id(), pup.hp), ("pup", 1), "{seed}");
            assert!(pup.move_debt_hundredths() > 0, "{seed}");
            let fate = &w.lifecycle.as_ref().unwrap().zones["valley"].changed;
            assert!(fate.get(&0).map_or(true, |f| f.native_checks.is_empty()));
            pushed += usize::from(pup.position != PUP);
        }
        assert!(pushed > 0);
    }

    /// What: a BN-imported monster's evolution calls `on_monster_try_evolve`:
    /// returning false leaves it unchanged, and returning `{ into = "boomer" }`
    /// transforms it and survives save/restore.
    /// Why: native evolution uses a separate clock from CRT's own evolution.
    /// How: run `advance_native` with a refusal hook and a redirect hook, then
    /// round-trip the redirected world through `snapshot` and `restore_snapshot`.
    #[cfg(feature = "lua")]
    #[test]
    fn a_native_evolution_hook_refuses_and_redirects() {
        use crate::mods::{Calls, Session};
        let clock: NativeEvolution = serde_json::from_value(json!({
            "turn":0,"calendar_start":0,"day_offset":0,"factor":100,"max_iters":5,
            "always_evolve":true,"animal_scaling":0,"season_days":14
        }))
        .unwrap();
        let make = |script: &str| {
            let mut w = yard(1);
            w.wave = Some(Wave::CURRENT);
            w.zombies.truncate(1);
            w.zombies[0].hp = 20;
            w.zombies[0].loot.clear();
            w.lifecycle.as_mut().unwrap().native_evolution = Some(clock);
            w.lua_session = Session::for_test("t", script, Calls::new(true, |_| true));
            w
        };
        let mut refused =
            make("game.add_hook('on_monster_try_evolve', function() return false end)");
        refused.advance_native(clock, 100, true);
        assert_eq!(refused.zombies[0].kind.id(), "pup");

        let redirect =
            "game.add_hook('on_monster_try_evolve', function() return { into = MonsterTypeId.new('boomer') } end)";
        let mut w = make(redirect);
        w.zombies[0]
            .timers
            .start_cooldown(crate::SpecialAttack::Acid, 50);
        w.elapsed_moves = 100;
        w.advance_native(clock, 100, true);
        assert_eq!(w.zombies[0].kind.id(), "boomer");
        assert!(w.zombies[0]
            .special_ready_at(crate::SpecialAttack::Acid)
            .is_none());
        let saved = w.snapshot().unwrap();
        let mut copy = make(redirect);
        copy.restore_snapshot(&saved, |_| unreachable!()).unwrap();
        assert_eq!(copy.zombies[0].kind.id(), "boomer");
        assert_eq!(
            serde_json::to_vec(&copy.snapshot().unwrap()).unwrap(),
            serde_json::to_vec(&saved).unwrap()
        );

        let mut old = make(redirect);
        old.wave = Wave::of_release("0.209.0");
        assert!(old.restore_snapshot(&saved, |_| unreachable!()).is_err());
    }
}
