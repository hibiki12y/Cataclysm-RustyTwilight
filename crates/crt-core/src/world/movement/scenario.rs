//! Plan across the same visible square as the terrain view. This transient
//! map contains no saved population, fogged terrain or remembered objects.

use std::collections::BTreeMap;

use super::{elapsed_at_speed, World, MOVES_PER_TURN};
use crate::{
    world::{gates, senses::VIEW},
    Cell, Direction, EdgeSquare, Map, MapLibrary, Point,
};

const SIDE: u16 = VIEW * 2 + 1;

impl World<'_> {
    /// Walk to a currently visible square beyond the active area. Both the
    /// destination and each step use signed coordinates on the active axes.
    /// A door occurs twice, matching the ordinary walking route.
    pub fn scenario_walk(
        &self,
        maps: &MapLibrary,
        destination: [i16; 2],
    ) -> Option<Vec<(Direction, [i16; 2])>> {
        self.scenario_origin()?;
        if !self.senses_enabled()
            || self.webbed() > 0
            || self.mount_webbed() > 0
            || self.knocked_down()
            || self.grabbed()
            || self.boarded_vehicle().is_some()
            || self.mutation_powered("SHELL2")
        {
            return None;
        }
        let pass = self.sight_pass_at(self.peeked.unwrap_or(self.player));
        let x0 = pass.player.x as i16 - VIEW as i16;
        let y0 = pass.player.y as i16 - VIEW as i16;
        let project = |[x, y]: [i16; 2]| {
            let x = u16::try_from(x.checked_sub(x0)?).ok()?;
            let y = u16::try_from(y.checked_sub(y0)?).ok()?;
            (x < SIDE && y < SIDE).then_some(Point { x, y })
        };
        let local = |p: Point| project([p.x as i16, p.y as i16]);
        let target = project(destination)?;
        let start = local(self.player)?;
        let edges = self.visible_scenario_edges_at(&pass, maps);
        if !edges.iter().any(|square| {
            matches!(
                square, EdgeSquare::Shown { at, .. } if *at == destination
            )
        }) {
            return None;
        }
        let data = self.map.catalog();
        // Unseen squares are impassable even if a shorter route exists in the
        // complete map. It would disclose both the path and the obstruction.
        let blocked = Cell {
            terrain: data.terrain("t_wall")?,
            furniture: None,
        };
        let mut cells = vec![blocked; usize::from(SIDE).pow(2)];
        let index = |p: Point| usize::from(p.y) * usize::from(SIDE) + usize::from(p.x);
        for p in crate::world::senses::square(&self.map, pass.player, VIEW) {
            if self.can_see_with(&pass, p) {
                let cell = self.map.at(p)?;
                if p == self.player || !cell.terrain.flags.contains("DEEP_WATER") {
                    cells[index(local(p)?)] = cell;
                }
            }
        }
        for square in edges {
            if let EdgeSquare::Shown { at, cell, objects } = square {
                if objects.monster.is_none()
                    && objects.resident.is_none()
                    && objects.vehicle.is_none()
                    && cell.move_cost().is_some()
                    && !cell.terrain.flags.contains("DEEP_WATER")
                {
                    cells[index(project(at)?)] = cell;
                }
            }
        }
        let mut map = Map::from_cells(data, SIDE, SIDE, cells);
        map.set_elevation(self.elevation());
        let avoid = self
            .known_traps()
            .map(|(p, _)| p)
            .filter(|&p| self.trap_on_the_way(p))
            .chain(self.occupied_mounts())
            .chain(
                self.monsters()
                    .iter()
                    .filter(|m| self.can_see_monster_with(&pass, m))
                    .map(|m| m.position),
            )
            .chain(
                self.npcs()
                    .filter(|n| n.alive() && n.zone == self.active_zone())
                    .map(|n| n.position),
            )
            .filter_map(local);
        let speed = self.speed();
        let route = map.route_with(
            start,
            target,
            self.distance,
            elapsed_at_speed(MOVES_PER_TURN, speed),
            avoid,
            self.in_wave(gates::W_LOCKS),
            self.movement_pricer(false, speed),
            (&BTreeMap::new(), &|_, _| false),
        )?;
        let mut here = start;
        route
            .steps
            .into_iter()
            .zip(route.squares)
            .map(|(dir, after)| {
                let next = here.neighbor(dir)?;
                here = after;
                Some((dir, [x0 + next.x as i16, y0 + next.y as i16]))
            })
            .collect()
    }
}
