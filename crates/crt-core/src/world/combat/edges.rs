//! A scenario border divides saved maps, not two adjacent combatants.
//! Resolve the blow where the target lives so its spawn slot, corpse,
//! drops and any secondary deaths keep the right origin.
use std::{mem::swap, sync::Arc};

use crate::{
    world::{gates, mounts::Mounts, vehicles::VehicleSight, zones::Zone},
    ActiveExplosive, Direction, Monster, MonsterAttitude, Outcome, Point, World,
};

/// The other half of an in-progress exchange. A blast may act on the
/// survivor's own map, including collisions, before the next wave starts.
#[derive(Clone, Debug)]
pub(in crate::world) struct EdgeCombat<'a> {
    /// The survivor in signed coordinates relative to the attacker's map.
    pub(in crate::world) player: [i32; 2],
    /// Sight before a blast changes terrain or fills the far side with smoke.
    pub(in crate::world) visible: Option<Arc<crt_kernel::BitGrid256>>,
    area: Arc<Zone<'a>>,
    active: Option<String>,
    sight: VehicleSight,
    explosives: Vec<ActiveExplosive>,
    mounts: Option<Mounts>,
}

impl EdgeCombat<'_> {
    /// Translate a square of the target map onto the survivor's map.
    pub(in crate::world) fn project(&self, p: Point) -> [i32; 2] {
        let (dx, dy) = delta(self.player, p);
        [
            i32::from(self.area.player.x) + dx,
            i32::from(self.area.player.y) + dy,
        ]
    }
}

fn delta([x, y]: [i32; 2], p: Point) -> (i32, i32) {
    (i32::from(p.x) - x, i32::from(p.y) - y)
}

fn adjacent(origin: [i32; 2], p: Point) -> bool {
    let (x, y) = delta(origin, p);
    x.abs().max(y.abs()) == 1
}

impl<'a> World<'a> {
    /// An operation on a parked map must not use the square reserved for
    /// reentry to measure a weapon's range or the direction of a blow.
    pub(in crate::world) fn melee_delta(&self, target: Point) -> (i32, i32) {
        delta(
            self.zones.edge.as_ref().map_or(
                [i32::from(self.player.x), i32::from(self.player.y)],
                |edge| edge.player,
            ),
            target,
        )
    }

    fn edge_melee_enabled(&self) -> bool {
        let Point { x, y } = self.player;
        (x == 0 || y == 0 || x + 1 == self.map.width() || y + 1 == self.map.height())
            && self.in_wave(gates::COMBAT_EDGE_MELEE)
            && self.scenario_origin().is_some()
            && self.boarded_vehicle().is_none()
            && !self.is_riding()
            && self.vehicle_at(self.player).is_none()
    }

    /// The position in the neighboring map, in signed local squares.
    fn edge_player_in(&self, id: &str) -> Option<[i32; 2]> {
        self.edge_player_within(id, 1)
    }

    fn edge_player_within(&self, id: &str, margin: i32) -> Option<[i32; 2]> {
        let [x, y, z] = self.map.absolute_position(self.player)?;
        let area = self.zones.parked.get(id)?;
        let [ox, oy, oz] = area.map.native.as_ref()?.origin;
        (oz == z
            && (-margin..=i32::from(area.map.width()) - 1 + margin).contains(&(x - ox))
            && (-margin..=i32::from(area.map.height()) - 1 + margin).contains(&(y - oy)))
        .then_some([x - ox, y - oy])
    }

    pub(in crate::world) fn edge_reach_enabled(&self) -> bool {
        self.in_wave(gates::COMBAT_EDGE_REACH)
            && self.reaches_squares()
            && self.scenario_origin().is_some()
            && self.boarded_vehicle().is_none()
            && !self.is_riding()
    }

    /// Resolve a signed coordinate relative to the active map to either the
    /// active zone (`None`) or an already-parked same-level neighbor zone.
    pub(in crate::world) fn zone_at_signed(
        &self,
        rel: [i32; 2],
    ) -> Option<(Option<String>, Point)> {
        if (0..i32::from(self.map.width())).contains(&rel[0])
            && (0..i32::from(self.map.height())).contains(&rel[1])
        {
            return Some((
                None,
                Point {
                    x: rel[0] as u16,
                    y: rel[1] as u16,
                },
            ));
        }
        let [sx, sy, z] = self.map.native.as_ref()?.origin;
        let (ax, ay) = (sx + rel[0], sy + rel[1]);
        for (id, area) in &self.zones.parked {
            let Some([ox, oy, oz]) = area.map.native.as_ref().map(|n| n.origin) else {
                continue;
            };
            if oz == z
                && (0..i32::from(area.map.width())).contains(&(ax - ox))
                && (0..i32::from(area.map.height())).contains(&(ay - oy))
            {
                return Some((
                    Some(id.clone()),
                    Point {
                        x: (ax - ox) as u16,
                        y: (ay - oy) as u16,
                    },
                ));
            }
        }
        None
    }

