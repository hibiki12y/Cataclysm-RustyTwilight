//! A line of sight can enter terrain that has no monsters, items or zone yet.
//! Keep only its observed symbols until the map is first drawn for play.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use unicode_width::UnicodeWidthChar;

use super::{EdgeSquare, Trace, World, VIEW};
use crate::MapLibrary;

type Origin = [i32; 3];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SeenArea {
    pub origin: Origin,
    pub memory: BTreeMap<u32, char>,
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
        let mut updates = BTreeMap::<Origin, Vec<(u32, char)>>::new();
        let mut candidates = BTreeSet::new();
        for square in self.visible_scenario_edges_at(&pass, maps) {
            let EdgeSquare::Shown {
                at: [x, y], cell, ..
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
            updates
                .entry(origin)
                .or_default()
                .push(((row * width + column) as u32, glyph));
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
        for (origin, cells) in updates {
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
            for (i, glyph) in cells {
                if trace.memory.get(&i) != Some(&glyph) {
                    Arc::make_mut(trace).memory.insert(i, glyph);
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

    /// Accept only the visible margin of a real neighboring area on the
    /// same floor. An observation cannot replace a populated zone's trace.
    pub(super) fn restore_scouted(
        &self,
        areas: &[SeenArea],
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
        let reach = u32::from(VIEW);
        for area in areas {
            let [x, y, z] = area.origin;
            ensure!(
                !area.memory.is_empty()
                    && !visited.contains(&area.origin)
                    && !result.contains_key(&area.origin),
                "invalid scouted area"
            );
            let neighbors: Vec<_> = visited
                .iter()
                .filter_map(|&[sx, sy, sz]| {
                    let (dx, dy) = (x.checked_sub(sx)?, y.checked_sub(sy)?);
                    (z == sz
                        && [0, w].contains(&dx.unsigned_abs())
                        && [0, h].contains(&dy.unsigned_abs()))
                    .then_some([dx, dy])
                })
                .collect();
            let inside = |d: i32, p: u32, side: u32| match d.cmp(&0) {
                std::cmp::Ordering::Less => side - p <= reach,
                std::cmp::Ordering::Greater => p < reach,
                std::cmp::Ordering::Equal => true,
            };
            ensure!(
                area.memory.iter().all(|(&i, &glyph)| {
                    i < w * h
                        && !glyph.is_control()
                        && glyph.width() == Some(1)
                        && neighbors
                            .iter()
                            .any(|&[dx, dy]| inside(dx, i % w, w) && inside(dy, i / w, h))
                }),
                "invalid scouted terrain"
            );
            result.insert(
                area.origin,
                Arc::new(Trace {
                    memory: area.memory.clone(),
                    ..Trace::default()
                }),
            );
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

    /// Look east before visiting, return to the shelter and reload. Only
    /// the seen symbol remains until the actual area inherits its memory.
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
        let glyph = seen
            .iter()
            .find_map(|square| match square {
                EdgeSquare::Shown { at: pos, cell, .. } if pos == &at => {
                    Some(cell.furniture.map_or(cell.terrain.symbol, |f| f.symbol))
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
            assert!(game.gaze().scenario_edges(maps).iter().any(|s| {
                matches!(s, EdgeSquare::Memory { at: pos, glyph: g } if *pos == at && *g == glyph)
            }));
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
    /// floor. Check bad coordinates, impossible glyphs and duplicate rows.
    #[test]
    fn invalid_scouted_areas_are_rejected() -> Result<()> {
        let (world, _) = shelter()?;
        let [x, y, z] = world.map.native.as_ref().unwrap().origin;
        let east = [x + 120, y, z];
        let area = |origin, i, glyph| SeenArea {
            origin,
            memory: BTreeMap::from([(i, glyph)]),
        };
        let valid = area(east, 59, '.');
        world.restore_scouted(std::slice::from_ref(&valid))?;
        assert!(world.restore_scouted(&[valid.clone(), valid]).is_err());
        for bad in [
            SeenArea {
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
            assert!(world.restore_scouted(&[bad]).is_err());
        }
        Ok(())
    }
}
