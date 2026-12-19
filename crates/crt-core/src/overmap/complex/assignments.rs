//! Generate mission targets with the original inhabitants, before the first
//! entry. A saved dead actor must still occupy a slot in this blueprint.
use super::{gate, Building, Floor, SIDES};
use crate::{
    community::{FieldSite, Goal, MissionDefinition, Objective},
    overmap::SiteCatalog,
    Catalog, Cell, Direction, Map, MapLibrary, Point, World,
};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeMap;

fn range(a: Point, b: Point) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

fn squares(map: &Map<'_>) -> impl Iterator<Item = Point> {
    let w = map.width();
    (0..map.height()).flat_map(move |y| (0..w).map(move |x| Point { x, y }))
}

/// A single isolated room can have a solid west wall (especially the
/// underground lab). Create the shortest access from its reachable area.
fn entrance(map: &mut Map<'_>, near: Point, east: bool) -> Result<Point> {
    let floor = squares(map)
        .filter(|&p| map.at(p).is_some_and(super::super::frontier::roads::safe))
        .min_by_key(|&p| (range(p, near), p.y, p.x))
        .context("no walkable quest terrain")?;
    let x_edge = if east { map.width() - 1 } else { 0 };
    let edge = {
        let connected = map.connected_to(floor);
        squares(map)
            .filter(|&p| {
                p.y > 0
                    && p.y + 1 < map.height()
                    && connected(p)
                    && map.at(p).is_some_and(super::super::frontier::roads::safe)
            })
            .min_by_key(|p| (p.x.abs_diff(x_edge), p.y.abs_diff(12)))
            .context("isolated mission site")?
    };
    let tile = Cell {
        terrain: map.catalog().terrain("t_floor").context("missing floor")?,
        furniture: None,
    };
    for x in x_edge.min(edge.x)..=x_edge.max(edge.x) {
        let point = Point { x, y: edge.y };
        if !map
            .at(point)
            .is_some_and(super::super::frontier::roads::safe)
        {
            map.rebuild_tile(point, tile);
        }
    }
    Ok(Point {
        x: x_edge,
        y: edge.y,
    })
}

fn place_actor(world: &mut World<'_>, at: Point, from: Point, id: &str) -> Result<usize> {
    let point = {
        let connected = world.map().connected_to(from);
        squares(world.map())
            .filter(|&p| {
                p.x > 0
                    && p.y > 0
                    && p.x + 1 < world.map().width()
                    && p.y + 1 < world.map().height()
                    && p != world.player()
                    && connected(p)
                    && world
                        .map()
                        .at(p)
                        .is_some_and(super::super::frontier::roads::safe)
                    && world.monsters().iter().all(|z| z.position != p)
            })
            .min_by_key(|&p| (range(at, p), p.y, p.x))
            .context("no reachable target tile")?
    };
    let slot = world.monsters().len();
    world.spawn_monster(point, id)?;
    Ok(slot)
}

impl<'a> Building<'a> {
    /// Keep the actual item tile, including storage such as the bakery
    /// refrigerator. Only carve access if the west wall seals that room.
    pub fn mission_item_section(
        data: &'a Catalog,
        maps: &MapLibrary,
        quest: &MissionDefinition,
        seed: u64,
    ) -> Result<Self> {
        let id = quest
            .mission_item_site()
            .context("missing item destination")?;
        let mut generated = maps.build_start(data, id, seed)?;
        let section = generated
            .map
            .section
            .clone()
            .context("missing mission footprint")?;
        let at = section
            .translate(quest.mission_item_anchor().context("missing item anchor")?)
            .context("invalid mission item location")?;
        let entry = entrance(&mut generated.map, at, false)?;
        let initial = World::from_sector(generated, seed)?;
        let gates = {
            let connected = initial.map().connected_to(entry);
            ensure!(
                Direction::ALL
                    .into_iter()
                    .filter_map(|d| at.neighbor(d))
                    .any(&connected),
                "mission item is unreachable"
            );
            SIDES.map(|dir| gate(&initial, dir, &connected))
        };
        ensure!(gates[3].is_some(), "no western entrance to {id}");
        let ground = Floor {
            initial,
            sections: vec![section],
            offset: [0, 0],
        };
        Ok(Self {
            id: id.into(),
            seed,
            floors: BTreeMap::from([(0, ground)]),
            gates,
        })
    }

    /// A field assignment uses a real section or regional terrain. Roll the
    /// objective pack separately from ordinary spawns, retaining their slots.
    pub fn assignment(
        data: &'a Catalog,
        maps: &MapLibrary,
        sites: &SiteCatalog,
        quest: &MissionDefinition,
        seed: u64,
    ) -> Result<Self> {
        let Goal::Assignment(task) = &quest.goal else {
            anyhow::bail!("not a field assignment")
        };
        let mut generated = sites.field_map(data, maps, task, seed)?;
        let section = generated
            .map
            .section
            .clone()
            .context("missing mission footprint")?;
        let mut at = section
            .translate(task.at)
            .context("invalid mission position")?;
        let entry = entrance(&mut generated.map, at, false)?;
        entrance(&mut generated.map, entry, true)?;
        if let Objective::Terminal { action, .. } = &task.action {
            // The lab and house console is created by the mission start
            // effect. Existing radio and shelter consoles have fixed tiles.
            if action == "download_software" {
                let connected = generated.map.connected_to(entry);
                at = squares(&generated.map)
                    .filter(|&p| {
                        p.x > 1
                            && p.y > 1
                            && connected(p)
                            && generated.map.standing_cost(p).is_some()
                            && generated.spawns.iter().all(|s| s.position != p)
                    })
                    .min_by_key(|&p| (range(p, at), p.y, p.x))
                    .context("no accessible computer")?;
            }
            generated.map.rebuild_tile(
                at,
                Cell {
                    terrain: data.terrain("t_console").context("missing console")?,
                    furniture: None,
                },
            );
            ensure!(
                Direction::ALL
                    .into_iter()
                    .filter_map(|d| at.neighbor(d))
                    .any(generated.map.connected_to(entry)),
                "computer sealed off"
            );
        }
        let rolls = generated.map.mission_spawns(task, seed)?;
        let mut initial = World::from_sector(generated, seed)?;
        let mut targets = Vec::new();
        for (spawn, target) in rolls {
            if !data.spawn_enabled(spawn.kind, &spawn.id) {
                ensure!(!target, "mission target disabled by mod");
                continue;
            }
            let anchor = section
                .translate(spawn.position)
                .context("invalid mission actor position")?;
            for _ in 0..spawn.count {
                let slot = place_actor(&mut initial, anchor, entry, &spawn.id)?;
                if target {
                    targets.push(slot);
                }
            }
        }
        initial.set_field_site(FieldSite {
            id: quest.id.clone(),
            at,
            targets,
        });
        let gates = {
            let connected = initial.map().connected_to(entry);
            SIDES.map(|dir| gate(&initial, dir, &connected))
        };
        ensure!(gates[3].is_some(), "no western entrance to {}", task.map);
        let ground = Floor {
            initial,
            sections: vec![section],
            offset: [0, 0],
        };
        Ok(Self {
            id: task.map.clone(),
            seed,
            floors: BTreeMap::from([(0, ground)]),
            gates,
        })
    }
}
