//! Validate sparse observations against regenerated geometry and rebuild the
//! derived illumination, sound paths and scent gradient only after validation.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use unicode_width::UnicodeWidthChar;

use super::{
    kinds::kinds_fit, kinds_pack, memory_rle, points, Kind, Kinds, Noise, Senses, Trace, MAX_NOISES,
};
use crate::{fingerprint::Fingerprint, World};

/// Wire form of [`Trace`]. Legacy waves emit `memory` and `kinds`;
/// `SENSES_MEMORY_RLE` saves emit delta-RLE `memory_runs` when non-empty
/// (keeping `memory: {}` when empty for backward compatibility with older
/// assertions); `SENSES_KINDS_PACK` saves emit `kinds_b64` when non-empty.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedTrace {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    memory: Option<BTreeMap<u32, char>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    memory_runs: Vec<memory_rle::Run>,
    #[serde(default, skip_serializing_if = "Kinds::is_empty")]
    kinds: Kinds,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kinds_b64: Option<String>,
    trail: BTreeMap<u32, u64>,
    sounds: Vec<Noise>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    steps: Vec<super::footfalls::Footfall>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    vehicles: BTreeMap<u32, super::RememberedVehicle>,
}

impl SavedTrace {
    fn from_trace(trace: &Trace, compact_memory: bool, compact_kinds: bool) -> Self {
        let (memory, memory_runs) = if compact_memory && !trace.memory.is_empty() {
            (None, memory_rle::encode(&trace.memory))
        } else {
            (Some(trace.memory.clone()), Vec::new())
        };
        let (kinds, kinds_b64) = pack_kinds(&trace.kinds, compact_kinds);
        Self {
            memory,
            memory_runs,
            kinds,
            kinds_b64,
            trail: trace.trail.clone(),
            sounds: trace.sounds.clone(),
            steps: trace.steps.clone(),
            vehicles: trace.vehicles.clone(),
        }
    }

    fn to_trace(&self, allow_rle: bool, allow_kinds_pack: bool) -> Result<Trace> {
        let memory = decode_memory(&self.memory, &self.memory_runs, allow_rle)?;
        let kinds = decode_kinds(&self.kinds, self.kinds_b64.as_deref(), allow_kinds_pack)?;
        Ok(Trace {
            memory,
            kinds,
            trail: self.trail.clone(),
            sounds: self.sounds.clone(),
            steps: self.steps.clone(),
            vehicles: self.vehicles.clone(),
        })
    }
}

/// Wire form of [`super::scouted::SeenArea`] supporting legacy, RLE memory, and packed kinds.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedSeenArea {
    origin: [i32; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    memory: Option<BTreeMap<u32, char>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    memory_runs: Vec<memory_rle::Run>,
    #[serde(default, skip_serializing_if = "Kinds::is_empty")]
    kinds: Kinds,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kinds_b64: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    vehicles: BTreeMap<u32, super::RememberedVehicle>,
}

impl SavedSeenArea {
    fn from_area(
        origin: [i32; 3],
        trace: &Trace,
        compact_memory: bool,
        compact_kinds: bool,
    ) -> Self {
        let (memory, memory_runs) = if compact_memory && !trace.memory.is_empty() {
            (None, memory_rle::encode(&trace.memory))
        } else {
            (Some(trace.memory.clone()), Vec::new())
        };
        let (kinds, kinds_b64) = pack_kinds(&trace.kinds, compact_kinds);
        Self {
            origin,
            memory,
            memory_runs,
            kinds,
            kinds_b64,
            vehicles: trace.vehicles.clone(),
        }
    }

    fn to_area(&self, allow_rle: bool, allow_kinds_pack: bool) -> Result<super::scouted::SeenArea> {
        let memory = decode_memory(&self.memory, &self.memory_runs, allow_rle)?;
        let kinds = decode_kinds(&self.kinds, self.kinds_b64.as_deref(), allow_kinds_pack)?;
        Ok(super::scouted::SeenArea {
            origin: self.origin,
            memory,
            kinds,
            vehicles: self.vehicles.clone(),
        })
    }
}

fn pack_kinds(kinds: &Kinds, compact: bool) -> (Kinds, Option<String>) {
    if compact && !kinds.is_empty() {
        (Kinds::default(), Some(kinds_pack::encode(kinds)))
    } else {
        (kinds.clone(), None)
    }
}

fn decode_kinds(kinds: &Kinds, packed: Option<&str>, allow_pack: bool) -> Result<Kinds> {
    if let Some(encoded) = packed {
        ensure!(allow_pack, "packed remembered kinds need newer rules");
        ensure!(kinds.is_empty(), "invalid remembered kinds");
        kinds_pack::decode(encoded)
    } else {
        Ok(kinds.clone())
    }
}

