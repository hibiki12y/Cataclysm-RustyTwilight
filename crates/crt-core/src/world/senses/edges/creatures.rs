//! The visible creature behind a neighbor's sprite, with the stable identity
//! needed by safe mode across a visit and the subsequent return.

use super::{slot, BTreeMap, EdgeSquare, MapLibrary, Point, World, VIEW};
use crate::{
    community::Npc,
    world::survey::{offset_bearing, offset_distance},
    Direction, Monster, MonsterAttitude, Rank,
};

/// One visible occupant of a parked map. A name or id is only available if
/// the current sight pass actually drew this creature.
#[derive(Clone, Copy)]
pub struct EdgeCreature<'w, 'a> {
    /// Signed offsets on the active map's axes, before the web window padding.
    pub at: [i16; 2],
    pub distance: u16,
    pub bearing: Option<Direction>,
    pub rank: Option<Rank>,
    pub subject: EdgeSubject<'w, 'a>,
}

#[derive(Clone, Copy)]
pub enum EdgeSubject<'w, 'a> {
    Monster {
        zone: &'w str,
        monster: &'w Monster<'a>,
        attitude: MonsterAttitude,
    },
    Resident(&'w Npc),
}

impl<'a> World<'a> {
    /// Check a parked speaker from the body, including during restore when
    /// there is no map library. Only populated floors can carry a resident.
    /// Test the signed displacement before projecting onto the sight window.
    pub(in crate::world) fn sees_parked_resident(&self, npc: &Npc, limit: u16) -> bool {
        let Some([x, y, z]) = self.map.absolute_position(self.player) else {
            return false;
        };
        let Some([sx, sy, sz]) = self
            .zones
            .parked
            .get(&npc.zone)
            .and_then(|area| area.map.absolute_position(npc.position))
        else {
            return false;
        };
        if z != sz || x.abs_diff(sx).max(y.abs_diff(sy)) > u32::from(limit.min(VIEW)) {
            return false;
        }
        let eyes = Point { x: VIEW, y: VIEW };
        let at = Point {
            x: (i32::from(VIEW) + (sx - x)) as u16,
            y: (i32::from(VIEW) + (sy - y)) as u16,
        };
        if self.distance_to(eyes, at) > limit
            || self
                .vehicle_in_zone(&npc.zone, npc.position)
                .is_some_and(|v| self.roofed_at(v, npc.position))
        {
            return false;
        }
        // A blinded observer can feel adjacent terrain, but cannot identify
        // its occupants. Match Window::parked_objects and the live scene.
        let pass = self.sight_pass();
        if pass.blindfold || pass.sight.blinded {
            return false;
        }
        let p = [at.x, at.y];
        self.edge_window(&pass, None, None).is_some_and(|window| {
            window.squares[slot(p)]
                .cell
                .is_some_and(|cell| window.visible(p, cell))
        })
    }

    /// Run the same visibility checks as the web view, including camouflage,
    /// vehicle roofs, curtains and corners. Avoid building a view when no
    /// parked creature could be in range. The lookup never creates a visit.
    pub fn visible_edge_creatures(&self, maps: &MapLibrary) -> Vec<EdgeCreature<'_, 'a>> {
        self.collect_edge_creatures(|| {
            let pass = self.sight_pass_at(self.peeked.unwrap_or(self.player));
            self.visible_scenario_edges_at(&pass, maps)
        })
    }

    /// Reuse the web scene's sight pass for the nearby HUD and list. Memory
    /// squares have no occupants, even when the parked map still has them.
    pub fn creatures_on_edges(&self, edges: &[EdgeSquare<'a>]) -> Vec<EdgeCreature<'_, 'a>> {
        self.collect_edge_creatures(|| edges)
    }

    fn collect_edge_creatures<S: AsRef<[EdgeSquare<'a>]>>(
        &self,
        edges: impl FnOnce() -> S,
    ) -> Vec<EdgeCreature<'_, 'a>> {
        let mut result = Vec::new();
        let Some(floor) = &self.map.native else {
            return result;
        };
        if self.zones.parked.is_empty() || self.scenario_origin().is_none() || self.senses.is_none()
        {
            return result;
        }
        let [x, y, z] = floor.origin;
        let eyes = self.peeked.unwrap_or(self.player);
        let mut monsters = BTreeMap::new();
        let mut residents = BTreeMap::new();
        for (id, area) in &self.zones.parked {
            let Some(neighbor) = &area.map.native else {
                continue;
            };
            let [sx, sy, sz] = neighbor.origin;
            if sz != z
                || sx.abs_diff(x) > u32::from(self.map.width())
                || sy.abs_diff(y) > u32::from(self.map.height())
            {
                continue;
            }
            let project = |p: Point| {
                let px = sx - x + i32::from(p.x);
                let py = sy - y + i32::from(p.y);
                (px.abs_diff(i32::from(eyes.x))
                    .max(py.abs_diff(i32::from(eyes.y)))
                    <= u32::from(VIEW))
                .then_some([px as i16, py as i16])
            };
            for monster in area.monsters.iter().filter(|m| m.hp > 0) {
                if let Some(at) = project(monster.position) {
                    monsters.insert(at, (id.as_str(), monster));
                }
            }
            for npc in self.npcs().filter(|n| n.alive() && n.zone == *id) {
                if let Some(at) = project(npc.position) {
                    residents.insert(at, npc);
                }
            }
        }
        if monsters.is_empty() && residents.is_empty() {
            return result;
        }
        let ranked = !self.inattentive();
        for &square in edges().as_ref() {
            let EdgeSquare::Shown { at, objects, .. } = square else {
                continue;
            };
            if objects.monster.is_none() && objects.resident.is_none() {
                continue;
            }
            let dx = at[0].abs_diff(self.player.x as i16);
            let dy = at[1].abs_diff(self.player.y as i16);
            let sighting = |subject, rank| EdgeCreature {
                at,
                distance: offset_distance(dx, dy),
                bearing: offset_bearing(
                    i64::from(at[0]) - i64::from(self.player.x),
                    i64::from(at[1]) - i64::from(self.player.y),
                ),
                rank: ranked.then_some(rank),
                subject,
            };
            if let Some(&(zone, monster)) = monsters.get(&at) {
                if objects.monster == Some(monster.kind)
                    && objects.monster_slot == Some(monster.spawn_index())
                {
                    let attitude = self.monster_attitude_at_distance(monster, dx.max(dy));
                    result.push(sighting(
                        EdgeSubject::Monster {
                            zone,
                            monster,
                            attitude,
                        },
                        Rank::monster(attitude),
                    ));
                }
            }
            if let Some(&npc) = residents.get(&at) {
                if objects.resident == Some((npc.id, npc.hostile)) {
                    result.push(sighting(
                        EdgeSubject::Resident(npc),
                        self.resident_rank(npc),
                    ));
                }
            }
        }
        result
    }
}