    /// Resolve a signed offset from the survivor to a square on an already-parked
    /// same-level neighbor zone for cross-border reach weapons.
    pub fn reach_neighbor_at(&self, offset: [i16; 2]) -> Option<(String, Point)> {
        if !self.edge_reach_enabled() {
            return None;
        }
        let rel = [
            i32::from(self.player.x) + i32::from(offset[0]),
            i32::from(self.player.y) + i32::from(offset[1]),
        ];
        match self.zone_at_signed(rel)? {
            (Some(id), at) => Some((id, at)),
            (None, _) => None,
        }
    }

    /// Unlike a walk, a bump requires an occupant at the exact destination.
    /// Neither the guide's nearest open exit nor a preview can supply one.
    pub fn scenario_melee_target(&self, dir: Direction) -> bool {
        if !self.edge_melee_enabled() {
            return false;
        }
        let Some((id, at)) = self.scenario_neighbor(dir) else {
            return false;
        };
        self.vehicle_in_zone(&id, at).is_none()
            && (self.npc_in_zone(&id, at).is_some_and(|npc| npc.hostile)
                || self.zones.parked[&id]
                    .monsters
                    .iter()
                    .any(|m| m.position == at && !self.befriended(m)))
    }

    /// Swap the same two maps in either direction. Fuses and the vehicle
    /// index use local coordinates, so neither can follow a map change.
    fn swap_combat_area(&mut self, id: &str, edge: &mut EdgeCombat<'a>) {
        let area = Arc::make_mut(&mut edge.area);
        self.swap_area_contents(area);
        swap(&mut self.player, &mut area.player);
        swap(&mut self.charger, &mut area.charger);
        swap(&mut self.unplaced_monsters, &mut area.unplaced);
        swap(&mut self.zones.active, &mut edge.active);
        swap(&mut self.mounts, &mut edge.mounts);
        if let Some(fleet) = &mut self.fleet {
            swap(&mut fleet.sight, &mut edge.sight);
        }
        if let Some(ranged) = &mut self.ranged {
            swap(&mut ranged.explosives, &mut edge.explosives);
        }
        self.swap_parked_fields(id);
    }

    pub(in crate::world) fn with_edge_combat<T>(
        &mut self,
        id: &str,
        f: impl FnOnce(&mut Self) -> T,
    ) -> Option<T> {
        let player = self.edge_player_in(id)?;
        self.with_edge_player(id, player, f)
    }

    pub(in crate::world) fn with_edge_reach<T>(
        &mut self,
        id: &str,
        f: impl FnOnce(&mut Self) -> T,
    ) -> Option<T> {
        let player = self.edge_player_within(id, i32::from(self.reach()).max(1))?;
        self.with_edge_player(id, player, f)
    }

    fn with_edge_player<T>(
        &mut self,
        id: &str,
        player: [i32; 2],
        f: impl FnOnce(&mut Self) -> T,
    ) -> Option<T> {
        let mut edge = Box::new(EdgeCombat {
            player,
            visible: None,
            area: self.zones.parked.remove(id)?,
            active: Some(id.to_owned()),
            sight: VehicleSight::default(),
            explosives: Vec::new(),
            mounts: None,
        });
        let reserved = edge.area.player;
        self.swap_combat_area(id, &mut edge);
        self.zones.edge = Some(edge);
        if self.vehicles().any(|v| v.zone == id) {
            self.refresh_vehicle_sight();
        }
        let result = f(self);
        let mut edge = self.zones.edge.take().expect("edge combat");
        self.player = reserved;
        self.swap_combat_area(id, &mut edge);
        self.zones.parked.insert(id.to_owned(), edge.area);
        Some(result)
    }

