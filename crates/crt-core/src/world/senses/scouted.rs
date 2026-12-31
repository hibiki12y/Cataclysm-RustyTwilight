//! A line of sight can enter terrain that has no monsters, items or zone yet.
//! Keep only its observed symbols until the map is first drawn for play.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use unicode_width::UnicodeWidthChar;

use super::{kinds::kinds_fit, EdgeSquare, Kinds, Trace, World, VIEW};
use crate::{Cell, MapLibrary};

type Origin = [i32; 3];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SeenArea {
    pub origin: Origin,
    pub memory: BTreeMap<u32, char>,
    #[serde(default, skip_serializing_if = "Kinds::is_empty")]
    pub kinds: Kinds,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub vehicles: BTreeMap<u32, super::RememberedVehicle>,
}

fn margin_neighbors(
    visited: &BTreeSet<Origin>,
    [x, y, z]: Origin,
    w: u32,
    h: u32,
) -> Vec<[i32; 2]> {
    visited
        .iter()
        .filter_map(|&[sx, sy, sz]| {
            let (dx, dy) = (x.checked_sub(sx)?, y.checked_sub(sy)?);
            (z == sz && [0, w].contains(&dx.unsigned_abs()) && [0, h].contains(&dy.unsigned_abs()))
                .then_some([dx, dy])
        })
        .collect()
}

fn in_margin(neighbors: &[[i32; 2]], i: u32, w: u32, h: u32) -> bool {
    let reach = u32::from(VIEW);
    let inside = |d: i32, p: u32, side: u32| match d.cmp(&0) {
        std::cmp::Ordering::Less => side - p <= reach,
        std::cmp::Ordering::Greater => p < reach,
        std::cmp::Ordering::Equal => true,
    };
    neighbors
        .iter()
        .any(|&[dx, dy]| inside(dx, i % w, w) && inside(dy, i / w, h))
}

