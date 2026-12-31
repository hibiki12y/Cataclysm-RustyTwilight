//! Validate sparse observations against regenerated geometry and rebuild the
//! derived illumination, sound paths and scent gradient only after validation.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use unicode_width::UnicodeWidthChar;

use super::{kinds::kinds_fit, points, Kind, Senses, Trace, MAX_NOISES};
use crate::{fingerprint::Fingerprint, World};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct SenseSave {
    rules: u64,
    light_on: bool,
    battery_moves: u32,
    /// What the squares of the memory name by number.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    kinds: Vec<Kind>,
    zones: BTreeMap<String, Trace>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    scouted: Vec<super::scouted::SeenArea>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    passages: Vec<super::passages::Passage>,
    /// Written only with the rules of imported map memory.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    notes: Vec<super::OvermapNote>,
    /// Loudest sound heard during the last action (`SM_ACTION_SOUND`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    action_sound: Option<(u64, u8)>,
}

impl World<'_> {
    /// The rules of the body's senses, which only new campaigns bind.
    fn hash_body_rules(&self, hash: &mut Fingerprint) -> Result<()> {
        let data = self.map.catalog();
        data.check_mutation_traits()?;
        hash.update(b"keen-senses");
        for m in data.mutations() {
            let t = &m.traits;
            if t.values.ugliness != 0
                || t.values.scent_modifier != 1.
                || t.scent_intensity.is_some()
                || t.scent_mask.is_some()
                || t.scent_type.is_some()
                || !t.special_vision.is_empty()
            {
                hash.record(&(
                    &m.id,
                    t.values.ugliness,
                    t.values.scent_modifier,
                    t.scent_intensity,
                    t.scent_mask,
                    &t.scent_type,
                    &t.special_vision,
                ))?;
            }
        }
        hash.record(&data.scent_types)?;
        for (id, hearing) in data.hearing_gear() {
            hash.record(&(id, hearing))?;
        }
        Ok(())
    }

    /// Keep rules that affect only perception out of legacy fingerprints.
    fn sense_rules(&self, s: &Senses) -> Result<u64> {
        let mut hash = Fingerprint::new();
        hash.record(&s.calendar)?;
        if let Some(lights) = &s.passive {
            hash.update(b"passive-lights");
            let rules: BTreeMap<_, _> = lights
                .kinds
                .iter()
                .map(|(&kind, &power)| (self.item_id(kind), power))
                .collect();
            hash.record(&rules)?;
        }
        if s.layered {
            hash.update(b"layered-floors");
            if !s.passages.is_empty() {
                hash.record(&s.passages)?;
            }
        }
        let keen = self.in_wave(crate::world::gates::SM_SENSES);
        if keen {
            self.hash_body_rules(&mut hash)?;
        }
        let mut definitions = BTreeMap::new();
        let mut actors = BTreeSet::new();
        for id in self.visited_zones() {
            let map = self.zone_map(id).context("missing perception map")?;
            for p in points(map) {
                let tile = map.at(p).expect("zone tile");
                definitions.insert((false, &tile.terrain.id), tile.terrain);
                if let Some(f) = tile.furniture {
                    definitions.insert((true, &f.id), f);
                }
            }
            let monsters = self
                .zones
                .parked
                .get(id)
                .map_or(&self.zombies, |z| &z.monsters);
            actors.extend(monsters.iter().map(|m| m.kind.id()));
        }
        for (key, d) in definitions {
            hash.record(&(key, d.light_emitted, &d.roof, d.symbol, d.cost, &d.flags))?;
        }
        for id in actors {
            if keen {
                let def = self.map.catalog().monster_definition(id);
                hash.record(&def.map(|d| (&d.species, &d.scents_tracked, &d.scents_ignored)))?;
            }
            hash.record(&(
                id,
                self.map
                    .catalog()
                    .monster_definition(id)
                    .map(|d| (d.vision_day, &d.flags)),
            ))?;
        }
        Ok(hash.finish())
    }

    pub(in crate::world) fn save_senses(&self) -> Result<Option<SenseSave>> {
        let Some(s) = &self.senses else {
            return Ok(None);
        };
        let life = s.trail_life;
        let mut zones: BTreeMap<_, _> = s
            .parked
            .iter()
            .map(|(id, trace)| (id.clone(), trace.as_ref().clone()))
            .collect();
        if s.layered {
            // Suspended maps never gain new scent. Their old trails and
            // transitory echoes need not make a long trip into the next save.
            for trace in zones.values_mut() {
                trace
                    .sounds
                    .retain(|n| self.elapsed_moves.saturating_sub(n.at) < super::ACOUSTIC_WINDOW);
                trace
                    .trail
                    .retain(|_, at| super::age(self.elapsed_moves, *at) < life);
            }
        }
        zones.insert(self.active_zone().to_owned(), s.here.clone());
        Ok(Some(SenseSave {
            rules: self.sense_rules(s)?,
            light_on: s.light_on,
            battery_moves: s.battery_moves,
            kinds: s.kinds.as_deref().cloned().unwrap_or_default(),
            zones,
            scouted: s
                .scouted
                .iter()
                .map(|(&origin, trace)| super::scouted::SeenArea {
                    origin,
                    memory: trace.memory.clone(),
                    kinds: trace.kinds.clone(),
                    vehicles: trace.vehicles.clone(),
                })
                .collect(),
            passages: s.passages.clone(),
            notes: s.notes.clone(),
            action_sound: s
                .action_sound
                .filter(|_| self.in_wave(crate::world::gates::SM_ACTION_SOUND)),
        }))
    }

    pub(in crate::world) fn restore_senses(&mut self, saved: Option<&SenseSave>) -> Result<()> {
        let Some(saved) = saved else { return Ok(()) };
        // The scent spreads again below, with the strength of this survivor.
        let own = self.own_scent();
        let keen = self.keen_senses();
        let mut s = self.senses.take().context("perception disabled")?;
        if keen {
            s.own_scent = own;
            s.trail_life = super::KEEN_TRAIL;
        }
        self.validate_passages(
            &saved.passages,
            s.layered,
            self.in_wave(crate::world::gates::ITEMS_CONSTRUCTION_LEVELS_RAMPS),
        )?;
        self.check_notes(&saved.notes)?;
        self.check_kinds(&saved.kinds)?;
        if let Some(kinds) = &mut s.kinds {
            *kinds = Arc::new(saved.kinds.clone());
        }
        s.scouted = self.restore_scouted(&saved.scouted, saved.kinds.len())?;
        s.notes.clone_from(&saved.notes);
        s.passages.clone_from(&saved.passages);
        ensure!(
            saved.rules == self.sense_rules(&s)?,
            "saved perception rules changed"
        );
        ensure!(
            saved
                .zones
                .keys()
                .map(String::as_str)
                .eq(self.visited_zones()),
            "invalid remembered zones"
        );
        for (id, trace) in &saved.zones {
            let map = self.zone_map(id).context("missing remembered zone")?;
            let size = u32::from(map.width()) * u32::from(map.height());
            let now = self
                .zones
                .parked
                .get(id)
                .map_or(self.elapsed_moves, |z| z.paused_at);
            ensure!(
                trace
                    .memory
                    .iter()
                    .all(|(&i, &c)| i < size && !c.is_control() && c.width() == Some(1)),
                "invalid map memory"
            );
            ensure!(kinds_fit(trace, saved.kinds.len()), "invalid map memory");
            self.check_remembered_vehicles(&trace.vehicles, &trace.memory, size)?;
            ensure!(
                trace.trail.iter().all(|(&i, &at)| i < size && at <= now),
                "invalid scent trail"
            );
            ensure!(
                trace.sounds.len() <= MAX_NOISES
                    && trace.sounds.iter().all(|n| {
                        let after_departure = n.at <= self.elapsed_moves
                            && s.passages.iter().any(|l| l.leads_to_square(id, n.position));
                        (n.at <= now || after_departure)
                            && n.volume > 0
                            && map.at(n.position).is_some()
                            && n.maker
                                .as_deref()
                                .map_or(true, |m| self.mood_enabled() && self.known_faction(m))
                    }),
                "invalid sound"
            );
            ensure!(
                self.valid_footfalls(&trace.steps, map, now),
                "invalid heard step"
            );
            if id == self.active_zone() {
                s.here = trace.clone();
            } else {
                s.parked.insert(id.clone(), Arc::new(trace.clone()));
            }
        }
        ensure!(
            saved.battery_moves <= super::LAMP_CAPACITY
                && (!saved.light_on || saved.battery_moves > 0),
            "invalid lamp charge"
        );
        if s.lamp {
            s.battery_moves = saved.battery_moves;
            s.light_on = saved.light_on;
        }
        ensure!(
            saved
                .action_sound
                .map_or(true, |(at, v)| at <= self.elapsed_moves && v > 0),
            "invalid action sound"
        );
        s.action_sound = saved
            .action_sound
            .filter(|_| self.in_wave(crate::world::gates::SM_ACTION_SOUND));
        s.rebuild(&self.map, self.player, self.elapsed_moves);
        self.senses = Some(s);
        self.observe_without_vehicles();
        Ok(())
    }
}
