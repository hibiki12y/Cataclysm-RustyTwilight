//! A monster's source slot fixes its kind, stats and pre-rolled death loot.
//! Store only the live changes plus an identity check against regeneration.

use std::{collections::HashSet, sync::Arc};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::super::{carriers::Occupant, items::snapshot::Record, zones::Zone, Monster, World};
use crate::{fingerprint::Fingerprint, map::MapDelta, Catalog, Point, ZombieKind, MOVES_PER_TURN};

/// Follow up to eight single-target `EVOLVE_KILL_STRIKE` upgrades from `source`
/// to confirm `target` is reachable without accepting arbitrary species swaps.
fn valid_evolve_target(
    data: &Catalog,
    source: Option<&crate::MonsterDefinition>,
    target: &str,
) -> bool {
    let mut current = source;
    for _ in 0..8 {
        let Some(def) = current else {
            return false;
        };
        if !def.tactics.declared.contains_key("EVOLVE_KILL_STRIKE") {
            return false;
        }
        let Some(next_id) = def
            .life
            .upgrade
            .as_ref()
            .filter(|u| !u.group)
            .map(|u| u.target.as_str())
        else {
            return false;
        };
        if next_id == target {
            return true;
        }
        current = data.monster_definition(next_id);
    }
    false
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Kind {
    id: String,
    dynamic: bool,
}

impl Kind {
    pub(super) fn save(kind: ZombieKind<'_>) -> Self {
        Self {
            id: kind.id().to_owned(),
            dynamic: matches!(kind, ZombieKind::Dynamic(_)),
        }
    }

    pub(super) fn resolve<'a>(&self, data: &'a Catalog) -> Result<ZombieKind<'a>> {
        if self.dynamic {
            return Ok(ZombieKind::Dynamic(
                &data
                    .monster_definition(&self.id)
                    .context("unknown saved monster")?
                    .id,
            ));
        }
        ZombieKind::ALL
            .into_iter()
            .find(|k| k.id() == self.id)
            .context("unknown fixed monster")
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Actor {
    slot: usize,
    #[serde(default, skip_serializing_if = "super::super::tactics::Timers::empty")]
    timers: super::super::tactics::Timers,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    spell_effects: Vec<crate::SpellStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    summon: Option<super::super::magic::Summon>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hallucination: Option<super::super::hallucinations::Hallucination>,
    kind: Kind,
    rules: u64,
    position: Point,
    hp: u16,
    bleeding: u16,
    bleed_seconds: u32,
    credit: u64,
    last_seen: Option<(Point, u64)>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    drop_state: Option<Vec<crate::character::StartingItem>>,
}

fn fingerprint(actor: &Monster<'_>, data: &Catalog, combat: bool, advanced: bool) -> Result<u64> {
    let loot: Vec<_> = actor
        .loot
        .iter()
        .map(|&(kind, count)| (data.item_id(kind), count))
        .collect();
    let mut hash = Fingerprint::new();
    // Fixed valley actors only use their six base stats in the original
    // mode. A changed dodge value must not invalidate shared-HP saves.
    let def = if combat {
        data.monster_definition(actor.kind.id())
    } else {
        actor.definition
    };
    let detailed = def.filter(|_| combat).map(|d| &d.combat);
    hash.record(&(actor.stats, def, detailed, loot))?;
    if actor.starting_pet {
        hash.record(&"starting_pet")?;
    }
    if actor.mapgen_friendly {
        hash.record(&"mapgen_friendly")?;
    }
    if let Some(pet) = &actor.mission_pet {
        hash.record(pet)?;
    }
    if let Some(native) = &actor.native {
        hash.record(native.as_ref())?;
    }
    if let Some(origin) = &actor.offspring {
        hash.record(origin)?;
    }
    if let Some(origin) = &actor.deployed {
        hash.record(origin)?;
    }
    if advanced {
        for &(item, count) in &actor.held {
            hash.record(&(data.item_id(item), count))?;
        }
    }
    Ok(hash.finish())
}

impl Actor {
    fn save(
        actor: &Monster<'_>,
        data: &Catalog,
        combat: bool,
        advanced: bool,
        drop_state: Option<Vec<crate::character::StartingItem>>,
    ) -> Result<Self> {
        Ok(Self {
            slot: actor.spawn_index,
            timers: actor.timers.clone(),
            spell_effects: actor.spell_effects.clone(),
            summon: actor.summon.clone(),
            hallucination: actor.hallucination.clone(),
            kind: Kind::save(actor.kind),
            rules: fingerprint(actor, data, combat, advanced)?,
            position: actor.position,
            hp: actor.hp,
            bleeding: actor.bleeding,
            bleed_seconds: actor.bleed_seconds,
            credit: actor.credit,
            last_seen: actor.last_seen,
            drop_state,
        })
    }

    fn restore<'a>(
        &self,
        initial: &World<'a>,
        now: u64,
        world: &World<'a>,
        // A wall can stand now where a creature in a carrier was caught.
        carried: bool,
    ) -> Result<Monster<'a>> {
        let combat = world.combat_enabled();
        let tactics = world.monster_tactics_enabled();
        let advanced = world.advanced_tactics_enabled();
        let effects = world.combat_effects_enabled();
        let gait = world.in_wave(super::super::gates::COMBAT_MONSTER_GAIT);
        let data = initial.map.catalog();
        let index = initial
            .zombies
            .binary_search_by_key(&self.slot, |m| m.spawn_index)
            .ok()
            .context("unknown monster slot")?;
        let source = &initial.zombies[index];
        // A creature that goo or glow changed is built from its source again.
        let reshaped = match self.timers.goo {
            Some(change) => {
                ensure!(
                    world.in_wave(super::super::gates::COMBAT_STRANGE_TRAPS),
                    "unexpected trap change of a monster"
                );
                let mut actor = source.clone();
                actor.reshape(data, change)?;
                Some(actor)
            }
            None => None,
        };
        let source = reshaped.as_ref().unwrap_or(source);
        // A creature morphed or sped up by a swarm attack is rebuilt from its source.
        let swarmed = match self.timers.state.swarm.as_deref() {
            Some(change) if change.morph.is_some() || change.speed.is_some() => {
                ensure!(
                    world.in_wave(super::super::gates::COMBAT_SWARM_ATTACKS),
                    "unexpected swarm change of a monster"
                );
                let mut actor = source.clone();
                if let Some(id) = change.morph.as_deref() {
                    ensure!(
                        super::super::tactics::swarm::is_allowed_morph(id),
                        "invalid swarm morph target {id}"
                    );
                    let def = data
                        .monster_definition(id)
                        .context("missing swarm morph target")?;
                    actor.transform(def);
                }
                if let Some(speed) = change.speed {
                    ensure!(speed > 0, "a monster without speed");
                    actor.stats.speed = speed;
                }
                Some(actor)
            }
            _ => None,
        };
        let source = swarmed.as_ref().unwrap_or(source);
        ensure!(
            super::super::dogs::PlayTask::can_replace(
                source.timers.pet_play,
                self.timers.pet_play,
                now
            ),
            "changed initial pet activity"
        );
        let kind = self.kind.resolve(data)?;
        let dogthing_morph = self.timers.dogthing
            && world.in_wave(super::super::gates::COMBAT_UNCANNY_ATTACKS)
            && source.kind.id() == "mon_dog_thing"
            && kind.id() == "mon_headless_dog_thing";
        let transforms = usize::from(self.timers.boss_form.is_some())
            + usize::from(self.timers.evolved_form.is_some())
            + usize::from(self.timers.grown_form.is_some())
            + usize::from(self.timers.dogthing);
        ensure!(transforms <= 1, "invalid monster transformation");
        let transformed = if let Some(target) = self.timers.boss_form.as_deref() {
            ensure!(
                world.in_wave(crate::world::gates::COMBAT_BOSS_POWERS)
                    && matches!(target, "mon_zombie_dancer" | "mon_zombie_hulk")
                    && world.monster_definition(source.kind).is_some_and(|def| {
                        def.species.contains("ZOMBIE") && def.id != "mon_zombie_jackson"
                    }),
                "invalid boss transformation"
            );
            let def = data
                .monster_definition(target)
                .context("unknown boss transformation")?;
            let mut next = source.clone();
            next.transform(def);
            next.timers.boss_form = Some(target.to_owned());
            Some(next)
        } else if let Some(target) = self.timers.evolved_form.as_deref() {
            ensure!(
                world.in_wave(crate::world::gates::COMBAT_SUPPORT_ATTACKS)
                    && valid_evolve_target(data, source.definition, target),
                "invalid evolved transformation"
            );
            let def = data
                .monster_definition(target)
                .context("unknown evolved transformation")?;
            let mut next = source.clone();
            next.transform(def);
            next.timers.evolved_form = Some(target.to_owned());
            Some(next)
        } else if let Some(target) = self.timers.grown_form.as_deref() {
            ensure!(
                super::super::tactics::plants::valid_grown_form(world, source.kind.id(), target),
                "invalid growth transformation"
            );
            let def = data
                .monster_definition(target)
                .context("unknown growth transformation")?;
            let mut next = source.clone();
            next.transform(def);
            next.timers.grown_form = Some(target.to_owned());
            Some(next)
        } else if dogthing_morph {
            let def = data
                .monster_definition("mon_headless_dog_thing")
                .context("missing mon_headless_dog_thing")?;
            let mut next = source.clone();
            next.transform(def);
            Some(next)
        } else {
            None
        };
        let active = transformed.as_ref().unwrap_or(source);
        ensure!(
            (!self.timers.dogthing || dogthing_morph)
                && kind == active.kind
                && fingerprint(active, data, combat, advanced)? == self.rules,
            "monster rules changed"
        );
        ensure!(
            !self.timers.disarmed || !source.held.is_empty(),
            "invalid disarmed monster"
        );
        self.timers.validate(
            data.monster_definition(active.kind.id()),
            now,
            tactics,
            advanced,
            effects,
            &initial.map,
        )?;
        let cell = initial
            .map
            .at(self.position)
            .context("monster outside zone")?;
        // A creature of a BN save can stand inside the rock of the temple.
        let entombed = world.in_wave(crate::world::gates::COMBAT_TEMPLE_TRAPS)
            && crate::world::traps::temple_rock(cell);
        let debug_spawned = world.debug_menu_unlocked() && source.spawn_index >= 0xE000_0000;
        ensure!(
            carried
                || entombed
                || debug_spawned
                || if gait {
                    initial.map.perch(self.position)
                } else {
                    initial.map.standing_cost(self.position).is_some()
                        && active
                            .definition
                            .map_or(true, |def| def.allows_water_depth(cell))
                },
            "invalid monster position"
        );
        ensure!(
            self.hp > 0 && self.hp <= active.max_hp_after_training(self.timers.pet_training),
            "invalid monster health"
        );
        let rule = data.injury_rules();
        ensure!(
            (self.bleeding == 0) == (self.bleed_seconds == 0)
                && self.bleeding <= u16::from(rule.bleed_max_intensity)
                && (rule.bleed_max_seconds == 0 || self.bleed_seconds <= rule.bleed_max_seconds),
            "invalid monster bleeding"
        );
        // One step cannot cost more than a maximum-cost diagonal. Credit
        // always falls below the cost of the next action after a live turn.
        // A swimming step of the new rules is not halved.
        let factor = if gait { 100 } else { 71 };
        let max_credit = u64::from(u16::MAX) * factor * u64::from(MOVES_PER_TURN);
        ensure!(self.credit <= max_credit, "invalid monster move credit");
        if let Some((point, until)) = self.last_seen {
            ensure!(
                initial.map.at(point).is_some()
                    && until <= now.saturating_add(5 * u64::from(MOVES_PER_TURN)),
                "invalid monster memory"
            );
        }
        Ok(Monster {
            timers: self.timers.clone(),
            spell_effects: self.spell_effects.clone(),
            position: self.position,
            hp: self.hp,
            bleeding: self.bleeding,
            bleed_seconds: self.bleed_seconds,
            credit: self.credit,
            last_seen: self.last_seen,
            ..active.clone()
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Area {
    pub(super) id: String,
    map: MapDelta,
    player: Point,
    charger: Option<Point>,
    paused_at: u64,
    unplaced: u64,
    monsters: Vec<Actor>,
    /// Creatures of this zone that are inside carriers, by their slot.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    contained: Vec<Contained>,
    ground: Vec<Record>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Contained {
    carrier: u64,
    caught_at: u64,
    actor: Actor,
}

impl Area {
    pub(super) fn save(w: &World<'_>, id: &str) -> Result<Self> {
        let parked = w.zones.parked.get(id);
        let (map, player, charger, paused_at, unplaced, monsters) = match parked {
            Some(z) => (
                &z.map,
                z.player,
                z.charger,
                z.paused_at,
                z.unplaced,
                &z.monsters,
            ),
            None => (
                &w.map,
                w.player,
                w.charger,
                w.elapsed_moves,
                w.unplaced_monsters,
                &w.zombies,
            ),
        };
        let mut contained = w
            .carriers
            .iter()
            .filter(|(_, o)| o.zone == id)
            .map(|(&carrier, o)| {
                Ok(Contained {
                    carrier,
                    caught_at: o.caught_at,
                    actor: Actor::save(
                        &o.actor,
                        map.catalog(),
                        w.combat_enabled(),
                        w.advanced_tactics_enabled(),
                        w.drop_state_for(id, o.actor.spawn_index).map(<[_]>::to_vec),
                    )?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        contained.sort_by_key(|c| c.actor.slot);
        Ok(Self {
            id: id.to_owned(),
            contained,
            map: map.delta(),
            player,
            charger,
            paused_at,
            unplaced,
            monsters: monsters
                .iter()
                .map(|m| {
                    Actor::save(
                        m,
                        map.catalog(),
                        w.combat_enabled(),
                        w.advanced_tactics_enabled(),
                        w.drop_state_for(id, m.spawn_index).map(<[_]>::to_vec),
                    )
                })
                .collect::<Result<_>>()?,
            ground: w.save_ground(parked.map(|z| &z.ground)),
        })
    }

    pub(super) fn restore<'a>(
        &self,
        mut initial: World<'a>,
        world: &mut World<'a>,
        ids: &mut super::Ids,
        bursts: &mut u64,
        active: bool,
    ) -> Result<Zone<'a>> {
        ensure!(
            std::ptr::eq(initial.map.catalog(), world.map.catalog())
                && initial.elapsed_moves == 0
                && initial.zones.parked.is_empty(),
            "expected an initial zone with the same catalog"
        );
        ensure!(
            self.paused_at <= world.elapsed_moves
                && (!active || self.paused_at == world.elapsed_moves),
            "invalid zone clock"
        );
        world.restore_site_edits(&self.id, &mut initial.map, self.paused_at)?;
        world.restore_spell_terrain(&self.id, &mut initial.map, self.paused_at)?;
        world.finish_site_restore(&self.id, &initial.map, self.paused_at)?;
        initial.map.restore_delta(&self.map)?;
        // The snapshot holds every phantasm that is left, imported ones too.
        initial.zombies.retain(|m| !m.is_hallucination());
        if world.debug_menu_unlocked() {
            initial
                .zombies
                .retain(|m| !world.debug_cleared_slot(&self.id, m.spawn_index));
        }
        // The event corroborates the site edit on restore. Navigation copies
        // deliberately omit statistics and only need the verified tile.
        ensure!(
            world.stands_or_rides(&initial.map, self.player)
                || world.may_hover(&initial.map, self.player)
                || !active && world.is_bare_floor(&self.id)
                || world.between_bars(&initial.map, self.player)
                || world.debug_menu_unlocked()
                || world.on_exhumed_grave(&self.id, &initial.map, self.player)
                    && world.statistics().is_some_and(|stats| {
                        stats.rows().any(|(event, count)| {
                            *event == crate::world::statistics::Happening::ExhumesGrave && count > 0
                        })
                    }),
            "invalid zone starting point"
        );
        ensure!(
            self.charger == initial.charger && self.unplaced == initial.unplaced_monsters,
            "zone setup changed"
        );
        let real = |a: &&Actor| {
            a.summon.is_none()
                && a.hallucination.is_none()
                && world.debug_spawned_slot(&self.id, a.slot).is_none()
        };
        let caught = self.contained.iter().map(|c| &c.actor);
        let mut caught_slots = std::collections::BTreeSet::new();
        for a in caught.clone() {
            if a.summon.is_none() && a.hallucination.is_none() {
                ensure!(
                    caught_slots.insert(a.slot),
                    "duplicate contained monster slot"
                );
            }
        }
        let map_slots: std::collections::BTreeSet<_> = self
            .monsters
            .iter()
            .filter(|a| a.summon.is_none() && a.hallucination.is_none())
            .map(|a| a.slot)
            .collect();
        ensure!(
            self.monsters
                .iter()
                .chain(caught.clone())
                .filter(real)
                .count()
                <= initial.zombies.len(),
            "too many monsters"
        );
        *bursts += world.restore_population(
            &self.id,
            &mut initial,
            self.paused_at,
            map_slots.iter().chain(caught_slots.iter()).copied(),
            &caught_slots,
            &map_slots,
        )?;
        let mut previous = None;
        let mut occupied = HashSet::new();
        let mut monsters = Vec::new();
        for actor in &self.monsters {
            ensure!(
                previous.map_or(true, |slot| slot < actor.slot)
                    && occupied.insert(actor.position)
                    && (actor.position == self.player)
                        == (active && world.ridden_slot() == Some(actor.slot)),
                "duplicate or unsorted monster"
            );
            ensure!(
                !(actor.summon.is_some() && actor.hallucination.is_some()),
                "summon cannot be a hallucination"
            );
            if let Some(summon) = &actor.summon {
                let restored =
                    world.restore_summon(summon, actor.position, actor.slot, self.paused_at)?;
                ensure!(
                    initial
                        .zombies
                        .last()
                        .map_or(true, |m| m.spawn_index < actor.slot),
                    "duplicate summoned slot"
                );
                initial.zombies.push(restored);
            }
            if let Some(hallu) = &actor.hallucination {
                let restored = world.restore_hallucination(
                    hallu,
                    actor.position,
                    actor.slot,
                    self.paused_at,
                )?;
                ensure!(
                    initial
                        .zombies
                        .last()
                        .map_or(true, |m| m.spawn_index < actor.slot),
                    "duplicate hallucination slot"
                );
                initial.zombies.push(restored);
            }
            if let Some(spec) = world.debug_spawned_slot(&self.id, actor.slot) {
                let restored = world.restore_debug_monster(spec)?;
                let pos = initial
                    .zombies
                    .partition_point(|m| m.spawn_index < actor.slot);
                ensure!(
                    initial
                        .zombies
                        .get(pos)
                        .map_or(true, |m| m.spawn_index != actor.slot),
                    "duplicate debug monster slot"
                );
                initial.zombies.insert(pos, restored);
            }
            ensure!(
                actor.timers.webbed <= 3
                    && (actor.timers.webbed == 0 || world.web_fields_enabled()),
                "invalid monster webbing"
            );
            ensure!(
                actor.timers.foam_slow == 0 || world.combat_tools_enabled(),
                "invalid monster foam slow"
            );
            ensure!(
                actor.timers.script_values.is_empty()
                    || (world.in_wave(super::super::gates::LUA_LIVE_API)
                        && super::super::tactics::valid_script_values(&actor.timers.script_values)),
                "invalid monster script values"
            );
            world.validate_spell_effects(&actor.spell_effects, false)?;
            let restored = actor.restore(&initial, self.paused_at, world, false)?;
            #[cfg(feature = "lua")]
            {
                let scripted = restored.definition.filter(|def| {
                    world
                        .lua_session
                        .as_ref()
                        .is_some_and(|s| s.handles_ai(def))
                });
                ensure!(
                    scripted.is_none() || restored.credit < 10_000,
                    "invalid Lua action credit"
                );
                if let Some(state) = &restored.timers.lua {
                    let def = scripted.context("unexpected Lua actor state")?;
                    state.validate(&def.lua_ai, self.paused_at)?;
                    if def.id == "mon_lua_dancer" {
                        state.validate_dance_anchor(&initial.map)?;
                    }
                }
            }
            world.validate_restored(&restored, &initial.map, self.paused_at)?;
            if let Some(items) = &actor.drop_state {
                restore_drop_state(world, &self.id, actor.slot, items)?;
            }
            monsters.push(restored);
            previous = Some(actor.slot);
        }
        self.restore_contained(&initial, world, &occupied_slots(&monsters))?;
        let ground = world.restore_ground(&self.ground, &initial.map, ids)?;
        Ok(Zone {
            map: initial.map,
            player: self.player,
            ground,
            monsters,
            unplaced: self.unplaced,
            charger: self.charger,
            paused_at: self.paused_at,
        })
    }

    /// The creatures in carriers get the checks of the others, at the clock of
    /// their catch.
    fn restore_contained<'a>(
        &self,
        initial: &World<'a>,
        world: &mut World<'a>,
        live: &HashSet<usize>,
    ) -> Result<()> {
        let mut previous = None;
        for saved in &self.contained {
            let actor = &saved.actor;
            ensure!(
                previous.map_or(true, |slot| slot < actor.slot) && !live.contains(&actor.slot),
                "duplicate or unsorted creature in a carrier"
            );
            previous = Some(actor.slot);
            // Before 0.219.0 a hallucination could be caught. It is gone now.
            if actor.hallucination.is_some() {
                continue;
            }
            ensure!(
                saved.caught_at <= self.paused_at
                    && actor.summon.is_none()
                    && actor.timers.webbed <= 3
                    && (actor.timers.webbed == 0 || world.web_fields_enabled())
                    && (actor.timers.foam_slow == 0 || world.combat_tools_enabled()),
                "invalid creature in a carrier"
            );
            ensure!(
                actor.timers.script_values.is_empty()
                    || (world.in_wave(super::super::gates::LUA_LIVE_API)
                        && super::super::tactics::valid_script_values(&actor.timers.script_values)),
                "invalid creature script values"
            );
            world.validate_spell_effects(&actor.spell_effects, false)?;
            let restored = actor.restore(initial, saved.caught_at, world, true)?;
            world.validate_restored(&restored, &initial.map, saved.caught_at)?;
            if let Some(items) = &actor.drop_state {
                restore_drop_state(world, &self.id, actor.slot, items)?;
            }
            let occupant = Occupant {
                zone: self.id.clone(),
                caught_at: saved.caught_at,
                actor: restored,
            };
            ensure!(
                Arc::make_mut(&mut world.carriers)
                    .insert(saved.carrier, occupant)
                    .is_none(),
                "two creatures in one carrier"
            );
        }
        Ok(())
    }
}

fn restore_drop_state(
    world: &mut World<'_>,
    zone: &str,
    slot: usize,
    items: &[crate::character::StartingItem],
) -> Result<()> {
    ensure!(
        world.in_wave(super::super::gates::ITEMS_DEATH_LOOT),
        "death loot state requires its rule wave"
    );
    world.validate_drop_state(items)?;
    Arc::make_mut(&mut world.drop_states).insert((zone.to_owned(), slot), items.to_vec());
    Ok(())
}

fn occupied_slots(monsters: &[Monster<'_>]) -> HashSet<usize> {
    monsters.iter().map(|m| m.spawn_index).collect()
}

impl<'a> World<'a> {
    /// The checks of one restored creature on its map at its clock.
    fn validate_restored(
        &self,
        restored: &Monster<'a>,
        map: &crate::map::Map<'a>,
        now: u64,
    ) -> Result<()> {
        // First, because the checks below add it to imported countdowns.
        let held = restored.timers.held;
        ensure!(
            held == 0 || self.carriers_possible() && held <= self.elapsed_moves,
            "invalid time inside a carrier"
        );
        restored.timers.state.validate(self, map, restored, now)?;
        self.validate_pet_orders(restored)?;
        self.validate_gun_clocks(restored, now)?;
        if !(self.debug_is_friendly_spawn(restored.spawn_index)
            && restored.timers.friendly_until == Some(u64::MAX))
        {
            self.validate_friendship(restored, now)?;
        }
        self.validate_burning(restored, now)?;
        self.validate_emits(restored, now)?;
        self.validate_pet_bond(restored)?;
        self.validate_pet_play(restored)?;
        self.validate_pet_training(restored)?;
        self.validate_mount_wait(restored)?;
        self.validate_allegiance(restored)?;
        self.validate_thrall(restored)?;
        self.validate_struck(restored, now)?;
        self.validate_marked(restored, now)?;
        self.validate_robot_ammo(restored)
    }
}
