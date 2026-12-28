//! Rebuild the immutable placement index on each floor. Only the trap campaign
//! binds this data and these definitions, leaving earlier map hashes untouched.
use super::{index, point, Area, Map, State, TrapOutcome, World};
use crate::{fingerprint::Fingerprint, world::items::snapshot::Ids, Catalog};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeMap;

pub(super) fn rules(data: &Catalog, seed: u64) -> Result<u64> {
    let mut rules = Fingerprint::new();
    rules.record(&seed)?;
    for def in data.traps() {
        rules.record(def)?;
        if let Some(id) = def.spell_data.as_ref().and_then(|v| v["id"].as_str()) {
            rules.record(
                &data
                    .spell(id)
                    .map(|spell| (spell, spell.trap_damage(), spell.trap_fire())),
            )?;
            if id == "spell_trap_can_alarm_trigger" {
                rules.record(&data.spell("spell_trap_can_alarm_effect"))?;
            }
        }
        for drop in def.drops.iter().chain(&def.trigger_items) {
            rules.record(&data.item_definition(&drop.item))?;
        }
    }
    for terrain in data.terrains().filter(|t| t.trap.is_some()) {
        rules.record(&(&terrain.id, &terrain.trap))?;
    }
    Ok(rules.finish())
}

impl Area {
    pub(super) fn new(map: &Map) -> Self {
        let mut digest = Fingerprint::new();
        digest
            .record(&map.initial_traps())
            .expect("plain placement data");
        Self {
            layout: digest.finish(),
            known: vec![],
            removed: vec![],
            replaced: vec![],
            installed: vec![],
            defenders: vec![],
            markers: BTreeMap::new(),
            placed: map
                .initial_traps()
                .iter()
                .map(|t| (index(map, t.position), t.id.into()))
                .collect(),
        }
    }

    fn check(&mut self, map: &Map, wheels: bool, world: &World, ids: &mut Ids) -> Result<()> {
        let expected = Self::new(map);
        ensure!(self.layout == expected.layout, "trap layout changed");
        self.placed = expected.placed;
        self.restore_installations(map, world, ids)?;
        ensure!(
            (wheels || self.replaced.is_empty())
                && self.replaced.windows(2).all(|w| w[0].0 < w[1].0),
            "invalid replacement trap list"
        );
        for (key, next) in &self.replaced {
            let Some(old) = self.placed.get_mut(key) else {
                anyhow::bail!("replacement outside trap layout")
            };
            ensure!(
                map.catalog()
                    .trap(old)
                    .and_then(|t| t.vehicle_data.as_ref())
                    .and_then(|v| v.set_trap.as_ref())
                    == Some(next)
                    && map.catalog().trap(next).is_some(),
                "invalid replacement trap"
            );
            old.clone_from(next);
        }
        ensure!(
            self.removed.len() <= self.placed.len()
                && self.removed.windows(2).all(|pair| pair[0] < pair[1])
                && self.removed.iter().all(|key| self.placed.contains_key(key)),
            "invalid or repeated removed trap"
        );
        let built = world.in_wave(crate::world::gates::ITEMS_CONSTRUCTION_SPECIAL);
        let torn = world.in_wave(crate::world::gates::W_CONSOLE_ACTIONS);
        let limit = u32::from(map.width()) * u32::from(map.height());
        for (&key, id) in &self.markers {
            ensure!(
                key < limit
                    && match id.as_str() {
                        "tr_firewood_source" | "tr_practice_target" => built,
                        // What a resonance cascade left.
                        "tr_portal" | "tr_goo" => torn,
                        _ => false,
                    }
                    && map.catalog().trap(id).is_some()
                    && (!self.placed.contains_key(&key)
                        || self.removed.binary_search(&key).is_ok()),
                "invalid construction marker"
            );
        }
        let size = u32::from(map.width()) * u32::from(map.height());
        ensure!(
            self.known.len() <= size as usize
                && self.known.windows(2).all(|pair| pair[0].0 < pair[1].0)
                && self.known.iter().all(|(key, id)| *key < size
                    && self
                        .active(map, point(map, *key))
                        .is_some_and(|def| def.id == *id && !def.always_invisible)),
            "invalid or repeated known trap"
        );
        Ok(())
    }
}