fn decode_memory(
    memory: &Option<BTreeMap<u32, char>>,
    runs: &[memory_rle::Run],
    allow_rle: bool,
) -> Result<BTreeMap<u32, char>> {
    if !runs.is_empty() {
        ensure!(allow_rle, "compact map memory needs newer rules");
        ensure!(memory.is_none(), "invalid map memory");
        memory_rle::decode(runs)
    } else {
        memory.clone().context("missing map memory")
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct SenseSave {
    rules: u64,
    light_on: bool,
    battery_moves: u32,
    /// What the squares of the memory name by number.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    kinds: Vec<Kind>,
    zones: BTreeMap<String, SavedTrace>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    scouted: Vec<SavedSeenArea>,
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
        let compact = self.in_wave(crate::world::gates::SENSES_MEMORY_RLE);
        let compact_kinds = self.in_wave(crate::world::gates::SENSES_KINDS_PACK);
        let saved_zones = zones
            .into_iter()
            .map(|(id, trace)| (id, SavedTrace::from_trace(&trace, compact, compact_kinds)))
            .collect();
        Ok(Some(SenseSave {
            rules: self.sense_rules(s)?,
            light_on: s.light_on,
            battery_moves: s.battery_moves,
            kinds: s.kinds.as_deref().cloned().unwrap_or_default(),
            zones: saved_zones,
            scouted: s
                .scouted
                .iter()
                .map(|(&origin, trace)| {
                    SavedSeenArea::from_area(origin, trace, compact, compact_kinds)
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
        let allow_rle = self.in_wave(crate::world::gates::SENSES_MEMORY_RLE);
        let allow_kinds_pack = self.in_wave(crate::world::gates::SENSES_KINDS_PACK);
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
        let scouted: Vec<_> = saved
            .scouted
            .iter()
            .map(|area| area.to_area(allow_rle, allow_kinds_pack))
            .collect::<Result<_>>()?;
        s.scouted = self.restore_scouted(&scouted, saved.kinds.len())?;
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
        for (id, saved_trace) in &saved.zones {
            let trace = saved_trace.to_trace(allow_rle, allow_kinds_pack)?;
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
            ensure!(kinds_fit(&trace, saved.kinds.len()), "invalid map memory");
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
                s.here = trace;
            } else {
                s.parked.insert(id.clone(), Arc::new(trace));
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks: `SavedTrace` emits legacy `memory`/`kinds` when compact flags
    /// are false, emits `memory_runs`/`kinds_b64` (omitting legacy fields) when
    /// true and non-empty, omits both when empty, and rejects compacted fields
    /// on legacy waves or mixed legacy+compact representations.
    /// Why: multi-zone pioneer saves spend ~79% of bytes on `memory` + `kinds`.
    #[test]
    fn saved_trace_supports_legacy_and_rle_memory() {
        let mut trace = Trace::default();
        let empty = SavedTrace::from_trace(&trace, true, true);
        let empty_json = serde_json::to_value(&empty).unwrap();
        assert_eq!(empty_json["memory"], serde_json::json!({}));
        assert!(empty_json.get("memory_runs").is_none());
        assert!(empty_json.get("kinds").is_none());
        assert!(empty_json.get("kinds_b64").is_none());
        assert!(empty.to_trace(true, true).unwrap().memory.is_empty());

        for i in 10..200u32 {
            trace.memory.insert(i, '.');
            trace.kinds.set(i, if i % 7 == 0 { 2 } else { 1 });
        }
        trace.memory.insert(205, '#');
        trace.kinds.set(205, 5);

        let legacy = SavedTrace::from_trace(&trace, false, false);
        let legacy_json = serde_json::to_value(&legacy).unwrap();
        assert!(legacy_json["memory"].is_object());
        assert!(legacy_json.get("memory_runs").is_none());
        assert!(legacy_json["kinds"].is_array());
        assert!(legacy_json.get("kinds_b64").is_none());
        assert_eq!(legacy.to_trace(false, false).unwrap().memory, trace.memory);
        assert!(legacy
            .to_trace(false, false)
            .unwrap()
            .kinds
            .known()
            .eq(trace.kinds.known()));

        let rle = SavedTrace::from_trace(&trace, true, true);
        let rle_json = serde_json::to_value(&rle).unwrap();
        assert!(rle_json.get("memory").is_none());
        assert!(rle_json["memory_runs"].is_array());
        assert!(rle_json.get("kinds").is_none());
        assert!(rle_json["kinds_b64"].is_string());
        assert!(
            rle.to_trace(false, true).is_err(),
            "reject RLE on legacy wave"
        );
        assert!(
            rle.to_trace(true, false).is_err(),
            "reject packed kinds on legacy wave"
        );
        let restored = rle.to_trace(true, true).unwrap();
        assert_eq!(restored.memory, trace.memory);
        assert!(restored.kinds.known().eq(trace.kinds.known()));

        let mut both_mem = rle.clone();
        both_mem.memory = Some(trace.memory.clone());
        assert!(
            both_mem.to_trace(true, true).is_err(),
            "reject both memory forms"
        );
        let mut both_kinds = rle;
        both_kinds.kinds = trace.kinds.clone();
        assert!(
            both_kinds.to_trace(true, true).is_err(),
            "reject both kinds forms"
        );
    }
}
