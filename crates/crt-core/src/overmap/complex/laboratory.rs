//! Reach the foreman by lift, or the station by the security wing stairs.
//! Later visits reuse the parked floor, including its original actor slots.
use super::{gate, Building, Floor, LevelCoord, SiteCatalog, Vertical, SECTOR_SIZE, SIDES};
use crate::{
    community::{Encounter, MissionDefinition},
    Catalog, MapLibrary, Point, World,
};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeMap;

impl<'a> Building<'a> {
    pub(super) fn laboratory(
        data: &'a Catalog,
        maps: &MapLibrary,
        sites: &SiteCatalog,
        step: &MissionDefinition,
        seed: u64,
    ) -> Result<Self> {
        let micro = step.encounter() == Some(Encounter::Microlab);
        let physics = step.encounter() == Some(Encounter::Anomaly);
        let id = if physics {
            "physics_microlab"
        } else if micro {
            "4x4_microlab_surface"
        } else {
            "lab_mutagen_6_level"
        };
        let levels: &[i8] = if physics {
            &[0, -1, -2, -3, -4, -6, -10]
        } else if micro {
            &[0, -2]
        } else {
            &[0, -1, -2, -3, -4, -5]
        };
        let mut floors = BTreeMap::new();
        for &z in levels {
            let mut layer = if physics {
                sites.physics_floor(data, maps, z, seed)?
            } else {
                sites.laboratory_floor(data, maps, step, z, seed)?
            };
            if !physics && z == -4 {
                layer.holdout(maps, step.route_updates(), seed)?;
            }
            if micro && z == -2 {
                let room = layer
                    .sections
                    .iter()
                    .find(|s| s.map == "microlab_generic")
                    .context("missing foreman's lab")?;
                let rolls = layer
                    .generated
                    .map
                    .roll_mission_spawns(step.route_updates(), seed)?;
                for roll in rolls.into_iter().rev() {
                    let mut spawn = roll.spawn;
                    ensure!(
                        data.spawn_enabled(spawn.kind, &spawn.id),
                        "disabled microlab guard"
                    );
                    spawn.position = room
                        .translate(spawn.position)
                        .context("invalid microlab position")?;
                    layer.generated.spawns.insert(0, spawn);
                }
            }
            let initial = if z == 0 {
                World::from_frontier(layer.generated, seed, Point { x: 0, y: 0 })?
            } else {
                World::from_sector(layer.generated, seed)?
            };
            if micro && z == -2 {
                for actor in ["mon_zombie_supply_sergeant", "mon_zombie_foreman"] {
                    ensure!(
                        initial.monsters().iter().any(|m| m.kind.id() == actor),
                        "missing {actor}"
                    );
                }
            }
            if z == -10 {
                let count = initial
                    .instances()
                    .filter(|it| {
                        initial.item_id(it.kind) == "physics_anomaly_epsilon"
                            && it.position.is_some()
                    })
                    .count();
                ensure!(count == 1, "missing or repeated PROCEDURE 025-EPSILON");
            }
            if !physics && z == -4 {
                ensure!(
                    initial.instances().any(|i| initial.item_id(i.kind)
                        == "classified_file_docmission"
                        && i.position.is_some_and(|p| initial
                            .map()
                            .at(p)
                            .and_then(|c| c.furniture)
                            .is_some_and(|f| f.id == "f_safe_l"))),
                    "missing locked documents"
                );
            }
            if z == -5 {
                ensure!(
                    initial
                        .monsters()
                        .iter()
                        .any(|m| m.kind.id() == "mon_feral_blackops_boss_bioop"),
                    "missing shadowy threat"
                );
            }
            floors.insert(
                z,
                Floor {
                    initial,
                    sections: layer.sections,
                    offset: layer.offset,
                },
            );
        }
        let surface = &floors[&0].initial;
        let gates = {
            let connected = surface.map().connected_to(surface.player());
            SIDES.map(|dir| gate(surface, dir, &connected))
        };
        ensure!(gates[3].is_some(), "no west lab entrance");
        Ok(Self {
            id: id.into(),
            seed,
            floors,
            gates,
            encounter: None,
        })
    }

