//! Transfer a signal through one already crossed pair of stairs. No recursive
//! reflection, view into an unseen floor, or portable light left behind.
use super::{daylight::Optics, field, openings, square, Field, Noise, Signal, World, SECOND};
use crate::{
    overmap::{LevelCoord, Overmap, SiteStairs, Vertical},
    world::{gates, settlement::construction::has_ramp},
    Map, Point,
};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, sync::Arc};

pub(super) const STAIR_LOSS: u8 = 18;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RampDir {
    Up,
    Down,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Passage {
    upper: String,
    lower: String,
    down: Point,
    up: Point,
    /// Set for one-way ramp links: `Up` leaves `lower` at `up`, `Down` leaves
    /// `upper` at `down`. Omitted for bidirectional stairs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    one_way: Option<RampDir>,
}

impl Passage {
    pub(super) fn from(&self, id: &str) -> Option<(Point, &str, Point)> {
        match self.one_way {
            Some(RampDir::Up) => (self.lower == id).then_some((self.up, &self.upper, self.down)),
            Some(RampDir::Down) => (self.upper == id).then_some((self.down, &self.lower, self.up)),
            None => {
                if self.upper == id {
                    Some((self.down, &self.lower, self.up))
                } else if self.lower == id {
                    Some((self.up, &self.upper, self.down))
                } else {
                    None
                }
            }
        }
    }

    pub(super) fn leads_to(&self, id: &str) -> bool {
        self.upper == id || self.lower == id
    }

    /// Whether a sound of the other floor arrives at this square.
    pub(super) fn leads_to_square(&self, id: &str, at: Point) -> bool {
        let arrives = |from: &str| {
            self.from(from)
                .is_some_and(|(_, to, p)| to == id && p == at)
        };
        arrives(&self.upper) || arrives(&self.lower)
    }

    fn open(&self, ramps: bool, upper: &Map<'_>, lower: &Map<'_>) -> bool {
        let (Some(a), Some(b)) = (
            LevelCoord::on_map(&self.upper, upper),
            LevelCoord::on_map(&self.lower, lower),
        ) else {
            return false;
        };
        let scenario = SiteStairs::lab_depth(&self.lower).is_some();
        if upper.native.is_some() != lower.native.is_some()
            || upper.native.is_some()
                && Overmap::sector_of(self.down) != Overmap::sector_of(self.up)
            || a.neighbor(Vertical::Down) != Some(b)
            || (self.upper != "valley" && scenario != SiteStairs::lab_depth(&self.upper).is_some())
        {
            return false;
        }
        if scenario
            && (upper.lab.is_some_and(|l| l.down != Some(self.down))
                || lower.lab.is_some_and(|l| l.up != Some(self.up)))
        {
            return false;
        }
        match self.one_way {
            Some(RampDir::Up) => {
                ramps
                    && self.down == self.up
                    && lower.at(self.up).is_some_and(|c| has_ramp(c, Vertical::Up))
                    && upper.standing_cost(self.down).is_some()
            }
            Some(RampDir::Down) => {
                ramps
                    && self.down == self.up
                    && upper
                        .at(self.down)
                        .is_some_and(|c| has_ramp(c, Vertical::Down))
                    && lower.standing_cost(self.up).is_some()
            }
            None => {
                upper
                    .at(self.down)
                    .is_some_and(|c| Vertical::Down.available(c))
                    && lower.at(self.up).is_some_and(|c| Vertical::Up.available(c))
            }
        }
    }
}

/// Only sources in the original floor's light radius can reach its stair.
fn incident(map: &Map<'_>, p: Point, sky: u8, optics: Optics, clear: &dyn Fn(Point) -> bool) -> u8 {
    let mut result = 0;
    for q in square(map, p, 16) {
        let Some(cell) = map.at(q) else { continue };
        let d = optics.shape.between(q, p);
        if d > 16 {
            continue;
        }
        let power = cell
            .terrain
            .light_emitted
            .max(cell.furniture.map_or(0, |f| f.light_emitted));
        let sunlight = if d <= 4 && map.outdoors(q) && (q == p || cell.transparent()) {
            (u16::from(sky) * (100 - 20 * d) / 100) as u8
        } else {
            0
        };
        let level = sunlight.max(optics.lamp(power, d, field::FIXED));
        if level > result && map.sees(q, p) && clear(q) {
            result = level;
        }
    }
    result
}

impl World<'_> {
    pub(in crate::world) fn remember_stairs(
        &mut self,
        id: &str,
        dest: &Map<'_>,
        gates: Option<(Point, Point)>,
    ) {
        if !self.layered_floors_enabled() {
            return;
        }
        let Some((exit, entry)) = gates else { return };
        let old = self.active_zone();
        let Some(a) = LevelCoord::on_map(old, &self.map) else {
            return;
        };
        let Some(b) = LevelCoord::on_map(id, dest) else {
            return;
        };
        let (upper, lower, down, up, top, bottom, ramp_dir) = match a.z.cmp(&b.z) {
            std::cmp::Ordering::Greater => (old, id, exit, entry, &self.map, dest, RampDir::Down),
            std::cmp::Ordering::Less => (id, old, entry, exit, dest, &self.map, RampDir::Up),
            std::cmp::Ordering::Equal => return,
        };
        let ramps = self.in_wave(gates::ITEMS_CONSTRUCTION_LEVELS_RAMPS);
        let stair = Passage {
            upper: upper.into(),
            lower: lower.into(),
            down,
            up,
            one_way: None,
        };
        let link = if stair.open(ramps, top, bottom) {
            Some(stair)
        } else if ramps && exit == entry {
            let ramp = Passage {
                one_way: Some(ramp_dir),
                ..stair
            };
            ramp.open(ramps, top, bottom).then_some(ramp)
        } else {
            None
        };
        let s = self.senses.as_mut().expect("enabled");
        if let Some(link) = link {
            if !s.passages.contains(&link) {
                s.passages.push(link);
            }
        }
    }

    pub(super) fn validate_passages(
        &self,
        links: &[Passage],
        layered: bool,
        ramps: bool,
    ) -> Result<()> {
        let mut seen = HashSet::new();
        for l in links {
            ensure!(
                layered
                    && seen.insert(l)
                    && self
                        .zone_map(&l.upper)
                        .zip(self.zone_map(&l.lower))
                        .is_some_and(|(top, bot)| l.open(ramps, top, bot)),
                "invalid or repeated stair link"
            );
        }
        Ok(())
    }

    pub(in crate::world) fn has_stairway(
        &self,
        from: &str,
        exit: Point,
        to: &str,
        entry: Point,
    ) -> bool {
        self.senses.as_ref().is_some_and(|s| {
            s.passages
                .iter()
                .any(|l| l.from(from) == Some((exit, to, entry)))
        })
    }

    pub(super) fn update_passage_light(&mut self) {
        let Some(s) = &self.senses else { return };
        if s.passages.is_empty() || self.casts_light() {
            return;
        }
        let sky = self.daylight();
        let glow = self.field_glow();
        let optics = self.optics();
        let minute = self.elapsed_moves / (60 * SECOND);
        if s.spill_at == Some((minute, sky)) {
            return;
        }
        let mut spill = Vec::new();
        for (here, id, there) in s.passages.iter().filter_map(|l| l.from(self.active_zone())) {
            let Some(zone) = self.zones.parked.get(id) else {
                continue;
            };
            // A stair is a floor for the light of BN (`build_sunlight_cache`).
            // Only a square without one lets it down, and none lets it up.
            if optics.indoors && !openings::open(&zone.map, Some(&self.map), there) {
                continue;
            }
            let sample =
                |clear: &dyn Fn(Point) -> bool| incident(&zone.map, there, sky, optics, clear);
            let level = if let Some(env) = &self.environment {
                env.parked_light(id, &zone.map, there, glow, optics, sample)
            } else {
                sample(&|_| true)
            };
            if level >= 2 {
                spill.push((here, level / 2));
            }
        }
        let s = self.senses.as_mut().expect("enabled");
        if s.spill != spill {
            s.spill = spill;
            s.observed = None;
        }
        s.spill_at = Some((minute, sky));
    }

    pub(super) fn pass_sound(&mut self, field: &Field, at: u64, maker: Option<&str>) {
        let Some(s) = &self.senses else { return };
        let echoes: Vec<_> = s
            .passages
            .iter()
            .filter_map(|l| {
                let (exit, id, entry) = l.from(self.active_zone())?;
                let volume = field.get(&exit)?.checked_sub(STAIR_LOSS)?;
                (volume > 0).then_some((exit, id.to_owned(), entry, volume))
            })
            .collect();
        for (here, id, there, volume) in echoes {
            let Some(trace) = self.senses.as_mut().and_then(|s| s.parked.get_mut(&id)) else {
                continue;
            };
            Arc::make_mut(trace).record(Noise {
                maker: maker.map(str::to_owned),
                position: there,
                volume,
                at,
                field: Arc::default(),
            });
            // The stored source is enough to reconstruct echoes on re-entry.
            // Only cast a second field now when a hearing monster could react.
            if volume < 20 || !self.advanced_tactics_enabled() {
                continue;
            }
            let Some(zone) = self
                .zones
                .parked
                .get(&id)
                .filter(|z| !z.monsters.is_empty())
            else {
                continue;
            };
            let signal = Signal::Sound.spread(&zone.map, [(there, volume)]);
            self.pursue_stair_sound(&id, there, here, at, |pos| {
                signal.get(&pos).copied().unwrap_or(0)
            });
        }
    }
}
