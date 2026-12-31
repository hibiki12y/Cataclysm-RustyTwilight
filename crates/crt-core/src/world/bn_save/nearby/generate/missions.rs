//! Scenario and profession missions use the actual overmap and the same
//! rotated mapgen sections as residents, vehicles and staircase landings.
use super::{Abs, World};
use crate::{
    community::{FieldSite, REFUGEE_MISSION},
    overmap::{geography::ScenarioMap, SECTOR_SIZE},
    Point,
};
use anyhow::{ensure, Context, Result};
use std::{collections::BTreeMap, sync::Arc};

impl World<'_> {
    fn plan_destination(&mut self, id: &str, opening: bool) -> Result<Option<Abs>> {
        let data = self.map.catalog();
        let def = self
            .mission_definition(id)
            .context("unknown mission")?
            .clone();
        let unsaved = self.unsaved.as_mut().context("missing overmap")?;
        let plan = Arc::make_mut(&mut unsaved.atlas)
            .scenario
            .as_mut()
            .context("missing scenario")?;
        plan.plan_destination(data, &def, opening)
    }

    /// Place game-start markers once. The journal holds progress, while
    /// locations and marked spawns are regenerated with the starting map.
    pub fn plan_opening_missions(&mut self) -> Result<()> {
        let jobs = self
            .opening_missions()
            .map(|q| q.id.clone())
            .collect::<Vec<_>>();
        for id in jobs {
            self.plan_destination(&id, true)?;
        }
        let atlas = self
            .unsaved
            .as_ref()
            .context("missing overmap")?
            .atlas
            .clone();
        populate(self, atlas.scenario.as_ref().context("missing scenario")?)
    }

    pub fn plan_scenario_refuge(&mut self) -> Result<Option<Abs>> {
        self.plan_destination(REFUGEE_MISSION, false)
    }

    pub fn scenario_destination(&self, id: &str) -> Option<Abs> {
        Some(self.scenario_map()?.destinations.get(id)?.at)
    }

    /// The nemesis is a hidden pursuer, not a place the assignment reveals.
    pub fn scenario_marker(&self, id: &str) -> Option<Abs> {
        let target = self.scenario_map()?.destinations.get(id)?;
        target.marked.then_some(target.at)
    }

    pub fn scenario_mission_reveals(&self, [x, y, z]: Abs) -> bool {
        self.scenario_map().is_some_and(|plan| {
            plan.destinations.values().any(|dest| {
                let [tx, ty, tz] = dest.at;
                tz == z
                    && dest
                        .reveal
                        .is_some_and(|radius| tx.abs_diff(x).max(ty.abs_diff(y)) <= radius)
            })
        })
    }

    pub fn scenario_mission_at(&self, at: Abs) -> bool {
        self.scenario_mission_targets().any(|target| target == at)
    }

    /// The marked places of the missions that are still open, in log order.
    pub fn scenario_mission_targets(&self) -> impl Iterator<Item = Abs> + '_ {
        self.opening_missions()
            .filter(|q| q.completed_at.is_none())
            .filter_map(|q| self.scenario_marker(&q.id))
            .chain(
                self.refuge_mission()
                    .filter(|q| q.completed_at.is_none())
                    .and_then(|_| self.scenario_marker(REFUGEE_MISSION)),
            )
    }
}