    /// A working lift can skip solid intervening levels. Pair the local
    /// coordinates inside the same shaft, even when the cropped floors
    /// have different origins.
    pub(super) fn elevator(
        &self,
        world: &World<'a>,
        at: LevelCoord,
        dir: Vertical,
    ) -> Option<(LevelCoord, Point)> {
        if world.hp() == 0
            || world.boarded_vehicle().is_some()
            || !world.active_explosives().is_empty()
        {
            return None;
        }
        let to = LevelCoord {
            region: at.region,
            z: world.map().lift_level(dir)?,
        };
        if (dir == Vertical::Down) != (to.z < at.z) {
            return None;
        }
        let dest = self.floors.get(&to.z)?;
        let map = world
            .zone_map(&to.zone_id())
            .unwrap_or_else(|| dest.initial.map());
        let landing = world.map().lift_to(world.player(), map)?;
        Some((to, landing))
    }
}

impl crate::Map<'_> {
    // B6 has two independent shafts. Match both the section and direction
    // before translating the player's local square to the next landing.
    fn lift_section(&self, dir: Vertical) -> Option<(&crate::overmap::SiteSection, i8)> {
        if let Some(stop) = self.hub_stop() {
            return self.next_hub_stop(stop, dir);
        }
        use Vertical::{Down, Up};
        self.floor_sections.iter().find_map(|s| {
            let z = match (self.elevation(), s.map.as_str(), dir) {
                (0, "microlab_generic_surface", Down) => -2,
                (-2, "microlab_generic_surface_connector", Up) => 0,
                (-4, "microlab_portal_elevator", Down) => -6,
                (-6, "microlab_portal_elevator", Up) => -4,
                (-6, "microlab_portal_elevator_physics_glass", Down) => -10,
                (-10, "microlab_portal_elevator_nether_glass", Up) => -6,
                _ => return None,
            };
            Some((s, z))
        })
    }

    /// The mapgen id of the elevator that serves this floor in `dir`.
    #[cfg(feature = "lua")]
    pub(crate) fn lift_name(&self, dir: Vertical) -> Option<&str> {
        Some(&self.lift_section(dir)?.0.map)
    }

    pub(in crate::overmap) fn lift_level(&self, dir: Vertical) -> Option<i8> {
        Some(self.lift_section(dir)?.1)
    }

    pub(super) fn working_lift(&self, p: Point) -> bool {
        self.at(p).is_some_and(|c| c.terrain.id == "t_elevator")
            && self.standing_cost(p).is_some()
            && crate::Direction::ALL
                .into_iter()
                .filter_map(|d| p.neighbor(d))
                .any(|n| {
                    self.at(n)
                        .is_some_and(|c| c.terrain.id == "t_elevator_control")
                })
    }

    pub(in crate::overmap) fn lift_to(&self, p: Point, dest: &crate::Map<'_>) -> Option<Point> {
        let dir = if dest.elevation() < self.elevation() {
            Vertical::Down
        } else {
            Vertical::Up
        };
        let (src, z) = self.lift_section(dir)?;
        let (to, back) = dest.lift_section(dir.opposite())?;
        if !self.working_lift(p)
            || self.hub_stop().is_some() != dest.hub_stop().is_some()
            || z != dest.elevation()
            || back != self.elevation()
            || src.turns != to.turns
        {
            return None;
        }
        let axis = |n: u16, from, to: u16| {
            let local = n.checked_sub(from)?;
            (local < SECTOR_SIZE).then_some(to + local)
        };
        let q = Point {
            x: axis(p.x, src.origin.x, to.origin.x)?,
            y: axis(p.y, src.origin.y, to.origin.y)?,
        };
        if self.hub_stop().is_some() {
            dest.hub_landing(q)
        } else {
            dest.working_lift(q).then_some(q)
        }
    }
}