impl World<'_> {
    fn defenders(&self, id: &str) -> Vec<(usize, crate::Point, u64)> {
        let actors = if id == self.active_zone() {
            self.monsters()
        } else {
            &self.zones.parked[id].monsters
        };
        actors
            .iter()
            .filter_map(|m| {
                let (p, at) = Self::hatch_origin(m)?;
                Some((m.spawn_index, p, at))
            })
            .collect()
    }

    pub(in crate::world) fn save_traps(&self) -> Option<State> {
        let mut saved = self.traps.clone()?;
        for (id, area) in &mut saved.areas {
            let map = self.zone_map(id).expect("visited trap area");
            let defenders = self.defenders(id);
            let stale_known = area.known.iter().any(|(key, name)| {
                area.active(map, point(map, *key))
                    .map_or(true, |trap| trap.id != *name)
            });
            if area.defenders != defenders || stale_known {
                let area = std::sync::Arc::make_mut(area);
                area.defenders = defenders;
                // Construction may have replaced an integral terrain trap.
                area.known = std::mem::take(&mut area.known)
                    .into_iter()
                    .filter(|(key, name)| {
                        area.active(map, point(map, *key))
                            .is_some_and(|trap| trap.id == *name)
                    })
                    .collect();
            }
        }
        Some(saved)
    }

    pub(in crate::world) fn restore_traps(
        &mut self,
        saved: Option<&State>,
        ids: &mut Ids,
    ) -> Result<()> {
        ensure!(
            self.trap_rules_hash() == saved.map(|t| t.rules),
            "trap rules changed"
        );
        let Some(mut saved) = saved.cloned() else {
            ensure!(
                !self.combat_report().is_some_and(|log| log
                    .attacks
                    .iter()
                    .any(|a| a.source == crate::AttackSource::Trap)),
                "unexpected trap damage"
            );
            return Ok(());
        };
        ensure!(
            saved
                .areas
                .keys()
                .map(String::as_str)
                .eq(self.visited_zones()),
            "invalid trap floors"
        );
        saved.shovels = self.traps.as_ref().and_then(|s| s.shovels.clone());
        for (id, area) in &mut saved.areas {
            ensure!(
                area.defenders == self.defenders(id)
                    && area
                        .defenders
                        .iter()
                        .all(|(_, p, _)| self.zone_map(id).is_some_and(|m| m.at(*p).is_some())),
                "invalid manhack history"
            );
            std::sync::Arc::make_mut(area).check(
                self.zone_map(id).context("unknown trap floor")?,
                saved.wheels.is_some(),
                self,
                ids,
            )?;
        }
        ensure!(
            saved.utilities.is_some() == self.trap_effects_enabled(),
            "trap effects changed"
        );
        self.check_wheel_state(&saved)?;
        self.check_site_markers(|zone, key| {
            saved.areas.get(zone).is_some_and(|area| {
                area.removed.binary_search(&key).is_err()
                    && area.placed.get(&key).is_some_and(|id| id == super::MARKER)
            })
        })?;
        if let Some(e) = &saved.last {
            let data = self.map.catalog();
            let trap = data.trap(&e.id).context("unknown trap in feedback")?;
            let zone = e.zone.as_deref().unwrap_or(self.active_zone());
            let map = self.zone_map(zone).context("missing trap map")?;
            let cell = map.at(e.position).context("invalid trap position")?;
            let area = saved.areas.get(zone).context("missing trap floor")?;
            let key = index(map, e.position);
            ensure!(
                e.zone.is_some() == e.attempted_from.is_some(),
                "incomplete neighboring trap feedback"
            );
            if let Some(from) = e.attempted_from {
                let [x, y, z] = self
                    .map
                    .absolute_position(from)
                    .context("invalid disarm origin")?;
                let [tx, ty, tz] = map
                    .absolute_position(e.position)
                    .context("invalid disarm target")?;
                ensure!(
                    self.scenario_origin().is_some()
                        && zone != self.active_zone()
                        && tz == z
                        && tx.abs_diff(x).max(ty.abs_diff(y)) == 1
                        && e.monster.is_none()
                        && e.effect.is_none()
                        && matches!(
                            e.outcome,
                            TrapOutcome::Disarmed | TrapOutcome::Failed | TrapOutcome::Misfire
                        )
                        && self.edge_disarm_supported(trap)
                        && cell.terrain.trap.is_none()
                        && area.removed.binary_search(&key).is_ok()
                            == (e.outcome == TrapOutcome::Disarmed
                                || e.outcome == TrapOutcome::Misfire && trap.remove_on_trigger),
                    "invalid neighboring trap feedback"
                );
            }
            use super::TrapEffect::*;
            let fired = matches!(e.outcome, TrapOutcome::Triggered | TrapOutcome::Misfire);
            let valid = match e.effect {
                Some(Teleported | NoLanding | Anchored) => {
                    trap.action == "telepad"
                        && self.trap_effects_enabled()
                        && (e.effect != Some(Anchored) || e.monster.is_none())
                }
                Some(Released | NoRoom) => {
                    self.trap_scripts_enabled() && e.id == "tr_manhack_hatch"
                }
                Some(Shock | NoPower) => self.trap_scripts_enabled() && e.id == "tr_tesla_wire",
                Some(Spray { charges, .. }) => {
                    self.trap_scripts_enabled()
                        && e.id == "tr_sprinkler"
                        && (1..=50).contains(&charges)
                }
                // The flood removes the trap that started it.
                Some(Flooding) => {
                    trap.action == "temple_flood"
                        && e.monster.is_none()
                        && area.removed.binary_search(&key).is_ok()
                }
                Some(RockShift) => trap.action == "temple_toggle" && e.monster.is_none(),
                None => {
                    !fired
                        || !matches!(
                            trap.action.as_str(),
                            "telepad" | "lua" | "temple_flood" | "temple_toggle"
                        )
                        || e.outcome == TrapOutcome::Misfire && trap.action == "lua"
                }
            };
            ensure!(
                valid && (fired || e.effect.is_none()),
                "invalid trap effect"
            );
            // Taking down a construction tries any trap under it, also one
            // that cannot be disarmed otherwise.
            let taken_down = e.zone.is_none() && self.build_site_gone(e.position);
            let count: u32 = trap.drops.iter().map(|d| u32::from(d.quantity)).sum();
            ensure!(
                (area.placed.get(&key) == Some(&e.id)
                    || cell.terrain.trap.as_deref() == Some(&e.id))
                    && (!trap.always_invisible || e.effect == Some(RockShift))
                    && (if e.outcome == TrapOutcome::Disarmed {
                        (self.trap_removable(trap) || taken_down)
                            && area.removed.binary_search(&key).is_ok()
                            && u32::from(e.recovered) == count
                    } else {
                        e.recovered == 0
                            && match e.outcome {
                                TrapOutcome::Spotted => !trap.benign && trap.action != "none",
                                TrapOutcome::Avoided | TrapOutcome::Triggered => {
                                    self.trap_active(trap)
                                }
                                TrapOutcome::Failed | TrapOutcome::Misfire => {
                                    (self.trap_removable(trap) || taken_down) && trap.difficulty > 0
                                }
                                TrapOutcome::Disarmed => unreachable!(),
                            }
                    })
                    && e.monster
                        .as_ref()
                        .map_or(true, |id| e.outcome == TrapOutcome::Triggered
                            && data.monster_definition(id).is_some()),
                "invalid trap feedback"
            );
        }
        self.traps = Some(saved);
        Ok(())
    }
}