/// Spawn a hunt when its real floor is drawn, including on checkpoint
/// reconstruction. Only the marked actor counts towards the assignment.
pub(super) fn populate(world: &mut World<'_>, plan: &ScenarioMap) -> Result<()> {
    let Some([ox, oy, z]) = world.map.absolute_position(Point { x: 0, y: 0 }) else {
        return Ok(());
    };
    for (id, dest) in &plan.destinations {
        let Some(task) = &dest.hunt else {
            continue;
        };
        let [x, y, floor] = dest.at;
        let dx = x * i32::from(SECTOR_SIZE) - ox;
        let dy = y * i32::from(SECTOR_SIZE) - oy;
        if floor != z
            || !(0..i32::from(world.map.width())).contains(&dx)
            || !(0..i32::from(world.map.height())).contains(&dy)
        {
            continue;
        }
        let origin = Point {
            x: dx as u16,
            y: dy as u16,
        };
        let section = world
            .map
            .floor_sections
            .iter()
            .find(|s| s.origin == origin && s.map == task.map)
            .with_context(|| format!("missing hunt terrain {}", task.map))?
            .clone();
        let rolls = world.map.mission_spawns(task, plan.section_seed(dest.at))?;
        let mut targets = Vec::new();
        let mut names = BTreeMap::new();
        let mut at = section.translate(task.at).context("invalid hunt target")?;
        for roll in rolls {
            let spawn = roll.spawn;
            if !world.map.catalog().spawn_enabled(spawn.kind, &spawn.id) {
                ensure!(!roll.target, "mission target disabled by mod");
                continue;
            }
            let anchor = section
                .translate(spawn.position)
                .context("invalid hunt square")?;
            let mut points = (origin.y..origin.y + SECTOR_SIZE)
                .flat_map(|y| (origin.x..origin.x + SECTOR_SIZE).map(move |x| Point { x, y }))
                .filter(|&p| world.map.standing_cost(p).is_some() && world.player != p)
                .collect::<Vec<_>>();
            points.sort_unstable_by_key(|p| {
                (p.x.abs_diff(anchor.x).max(p.y.abs_diff(anchor.y)), p.y, p.x)
            });
            for _ in 0..spawn.count {
                let Some((index, p)) = points.iter().find_map(|&p| {
                    world
                        .spawn_native_monster(p, &spawn.id, false)
                        .ok()
                        .map(|i| (i, p))
                }) else {
                    ensure!(!roll.target, "no room for mission target");
                    break;
                };
                let slot = world.zombies[index].spawn_index();
                if let Some(name) = roll.name {
                    names.insert(slot, name.to_owned());
                }
                if roll.target {
                    targets.push(slot);
                    at = p;
                }
            }
        }
        ensure!(targets.len() == 1, "missing marked hunt target");
        world.set_field_site(FieldSite {
            id: id.clone(),
            at,
            targets,
            names,
            scanner: None,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::checkout, overmap::ScenarioStart, Survivor, Wave};

    /// Draw each hunt's actual destination on first approach and again as a
    /// saved floor. Both draws must mark the same creature at the expected
    /// absolute tile, even when the building is rotated or several floors up.
    #[test]
    fn scenario_hunts_mark_the_same_actor_on_each_draw() -> Result<()> {
        let (data, maps) = checkout();
        let (base, _) = World::new_scenario(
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
        for (id, species, name) in [
            ("MISSION_KILL_NEMESIS", "mon_zombie_nemesis", None),
            (
                "MISSION_ASSASSINATION",
                "mon_feral_scientist_scalpel",
                Some("The Target"),
            ),
            (
                "MISSION_ONE_LAST_AUDIT",
                "mon_feral_corpo",
                Some("The Tax Evader"),
            ),
        ] {
            let mut initial = base.clone();
            let rules = data
                .community_catalog()?
                .clone()
                .with_mission_identities(Some(id))?
                .with_scenario_hunt(id)?;
            initial.enable_community(&rules)?;
            initial.start_scenario_mission(id)?;
            initial.plan_opening_missions()?;
            let dest @ [x, y, z] = initial
                .scenario_destination(id)
                .context("missing objective")?;
            let start = initial.map.absolute_position(Point { x: 0, y: 0 }).unwrap();
            let align = |from: i32, tile: i32| from + (tile * 24 - from).div_euclid(120) * 120;
            let origin = [align(start[0], x), align(start[1], y), z];
            let zone = initial.native_zone_name(origin, start);
            let draw = |fresh| -> Result<_> {
                let mut world = initial.clone();
                world.draw_area(maps, &zone, origin, fresh, false)?;
                let area = &world.zones.parked[&zone];
                let task = area.map.assignment.as_ref().context("missing field site")?;
                assert_eq!(task.id, id);
                assert_eq!(task.targets.len(), 1);
                let slot = task.targets[0];
                let target = area
                    .monsters
                    .iter()
                    .find(|m| m.spawn_index() == slot)
                    .context("missing marked monster")?;
                assert_eq!(target.kind.id(), species);
                assert_eq!(task.names.get(&slot).map(String::as_str), name);
                assert_eq!(target.position, task.at);
                let [a, b, z] = area.map.absolute_position(task.at).unwrap();
                assert_eq!([a.div_euclid(24), b.div_euclid(24), z], dest);
                Ok((slot, task.at))
            };
            assert_eq!(draw(true)?, draw(false)?);
        }
        Ok(())
    }
}
