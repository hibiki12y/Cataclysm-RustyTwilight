//! Spawn outside the survivor's field of view. Roaming monsters that
//! later leave active play rejoin at their own square, never the player's.
//! As in BN only the ground level takes them back. Below it they stay put.
use super::*;
use crate::overmap::LevelCoord;

fn can_rejoin(m: &Monster<'_>, now: u64) -> bool {
    m.hp > 0
        && m.bleeding == 0
        && m.spell_effects.is_empty()
        && m.timers.can_rejoin_horde(now)
        && m.definition.is_some_and(|d| {
            d.species.contains("ZOMBIE")
                && d.id != "mon_jabberwock"
                && d.speed > 30
                && !d.flags.contains("IMMOBILE")
                && !d.flags.contains("STATIONARY")
        })
}

fn submap_tile(map: &Map, pos: Submap, index: u16) -> Point {
    // A 24x24 frontier contains exactly four submaps. Use the outer
    // submaps of the expanded valley so arrivals start near an edge.
    let tile = |size: u16, coord: i64, offset: u16| {
        if coord.rem_euclid(2) == 0 {
            offset
        } else {
            size - 12 + offset
        }
    };
    Point {
        x: tile(map.width(), pos.0, index % 12),
        y: tile(map.height(), pos.1, index / 12),
    }
}

impl Hordes {
    fn rejoin(&mut self, pos: Submap, uid: u16, hp: u16) {
        if hp < self.roster[usize::from(uid)].hp {
            self.wounded.insert(uid, hp);
        }
        if let Some(pack) = self
            .packs
            .iter_mut()
            .filter(|p| p.pos == pos)
            .max_by_key(|p| p.members.len())
        {
            let at = pack.members.partition_point(|v| *v < uid);
            pack.members.insert(at, uid);
        } else {
            self.packs.push(Pack {
                pos,
                z: 0,
                target: pos,
                interest: 15,
                city: self.rolls.below(2) == 0,
                members: vec![uid],
            });
        }
    }
}