impl World<'_> {
    /// Record only the terrain or furniture in sight at the end of an action.
    /// A view request must never change a checkpoint or draw a population.
    pub fn observe_scenario_edges(&mut self, maps: &MapLibrary) {
        self.observe_edges(maps, false);
    }

    /// Called only by the session after a world change. The camera, zoom and
    /// spectator count never decide which spawns or item identities exist.
    pub fn update_scenario_neighborhood(&mut self, maps: &MapLibrary) {
        self.observe_edges(
            maps,
            self.in_wave(crate::world::gates::B_SCENARIO_NEIGHBORS),
        );
        self.settle_distant_chat();
    }

    fn observe_edges(&mut self, maps: &MapLibrary, populate: bool) {
        if self.senses.is_none()
            || self.scenario_origin().is_none()
            || self.needs.as_ref().is_some_and(|n| n.sleeping)
        {
            return;
        }
        let Some(floor) = &self.map.native else {
            return;
        };
        let [sx, sy, z] = floor.origin;
        let width = i32::from(self.map.width());
        let height = i32::from(self.map.height());
        let pass = self.sight_pass_at(self.peeked.unwrap_or(self.player));
        let keep_vehicles = self.in_wave(crate::world::gates::SENSES_VEHICLES);
        let mut updates =
            BTreeMap::<Origin, Vec<(u32, char, Cell<'_>, Option<super::RememberedVehicle>)>>::new();
        let mut candidates = BTreeSet::new();
        for square in self.visible_scenario_edges_at(&pass, maps) {
            let EdgeSquare::Shown {
                at: [x, y],
                cell,
                objects,
                ..
            } = square
            else {
                continue;
            };
            let [x, y] = [i32::from(x), i32::from(y)];
            let [column, row] = [x.rem_euclid(width), y.rem_euclid(height)];
            let origin = [sx + x - column, sy + y - row, z];
            // A closed door or a covered window can be the only visible
            // part of a neighbor. Peeking needs the real floor behind it.
            if populate
                && self.map.supported(cell)
                && (cell.move_cost().is_some()
                    || cell.has_peek_opening()
                    || self.map.door_transition(cell, true).is_some()
                    || self.map.door_transition(cell, false).is_some())
            {
                candidates.insert(origin);
            }
            let glyph = cell.furniture.map_or(cell.terrain.symbol, |f| f.symbol);
            let vehicle =
                keep_vehicles
                    .then_some(objects.vehicle)
                    .flatten()
                    .and_then(|(id, at)| {
                        let v = self.vehicle(id)?;
                        if v.speed != 0 {
                            return None;
                        }
                        let shown = self.displayed_part(v, at, false)?;
                        Some(super::RememberedVehicle::from_displayed(v.facing, shown))
                    });
            updates.entry(origin).or_default().push((
                (row * width + column) as u32,
                glyph,
                cell,
                vehicle,
            ));
        }

        let mut changed = false;
        for origin in candidates {
            changed |= self.populate_scenario_neighbor(maps, origin);
        }
        if changed {
            // A generated vehicle or wall can block a ray from the preview.
            // Record only the corrected field of view.
            self.observe_scenario_edges(maps);
            return;
        }
        let Some(senses) = &mut self.senses else {
            return;
        };
        let mut near = 0;
        for (origin, cells) in updates {
            let cells: Vec<_> = cells
                .into_iter()
                .map(|(i, glyph, cell, vehicle)| {
                    near = senses.kind(cell, near);
                    (i, glyph, near, vehicle)
                })
                .collect();
            let parked = self
                .zones
                .parked
                .iter()
                .find(|(_, area)| area.map.native.as_ref().is_some_and(|n| n.origin == origin));
            let trace = if let Some((id, _)) = parked {
                senses.parked.entry(id.clone()).or_default()
            } else {
                senses.scouted.entry(origin).or_default()
            };
            for (i, glyph, kind, vehicle) in cells {
                if trace.memory.get(&i) != Some(&glyph) || trace.kinds.at(i) != kind {
                    Arc::make_mut(trace).learn(i, glyph, kind);
                }
                if keep_vehicles {
                    match vehicle {
                        Some(v) => {
                            if trace.vehicles.get(&i) != Some(&v) {
                                Arc::make_mut(trace).remember_vehicle(i, v);
                            }
                        }
                        None => {
                            if trace.vehicles.contains_key(&i) {
                                Arc::make_mut(trace).clear_vehicle(i);
                            }
                        }
                    }
                }
            }
        }
    }

    /// A newly populated map takes over the trace of its preview, even
    /// if it is parked before the survivor takes the first step inside.
    pub(in crate::world) fn promote_scouted(&mut self, id: &str, origin: Origin) {
        if self.scenario_origin().is_none() {
            return;
        }
        if let Some(senses) = &mut self.senses {
            let trace = senses.scouted.remove(&origin).unwrap_or_default();
            senses.parked.insert(id.to_owned(), trace);
        }
    }

    /// Prune scouted edge cells (and empty areas) that are no longer within
    /// `VIEW` of any remaining visited zone on the same elevation after an
    /// empty air floor is discarded (`#339`).
    pub(super) fn prune_orphaned_scouted(&mut self) {
        if !self.in_wave(crate::world::gates::W_SCOUTED_PRUNE)
            || self.senses.as_ref().map_or(true, |s| s.scouted.is_empty())
        {
            return;
        }
        let visited: BTreeSet<_> = self
            .visited_zones()
            .filter_map(|id| Some(self.zone_map(id)?.native.as_ref()?.origin))
            .collect();
        let [w, h] = [u32::from(self.map.width()), u32::from(self.map.height())];
        let Some(senses) = &mut self.senses else {
            return;
        };
        let mut scouted = std::mem::take(&mut senses.scouted);
        scouted.retain(|&origin, trace| {
            if visited.contains(&origin) {
                return false;
            }
            let neighbors = margin_neighbors(&visited, origin, w, h);
            if neighbors.is_empty() {
                return false;
            }
            let stale: Vec<u32> = trace
                .memory
                .keys()
                .copied()
                .filter(|&i| !in_margin(&neighbors, i, w, h))
                .collect();
            if !stale.is_empty() {
                let entry = Arc::make_mut(trace);
                for i in stale {
                    entry.forget(i);
                }
            }
            !trace.memory.is_empty()
        });
        senses.scouted = scouted;
    }

    /// Accept only the visible margin of a real neighboring area on the
    /// same floor. An observation cannot replace a populated zone's trace.
    pub(super) fn restore_scouted(
        &self,
        areas: &[SeenArea],
        kinds: usize,
    ) -> Result<BTreeMap<Origin, Arc<Trace>>> {
        let mut result = BTreeMap::new();
        if areas.is_empty() {
            return Ok(result);
        }
        ensure!(
            self.scenario_origin().is_some(),
            "unexpected scenario memory"
        );
        let visited: BTreeSet<_> = self
            .visited_zones()
            .filter_map(|id| Some(self.zone_map(id)?.native.as_ref()?.origin))
            .collect();
        let [w, h] = [u32::from(self.map.width()), u32::from(self.map.height())];
        for area in areas {
            ensure!(
                !area.memory.is_empty()
                    && !visited.contains(&area.origin)
                    && !result.contains_key(&area.origin),
                "invalid scouted area"
            );
            let neighbors = margin_neighbors(&visited, area.origin, w, h);
            ensure!(
                area.memory.iter().all(|(&i, &glyph)| {
                    i < w * h
                        && !glyph.is_control()
                        && glyph.width() == Some(1)
                        && in_margin(&neighbors, i, w, h)
                }),
                "invalid scouted terrain"
            );
            let trace = Trace {
                memory: area.memory.clone(),
                kinds: area.kinds.clone(),
                vehicles: area.vehicles.clone(),
                ..Trace::default()
            };
            ensure!(kinds_fit(&trace, kinds), "invalid scouted kinds");
            self.check_remembered_vehicles(&trace.vehicles, &trace.memory, w * h)?;
            result.insert(area.origin, Arc::new(trace));
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::checkout::checkout, overmap::ScenarioStart, Action, Calendar, Direction, Survivor,
        Wave,
    };
    use anyhow::Context;

    fn shelter() -> Result<(World<'static>, &'static MapLibrary)> {
        let (data, maps) = checkout();
        let (mut world, _) = World::new_scenario(
            data,
            maps,
            ScenarioStart {
                seed: 42,
                location: data
                    .character_catalog()?
                    .start_location("sloc_shelter")
                    .unwrap(),
                bordered: false,
                map_extra: None,
                survivor: Survivor::new(data),
                wave: Wave::CURRENT,
            },
        )?;
        world.clear_starting_monsters(world.player())?;
        world.enable_senses(Calendar::new(15, 12, 30).unwrap())?;
        Ok((world, maps))
    }

    /// Look east before visiting, return to the shelter and reload. Only the
    /// seen symbol and its kind remain until the actual area inherits them.
    #[test]
    fn seen_ground_survives_retreat_reload_and_first_visit() -> Result<()> {
        let (initial, maps) = shelter()?;
        let mut world = initial.clone();
        world.apply(Action::Wait);
        let mut probe = world.clone();
        probe.draw_native_neighbor(maps, Direction::East)?;
        let (edge, [x, y, z]) = probe.native_exit(Direction::East).context("east border")?;
        let at = [world.map.width() as i16, edge.y as i16];
        let omt = [x.div_euclid(24), y.div_euclid(24), z];
        assert!(!world.remembered_overmap_tile(omt));
        world.player = edge;
        world.observe();
        let seen = world.gaze().scenario_edges(maps);
        let (glyph, ground) = seen
            .iter()
            .find_map(|square| match square {
                EdgeSquare::Shown { at: pos, cell, .. } if pos == &at => {
                    let glyph = cell.furniture.map_or(cell.terrain.symbol, |f| f.symbol);
                    Some((glyph, &cell.terrain.id))
                }
                _ => None,
            })
            .context("visible landing")?;
        assert!(!world.remembered_overmap_tile(omt));
        world.observe_scenario_edges(maps);
        assert!(world.remembered_overmap_tile(omt));
        assert!(!world.remembered_overmap_tile([omt[0], omt[1], z + 1]));
        assert_eq!(world.visited_zones().count(), 1);
        world.player = initial.player();
        world.observe();
        world.observe_scenario_edges(maps);
        let saved = world.snapshot()?;
        let mut restored = initial;
        restored.redraw_native_areas(&saved, maps)?;
        restored.restore_snapshot(&saved, |_| unreachable!())?;
        for game in [&world, &restored] {
            let before = serde_json::to_vec(&game.snapshot()?)?;
            let edges = game.gaze().scenario_edges(maps);
            let kind = edges.iter().find_map(|s| match s {
                EdgeSquare::Memory {
                    at: pos,
                    glyph: g,
                    kind,
                } if (pos, g) == (&at, &glyph) => Some(usize::from(*kind)),
                _ => None,
            });
            let kind = kind.context("remembered landing")?;
            assert_eq!(&game.remembered_kinds()[kind - 1].0.id, ground);
            assert_eq!(game.visited_zones().count(), 1);
            assert!(game.remembered_overmap_tile(omt));
            assert_eq!(before, serde_json::to_vec(&game.snapshot()?)?);
        }
        let [sx, sy, _] = restored.map.native.as_ref().unwrap().origin;
        let origin = [sx + i32::from(restored.map.width()), sy, z];
        assert!(restored
            .senses
            .as_ref()
            .unwrap()
            .scouted
            .contains_key(&origin));
        restored.draw_native_neighbor(maps, Direction::East)?;
        assert!(!restored
            .senses
            .as_ref()
            .unwrap()
            .scouted
            .contains_key(&origin));
        assert!(restored.remembered_overmap_tile(omt));
        restored.player = edge;
        restored.travel_native_horizontal(Direction::East)?;
        assert!(restored.remembered_overmap_tile(omt));
        Ok(())
    }

    /// An observation can refer only to nearby cells on the current
    /// floor. Check bad coordinates, impossible glyphs, duplicate rows and a
    /// kind that is not on the list.
    #[test]
    fn invalid_scouted_areas_are_rejected() -> Result<()> {
        let (world, _) = shelter()?;
        let [x, y, z] = world.map.native.as_ref().unwrap().origin;
        let east = [x + 120, y, z];
        let area = |origin, i, glyph| SeenArea {
            kinds: Kinds::default(),
            vehicles: BTreeMap::new(),
            origin,
            memory: BTreeMap::from([(i, glyph)]),
        };
        let valid = area(east, 59, '.');
        world.restore_scouted(std::slice::from_ref(&valid), 0)?;
        assert!(world.restore_scouted(&[valid.clone(), valid], 0).is_err());
        for bad in [
            SeenArea {
                kinds: Kinds::default(),
                vehicles: BTreeMap::new(),
                origin: east,
                memory: BTreeMap::new(),
            },
            area([x, y, z], 0, '.'),
            area([x + 120, y, z + 1], 0, '.'),
            area([x + 240, y, z], 0, '.'),
            area([i32::MIN, i32::MAX, z], 0, '.'),
            area(east, 60, '.'),
            area(east, 120 * 120, '.'),
            area(east, 0, '\n'),
            area(east, 0, '한'),
        ] {
            assert!(world.restore_scouted(&[bad], 0).is_err());
        }
        let mut unknown = area(east, 59, '.');
        unknown.kinds.set(59, 2);
        world.restore_scouted(std::slice::from_ref(&unknown), 2)?;
        assert!(world.restore_scouted(&[unknown], 1).is_err());
        Ok(())
    }

    /// What: forgetting a zone prunes scouted edge areas whose elevation is no
    /// longer visited and strips individual stale cells from surviving diagonal
    /// neighbors, while keeping valid margin cells and leaving pre-gate worlds
    /// unchanged. Why: climbing/descending in flight discards empty air floors
    /// (`aloft.rs`), previously leaving orphaned `scouted` entries that made
    /// saves unloadable (`#339`). How: seed `scouted` with a dropped-elevation
    /// area (`z + 1`) and a south neighbor holding both a valid corner cell
    /// (relative to a visited east neighbor) and an out-of-margin cell (only
    /// valid from the active center), call `forget_senses`, then assert reload
    /// validation passes under `W_SCOUTED_PRUNE`.
    #[test]
    fn forgetting_a_zone_prunes_orphaned_scouted_areas_and_cells() -> Result<()> {
        let (mut world, _) = shelter()?;
        let [x, y, z] = world.map.native.as_ref().unwrap().origin;
        let upper = [x + 120, y, z + 1];
        let south_west = [x - 120, y + 120, z];
        let valid_corner = 119_u32; // x=119, y=0 (touches active [x, y, z])
        let stale_far = 119 * 120 + 119; // x=119, y=119 (outside VIEW of [x, y, z])
        let mut upper_trace = Trace::default();
        upper_trace.learn(0, '.', 1);
        let mut sw_trace = Trace::default();
        sw_trace.learn(valid_corner, '.', 1);
        sw_trace.learn(stale_far, '#', 1);
        let senses = world.senses.as_mut().unwrap();
        senses.scouted.insert(upper, Arc::new(upper_trace));
        senses.scouted.insert(south_west, Arc::new(sw_trace));

        world.forget_senses("bn/9");
        let senses = world.senses.as_ref().unwrap();
        assert!(!senses.scouted.contains_key(&upper));
        let kept = senses.scouted.get(&south_west).expect("corner remains");
        assert!(kept.memory.contains_key(&valid_corner));
        assert!(!kept.memory.contains_key(&stale_far));
        assert_eq!(kept.kinds.at(stale_far), 0);

        let areas: Vec<SeenArea> = senses
            .scouted
            .iter()
            .map(|(&origin, trace)| SeenArea {
                origin,
                memory: trace.memory.clone(),
                kinds: trace.kinds.clone(),
                vehicles: trace.vehicles.clone(),
            })
            .collect();
        world.restore_scouted(&areas, 1)?;

        // Pre-gate waves keep legacy behavior (no pruning).
        let (mut old, _) = shelter()?;
        old.wave = Some(Wave::of_release("0.237.0").unwrap());
        let mut old_upper = Trace::default();
        old_upper.learn(0, '.', 1);
        old.senses
            .as_mut()
            .unwrap()
            .scouted
            .insert(upper, Arc::new(old_upper));
        old.forget_senses("bn/9");
        assert!(old.senses.as_ref().unwrap().scouted.contains_key(&upper));
        Ok(())
    }

    /// What: materializing a bare upper air floor promotes any existing
    /// `senses.scouted` entry at that origin into `senses.parked`, keeping the
    /// scouted memory and making subsequent reloads succeed (`#517`).
    /// Why: `add_bare_floor` (called by `ensure_floor` and airborne border
    /// crossings in `open_air_beside`) previously left the origin in both
    /// `visited` and `senses.scouted`, failing `restore_scouted` with
    /// `invalid scouted area`.
    /// How: seed `senses.scouted` for `[x, y, z + 1]`, call
    /// `ensure_floor(&active, Vertical::Up, FloorSource::Bare)`, verify
    /// `scouted` dropped the origin, `parked` inherited the trace, and
    /// `restore_scouted` succeeds.
    #[test]
    fn ensure_floor_promotes_scouted_air_area_for_reload() -> Result<()> {
        use crate::overmap::Vertical;
        use crate::world::settlement::construction::aloft::FloorSource;
        let (mut world, _) = shelter()?;
        world.enable_settlement(Calendar::new(15, 12, 30).unwrap())?;
        let active = world.active_zone().to_owned();
        let [x, y, z] = world.map.native.as_ref().unwrap().origin;
        let above = [x, y, z + 1];
        let mut trace = Trace::default();
        trace.learn(120 * 119 + 60, ' ', 1);
        world
            .senses
            .as_mut()
            .unwrap()
            .scouted
            .insert(above, Arc::new(trace));

        let air_id = world.ensure_floor(&active, Vertical::Up, FloorSource::Bare)?;
        let senses = world.senses.as_ref().unwrap();
        assert!(!senses.scouted.contains_key(&above));
        let parked = senses.parked.get(&air_id).expect("parked air trace");
        assert_eq!(parked.memory.get(&(120 * 119 + 60)), Some(&' '));

        let areas: Vec<SeenArea> = senses
            .scouted
            .iter()
            .map(|(&origin, trace)| SeenArea {
                origin,
                memory: trace.memory.clone(),
                kinds: trace.kinds.clone(),
                vehicles: trace.vehicles.clone(),
            })
            .collect();
        world.restore_scouted(&areas, 1)?;
        Ok(())
    }
}