    /// Local effects on a survivor, such as a blast throwing them into a
    /// wall, must resolve against their own ground, actors and traps. Feed
    /// any displacement back into the next attack's signed coordinates.
    pub(in crate::world) fn with_survivor_area<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let Some(mut edge) = self.zones.edge.take() else {
            return f(self);
        };
        let id = self.active_zone().to_owned();
        self.swap_combat_area(&id, &mut edge);
        // Observation and sound on this side can still reach the other map.
        self.zones.parked.insert(id.clone(), edge.area);
        let before = self.player;
        let result = f(self);
        edge.area = self.zones.parked.remove(&id).expect("edge combat");
        edge.player[0] += i32::from(self.player.x) - i32::from(before.x);
        edge.player[1] += i32::from(self.player.y) - i32::from(before.y);
        self.swap_combat_area(&id, &mut edge);
        self.zones.edge = Some(edge);
        result
    }

    /// Only a secondary effect needs sight beyond the adjacent combatants.
    pub(in crate::world) fn capture_edge_sight(&mut self) {
        if self.zones.edge.is_none() || self.senses.is_none() {
            return;
        }
        let id = self.active_zone().to_owned();
        let visible = self.with_survivor_area(|world| world.combat_edge_sight(&id));
        self.zones.edge.as_mut().expect("edge combat").visible = visible;
    }

    pub(in crate::world) fn strike_across_edge(
        &mut self,
        dir: Direction,
        cost: &mut u32,
    ) -> Outcome {
        let Some((id, at)) = self.scenario_neighbor(dir) else {
            return Outcome::Blocked;
        };
        let outcome = self
            .with_edge_combat(&id, |w| {
                if w.npc_at(at).is_some_and(|npc| npc.hostile) {
                    w.strike_npc(at, cost)
                } else if let Some(i) = w.zombies.iter().position(|m| m.position == at) {
                    w.strike(i, cost, false)
                } else {
                    Outcome::Blocked
                }
            })
            .unwrap_or(Outcome::Blocked);
        if outcome != Outcome::Blocked {
            self.touch_parked_area(&id);
        }
        outcome
    }

    fn edge_attacker(&self, player: [i32; 2], m: &Monster<'_>) -> bool {
        adjacent(player, m.position)
            && m.attitude_at_distance(1, self.has_attention()) == MonsterAttitude::Attack
            && !m.is_hallucination()
            && !m.on_survivors_side()
            && !self.gait_flag(m, "IMMOBILE")
            && !self.gait_flag(m, "RIDEABLE_MECH")
            && !m.has_monster_flag("PACIFIST")
            && m.stats.melee_dice > 0
            && m.stats.attack_cost > 0
            && (m.stats.melee_dice_sides > 0
                || self.combat_enabled()
                    && self
                        .monster_def(m)
                        .is_some_and(|def| def.combat.melee_damage.iter().any(|u| u.amount > 0)))
    }

    /// The offscreen turn must skip these actors, including when an attack
    /// only earned part of the moves needed for their next swing.
    pub(in crate::world) fn edge_attackers_in(&self, id: &str) -> Vec<usize> {
        if !self.edge_melee_enabled() {
            return Vec::new();
        }
        let Some(player) = self.edge_player_in(id) else {
            return Vec::new();
        };
        self.zones.parked[id]
            .monsters
            .iter()
            .filter(|m| {
                self.edge_attacker(player, m) && self.vehicle_in_zone(id, m.position).is_none()
            })
            .map(Monster::spawn_index)
            .collect()
    }

    pub(in crate::world) fn has_edge_attackers(&self) -> bool {
        self.edge_melee_enabled()
            && self
                .zones
                .parked
                .keys()
                .any(|id| !self.edge_attackers_in(id).is_empty())
    }

    /// The live turn loop has paid for time and advanced the survivor.
    /// Adjacent monsters spend only their own move credit, in area and
    /// spawn order. A defensive counter can remove the attacker or its peers.
    pub(in crate::world) fn advance_edge_melee(&mut self, start: u64, now: u64) {
        if !self.edge_melee_enabled() {
            return;
        }
        let turns = self
            .zones
            .parked
            .keys()
            .filter_map(|id| {
                let slots = self.edge_attackers_in(id);
                (!slots.is_empty()).then(|| (id.clone(), slots))
            })
            .collect::<Vec<_>>();
        for (id, slots) in turns {
            self.with_edge_combat(&id, |w| {
                for slot in slots {
                    if w.hp == 0 {
                        break;
                    }
                    w.edge_monster_turn(slot, start, now);
                }
            });
            self.touch_parked_area(&id);
            if self.hp == 0 {
                break;
            }
        }
    }

    fn edge_monster_turn(&mut self, slot: usize, start: u64, now: u64) {
        let Some(i) = self.monster_index(slot) else {
            return;
        };
        let actor = &self.zombies[i];
        let from = actor.offspring.map_or(start, |b| start.max(b.born_at));
        let until = actor.disabled_until();
        if until > from {
            self.zombies[i].credit = 0;
        }
        let from = from.max(until);
        let actor = &self.zombies[i];
        if from >= now || actor.cannot_act(now) || actor.bound().is_some() || actor.webbed() > 0 {
            return;
        }
        let speed = self.monster_speed(actor, from);
        let moves = self.earned_moves(actor, from, now, speed, 1);
        self.zombies[i].earn_moves(moves);
        while let Some(i) = self.monster_index(slot) {
            let player = self.zones.edge.as_ref().expect("edge combat").player;
            let actor = &self.zombies[i];
            if self.hp == 0 || !self.edge_attacker(player, actor) || actor.disabled_until() > now {
                break;
            }
            if !self.spend_melee_attack(i, now) {
                break;
            }
        }
    }
}