impl World<'_> {
    pub(super) fn rejoin_hordes(&mut self, life: &mut Lifecycle, hordes: &mut Hordes) {
        for (name, zone) in &mut self.zones.parked {
            let Some(coord) = RegionCoord::from_zone_id(name) else {
                continue;
            };
            if life.pursuits.contains_key(name) || zone.map.elevation() != 0 {
                continue;
            }
            let population = life.zones.get(name).expect("registered zone");
            let mut left = Vec::new();
            for (&slot, origin) in &population.visitors {
                if origin.zone != ORIGIN || population.changed.contains_key(&slot) {
                    continue;
                }
                let Ok(i) = zone.monsters.binary_search_by_key(&slot, |m| m.spawn_index) else {
                    continue;
                };
                let m = &zone.monsters[i];
                if !can_rejoin(m, self.elapsed_moves) {
                    continue;
                }
                hordes.rejoin(
                    Submap::at(coord, &zone.map, m.position),
                    origin.slot as u16,
                    m.hp,
                );
                left.push(slot);
            }
            if !left.is_empty() {
                Arc::make_mut(zone)
                    .monsters
                    .retain(|m| left.binary_search(&m.spawn_index).is_err());
                let population = Arc::make_mut(life.zones.get_mut(name).expect("registered zone"));
                for slot in left {
                    population.visitors.remove(&slot);
                }
            }
        }
    }

    pub(in crate::world) fn arrive_hordes(&mut self) {
        if !self.senses_enabled() || self.hp == 0 || self.map.width() < 24 || self.map.height() < 24
        {
            return;
        }
        let Some(hordes) = self.lifecycle.as_ref().and_then(|l| l.hordes.as_ref()) else {
            return;
        };
        let Some(LevelCoord { region, z }) = LevelCoord::travel_zone(self.active_zone())
            .filter(|level| level.z <= 0 && level.z == self.map.elevation())
        else {
            return;
        };
        let here = |pack: &Pack| pack.z == z && pack.pos.region() == region;
        if !hordes.packs.iter().chain(hordes.below()).any(here) {
            return;
        }
        let mut life = self.lifecycle.take().expect("enabled");
        let hordes = life.hordes.as_mut().expect("enabled");
        let population = Arc::make_mut(
            life.zones
                .get_mut(self.active_zone())
                .expect("active population"),
        );
        let mut arrivals = Vec::new();
        let data = self.map.catalog();
        let base = Submap::center(region);
        // The packs below ground keep their own random stream.
        let (mut packs, mut rolls) = match &mut hordes.underground {
            Some(below) if z < 0 => (std::mem::take(&mut below.packs), below.rolls),
            _ => (std::mem::take(&mut hordes.packs), hordes.rolls),
        };
        for pack in &mut packs {
            if !here(pack) {
                continue;
            }
            let mut sites = (0..144)
                .map(|i| submap_tile(&self.map, pack.pos, i))
                .filter(|&p| {
                    p != self.player
                        && (z < 0 || self.map.outdoors(p))
                        && self.map.standing_cost(p).is_some()
                        && self
                            .map
                            .at(p)
                            .is_some_and(|c| !c.terrain.flags.contains("NO_FLOOR"))
                        && !self.can_see(p)
                        && self.npc_at(p).is_none()
                        && self.vehicle_at(p).is_none()
                        && !self.zombies.iter().any(|m| m.position == p)
                })
                .collect::<Vec<_>>();
            pack.members.retain(|&uid| {
                if sites.is_empty() {
                    return true;
                }
                let slot = (VISITOR..)
                    .find(|s| !population.visitors.contains_key(s))
                    .expect("bounded visitor count");
                let mut actor = hordes
                    .original(data, usize::from(uid), slot)
                    .expect("checked roster");
                let def = actor.definition.expect("generated definition");
                let Some(position) = (0..10).find_map(|_| {
                    if sites.is_empty() {
                        return None;
                    }
                    let p = sites.swap_remove(rolls.below(sites.len() as u64) as usize);
                    self.map
                        .at(p)
                        .filter(|&c| def.allows_water_depth(c))
                        .map(|_| p)
                }) else {
                    return true;
                };
                if let Some(hp) = hordes.wounded.remove(&uid) {
                    actor.hp = hp;
                }
                actor.position = position;
                // A group investigates its last target. Never refresh that
                // target from the player's current location after spawning.
                let mut axis = |n: i64, size: u16| -> u16 {
                    (n * i64::from(size / 2) + i64::from(size / 4) + rolls.below(12) as i64 - 6)
                        .clamp(0, i64::from(size - 1)) as u16
                };
                let goal = Point {
                    x: axis(pack.target.0 - base.0, self.map.width()),
                    y: axis(pack.target.1 - base.1, self.map.height()),
                };
                actor.horde_destination(goal, self.elapsed_moves, pack.interest);
                let i = self.zombies.partition_point(|m| m.spawn_index < slot);
                self.zombies.insert(i, actor);
                population.visitors.insert(
                    slot,
                    Origin {
                        zone: ORIGIN.into(),
                        slot: usize::from(uid),
                        born: 0,
                    },
                );
                arrivals.push(slot);
                false
            });
        }
        packs.retain(|p| !p.members.is_empty());
        match &mut hordes.underground {
            Some(below) if z < 0 => (below.packs, below.rolls) = (packs, rolls),
            _ => (hordes.packs, hordes.rolls) = (packs, rolls),
        }
        self.lifecycle = Some(life);
        let now = self.elapsed_moves;
        for slot in arrivals {
            if let Ok(i) = self.zombies.binary_search_by_key(&slot, |m| m.spawn_index) {
                self.on_monster_trap(i, now);
                if self.hp == 0 {
                    break;
                }
            }
        }
    }
}
