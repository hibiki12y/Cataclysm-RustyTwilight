//! Choose one action from the current line of sight, then charge it
//! once. Every bullet resolves against the world left by the last one.
use super::AimTarget;
use crate::{
    catalog::{Firearm, Round},
    world::{combat::Target as CombatTarget, gates},
    Monster, MonsterAttitude, Point, World,
};

/// Spawn slots, resident ids, and vehicle part indices outlive changes in
/// vector indices. The survivor has no slot and may share a square with a mount.
#[derive(Clone, Copy)]
struct Target {
    defender: CombatTarget,
    position: Point,
    shots: u16,
}

impl Target {
    fn aim_target(self) -> Option<AimTarget> {
        match self.defender {
            CombatTarget::Resident(id) => Some(AimTarget::Resident(id)),
            CombatTarget::Player | CombatTarget::Monster(_) | CombatTarget::Vehicle { .. } => None,
        }
    }
}

enum Action<'a> {
    Aim { target: Option<AimTarget> },
    Fire { target: Target, round: &'a Round },
}

struct Plan<'a> {
    gun: &'a Firearm,
    action: Action<'a>,
}

impl<'a> World<'a> {
    pub(in crate::world) fn protected_square(&self, p: Point) -> bool {
        p == self.player
            || self
                .zombies
                .iter()
                .any(|m| m.position == p && m.attitude(self.player) != MonsterAttitude::Attack)
    }

    /// BN `find_target_vehicle` (`src/mattack_actors.cpp:675-735`): pick the
    /// nearest moving vehicle in `range`, preferring visible `CONTROLS` parts
    /// and otherwise the first visible vehicle square along the line of sight.
    fn find_target_vehicle(
        &self,
        index: usize,
        gun: &Firearm,
        range: u16,
        now: u64,
    ) -> Option<Target> {
        let actor = &self.zombies[index];
        let origin = actor.position;
        let zone = self.active_zone();
        let mut best_dist = range;
        let mut best: Option<(u16, u32, usize, Point)> = None;

        for v in self
            .vehicles()
            .filter(|v| v.zone == zone && v.speed != 0 && v.folded_item.is_none())
        {
            let mut found_controls = false;
            for (part_idx, part) in v.parts.iter().enumerate() {
                if !self.is_vehicle_controls(v, part_idx) {
                    continue;
                }
                let Some(part_pos) = v.position(part.offset) else {
                    continue;
                };
                let dist = self.distance_to(origin, part_pos);
                if dist == 0
                    || dist > best_dist
                    || !self.sees_actor_at(actor, part_pos, 100, now)
                    || gun.shots_at(dist).is_none()
                {
                    continue;
                }
                let key = (dist, v.id, part_idx, part_pos);
                if best.map_or(true, |b| (key.0, key.1, key.2) < (b.0, b.1, b.2)) {
                    best_dist = dist;
                    best = Some(key);
                    found_controls = true;
                }
            }
            if found_controls {
                continue;
            }
            for p in origin.line_to(v.origin) {
                if !self.sees_actor_at(actor, p, 100, now) {
                    break;
                }
                if let Some((part_idx, _)) = v
                    .parts
                    .iter()
                    .enumerate()
                    .find(|(_, part)| v.position(part.offset) == Some(p))
                {
                    let dist = self.distance_to(origin, p);
                    if dist > 0 && dist <= best_dist && gun.shots_at(dist).is_some() {
                        let key = (dist, v.id, part_idx, p);
                        if best.map_or(true, |b| (key.0, key.1, key.2) < (b.0, b.1, b.2)) {
                            best_dist = dist;
                            best = Some(key);
                        }
                    }
                    break;
                }
                if self.map.at(p).map_or(true, |c| !c.transparent()) {
                    break;
                }
            }
        }
        best.map(|(dist, id, part, position)| Target {
            defender: CombatTarget::Vehicle { id, part },
            position,
            shots: gun.shots_at(dist).expect("checked range band"),
        })
    }

    fn gun_target(&self, index: usize, gun: &Firearm, range: u16, now: u64) -> Option<Target> {
        use MonsterAttitude::{Attack, Friend};
        let actor = &self.zombies[index];
        let origin = actor.position;
        let attitude = actor.attitude(self.player);
        let gun_targets = self.in_wave(gates::COMBAT_GUN_TARGETS);
        let candidate = |m: Option<&Monster<'_>>| {
            let position = m.map_or(self.player, |m| m.position);
            let distance = self.distance_to(origin, position);
            if distance == 0 || distance > range {
                return None;
            }
            let defender = m.map_or(CombatTarget::Player, |m| {
                CombatTarget::Monster(m.spawn_index)
            });
            let target = Target {
                defender,
                position,
                shots: gun.shots_at(distance)?,
            };
            Some((distance, target))
        };
        // A hostile gunner does not look for people on the way. From the
        // cover rules on a shooter asks for sight and range, as BN does:
        // what stands in the way takes its share of the shot.
        let reckless = attitude != Friend && self.in_wave(gates::COMBAT_LINE_OF_FIRE);
        let cover = self.in_wave(gates::COMBAT_COVER_DAMAGE);
        let clear = |t: &Target| {
            origin.line_to(t.position).all(|p| {
                (cover || self.map.standing_cost(p).is_some() && !self.vehicle_obstacle(p))
                    && (reckless || self.npc_at(p).is_none())
                    && (attitude != Friend || !self.protected_square(p))
            })
        };
        // Another monster (or resident under COMBAT_GUN_TARGETS) that is nearer
        // takes the gun off the survivor.
        if let Some(quarry) = self.quarry(index, now) {
            if let Some(slot) = quarry.hunted() {
                let prey = self.monster_index(slot);
                let target = candidate(Some(&self.zombies[prey?]))?.1;
                return clear(&target).then_some(target);
            }
            if quarry.is_resident() {
                if gun_targets {
                    let id = self.hunted_resident(actor.spawn_index)?;
                    let resident = self.npc(id)?;
                    let position = resident.position;
                    let distance = self.distance_to(origin, position);
                    if distance == 0 || distance > range {
                        return None;
                    }
                    let target = Target {
                        defender: CombatTarget::Resident(id),
                        position,
                        shots: gun.shots_at(distance)?,
                    };
                    return clear(&target).then_some(target);
                }
            } else {
                return None;
            }
        }
        if attitude == Friend {
            // Rule out distant enemies before lighting or tracing a line.
            // Stop at the nearest safe target, using spawn order to break ties.
            let mut targets: Vec<_> = self
                .zombies
                .iter()
                .filter(|m| m.attitude(self.player) == Attack)
                .filter_map(|m| candidate(Some(m)))
                .collect();
            targets.sort_unstable_by_key(|(distance, t)| match t.defender {
                CombatTarget::Monster(slot) => (*distance, slot),
                _ => (*distance, usize::MAX),
            });
            return targets
                .into_iter()
                .map(|(_, t)| t)
                .find(|t| self.sees_actor_at(actor, t.position, 100, now) && clear(t));
        }
        if attitude == Attack && self.sees_survivor(actor, now) {
            if let Some((_, target)) = candidate(None) {
                if clear(&target) {
                    return Some(target);
                }
            }
        } else if self.targets_mount(index, now) {
            if let Some(mount) = self.ridden_animal() {
                if let Some((_, target)) = candidate(Some(mount)) {
                    if clear(&target) {
                        return Some(target);
                    }
                }
            }
        }
        if gun_targets && gun.target_moving_vehicles {
            return self.find_target_vehicle(index, gun, range, now);
        }
        None
    }

    pub(super) fn gun_threat(&self, index: usize, now: u64) -> bool {
        let actor = &self.zombies[index];
        let ammo = actor.ammunition();
        self.firearms(actor).iter().any(|gun| {
            let clock = actor.gun_clock(&gun.id);
            gun.aim.player
                && !clock.disabled
                && clock.aimed_until > now
                && gun.loaded(&ammo).is_some_and(|(round, _)| {
                    self.gun_target(index, gun, round.shot.range, now)
                        .is_some_and(|t| matches!(t.defender, CombatTarget::Player))
                })
        })
    }

    /// A preview never spends ammunition, creates a clock or rolls for a hit.
    fn gun_plan(&self, index: usize, now: u64) -> Option<Plan<'a>> {
        let actor = &self.zombies[index];
        let guns = self.firearms(actor);
        if guns.is_empty() || actor.credit == 0 || actor.is_docile() || actor.timers.disarmed {
            return None;
        }
        let ammo = actor.ammunition();
        guns.iter().find_map(|gun| {
            let clock = actor.gun_clock(&gun.id);
            if clock.disabled || clock.ready_at > now {
                return None;
            }
            let (round, available) = gun.loaded(&ammo)?;
            let mut target = self.gun_target(index, gun, round.shot.range, now)?;
            let requires_aim = match target.defender {
                CombatTarget::Player => gun.aim.player,
                CombatTarget::Monster(_) => gun.aim.monster,
                CombatTarget::Resident(_) => gun.aim.npc,
                CombatTarget::Vehicle { .. } => false,
            };
            let action = if requires_aim && clock.aimed_until <= now {
                Action::Aim {
                    target: target.aim_target(),
                }
            } else {
                target.shots = u32::from(target.shots).min(available) as u16;
                Action::Fire { target, round }
            };
            Some(Plan { gun, action })
        })
    }

    pub(in crate::world) fn try_firearm(&mut self, index: usize, now: u64) -> bool {
        let Some(Plan { gun, action }) = self.gun_plan(index, now) else {
            return false;
        };
        let actor = &mut self.zombies[index];
        let (origin, kind) = (actor.position, actor.kind);
        let aim_target = match &action {
            Action::Aim { target } => *target,
            Action::Fire { target, .. } => target.aim_target(),
        };
        actor.timers.guns.entry(gun.id.clone()).or_default().start(
            gun,
            now,
            matches!(action, Action::Aim { .. }),
            aim_target,
        );
        let volume = match action {
            Action::Aim { .. } => {
                actor.charge_moves(u32::from(gun.aim.cost));
                gun.aim.volume
            }
            Action::Fire { target, round } => {
                actor.charge_moves(u32::from(gun.fire_cost));
                self.fire_burst(index, gun, round, target, now);
                round.volume
            }
        };
        if volume > 0 {
            self.monster_noise(kind, origin, volume, now);
        }
        true
    }

    /// Fire the gun of an attack that chose its target itself. False without
    /// a round for it.
    pub(in crate::world) fn fire_coded_gun(
        &mut self,
        slot: usize,
        gun: &Firearm,
        defender: CombatTarget,
        now: u64,
    ) -> bool {
        let (Some(index), Some(position)) =
            (self.monster_index(slot), self.target_square(defender))
        else {
            return false;
        };
        let actor = &self.zombies[index];
        let (origin, kind, ammo) = (actor.position, actor.kind, actor.ammunition().into_owned());
        let Some((round, available)) = gun.loaded(&ammo) else {
            return false;
        };
        let shots = gun.shots_at(self.distance_to(origin, position));
        let target = Target {
            defender,
            position,
            shots: u32::from(shots.unwrap_or(1)).min(available) as u16,
        };
        self.fire_burst(index, gun, round, target, now);
        self.monster_noise(kind, origin, round.volume, now);
        true
    }

    fn fire_burst(&mut self, index: usize, gun: &Firearm, round: &Round, target: Target, now: u64) {
        let actor = &self.zombies[index];
        let origin = actor.position;
        let slot = actor.spawn_index;
        let mut ammo = actor.ammunition().into_owned();
        for ordinal in 0..target.shots {
            let Ok(shooter) = self.zombies.binary_search_by_key(&slot, |m| m.spawn_index) else {
                return;
            };
            if self.hp == 0 || self.zombies[shooter].position != origin {
                break;
            }
            let still_there = match target.defender {
                CombatTarget::Player => self.player == target.position,
                CombatTarget::Monster(id) => self
                    .zombies
                    .binary_search_by_key(&id, |m| m.spawn_index)
                    .is_ok_and(|i| self.zombies[i].position == target.position),
                CombatTarget::Resident(id) => {
                    self.npc(id).is_some_and(|r| r.position == target.position)
                }
                CombatTarget::Vehicle { id, .. } => self
                    .vehicles()
                    .find(|v| v.id == id)
                    .is_some_and(|v| v.zone == self.active_zone() && v.speed != 0),
            };
            if !still_there {
                break;
            }
            if gun.ammo_per_shot > 0 {
                let count = ammo.get_mut(&round.id).expect("loaded cartridge");
                *count -= u32::from(gun.ammo_per_shot);
                if *count == 0 {
                    ammo.remove(&round.id);
                }
            }
            match target.defender {
                CombatTarget::Player => {
                    self.fire_gun_payload(shooter, None, gun, round, ordinal, now);
                }
                CombatTarget::Monster(id) => {
                    if let Ok(i) = self.zombies.binary_search_by_key(&id, |m| m.spawn_index) {
                        self.fire_gun_payload(shooter, Some(i), gun, round, ordinal, now);
                    }
                }
                CombatTarget::Resident(_) | CombatTarget::Vehicle { .. } => {
                    self.fire_at(shooter, target.defender, gun, round, ordinal, now);
                }
            }
        }
        if let Ok(i) = self.zombies.binary_search_by_key(&slot, |m| m.spawn_index) {
            self.zombies[i].set_ammunition(ammo);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{vehicles::VehicleCatalog, Calendar, Catalog, Direction, MapSpec, Survivor, Wave};
    use serde_json::json;
    use std::sync::OnceLock;

    const PLAYER: Point = Point { x: 0, y: 0 };
    const TURRET: Point = Point { x: 1, y: 2 };
    const CAR: Point = Point { x: 6, y: 2 };

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            Catalog::from_json(
                &json!([
                    {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".","flags":["FLAT","TRANSPARENT"]},
                    {"type":"terrain","id":"t_wall","name":"wall","move_cost":0,"symbol":"#","flags":[]},
                    {"type":"ammunition_type","id":"9mm","name":"9mm","default":"9mm"},
                    {"type":"GUN","id":"t_gun","name":"turret gun","skill":"pistol","ammo":"9mm","clip_size":10,"range":16,"dispersion":10,"recoil":30,"reload":80,"weight":"1 kg","volume":"1 L"},
                    {"type":"AMMO","id":"9mm","name":"9mm","ammo_type":"9mm","range":16,"damage":{"damage_type":"bullet","amount":10},"dispersion":10,"recoil":120,"count":10,"weight":"10 g","volume":"10 ml"},
                    {"type":"MONSTER","id":"mon_turret_veh","name":"veh turret","default_faction":"bot","speed":100,"hp":50,"vision_day":20,"vision_night":20,"aggression":100,"morale":100,"flags":["SEES","IMMOBILE"],"starting_ammo":{"9mm":10},"special_attacks":[{"type":"gun","cooldown":1,"gun_type":"t_gun","ammo_type":["9mm"],"move_cost":150,"targeting_cost":100,"targeting_timeout":8,"require_targeting_player":true,"target_moving_vehicles":true,"ranges":[[0,16,"SINGLE"]]}]},
                    {"type":"base_weather","id":"default","spring_temp":20,"summer_temp":20,"autumn_temp":20,"winter_temp":20,"base_wind":"0 km/h","base_wind_season_variation":100,"temperature_noise_amplitude":0,"temperature_daily_amplitude":0,"weather_types":["clear"]},
                    {"type":"weather_type","id":"clear","precip":"none"}
                ])
                .to_string(),
            )
            .unwrap()
        })
    }

    fn fleet() -> &'static VehicleCatalog {
        static FLEET: OnceLock<VehicleCatalog> = OnceLock::new();
        FLEET.get_or_init(|| {
            VehicleCatalog::from_json(
                &json!([
                    {"type":"vehicle_part","id":"frame","name":{"str":"frame"},"item":"frame","symbol":"#","location":"structure","durability":200,"flags":["OPAQUE"]},
                    {"type":"vehicle_part","id":"controls","name":{"str":"controls"},"item":"controls","symbol":"h","location":"on_floor","durability":200,"flags":["CONTROLS","SEAT","BOARDABLE"]},
                    {"type":"vehicle","id":"cart","name":"cart","parts":[{"x":0,"y":0,"parts":["frame","controls"]}]}
                ])
                .to_string(),
            )
            .unwrap()
        })
    }

    /// `find_target_vehicle` ignores parked vehicles (`speed == 0`) and picks
    /// the working `CONTROLS` part of a moving vehicle (`speed != 0`) without
    /// requiring an aim turn.
    #[test]
    fn find_target_vehicle_selects_moving_controls_and_skips_parked() {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [".#........", "##........", ".........."],
            "fill_ter": "t_floor",
            "terrain": { "#": "t_wall" }
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), PLAYER).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.seed_combat(42);
        w.prepare_gun_mods().unwrap();
        w.enable_ranged().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        w.enable_weapon_attacks().unwrap();
        w.enable_monster_guns().unwrap();
        let cal = Calendar::new(0, 12, 14).unwrap();
        w.enable_environment(cal, 1).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        w.enable_web_fields().unwrap();
        w.enable_mobility(0).unwrap();
        w.enable_animal_mounts(175).unwrap();
        w.enable_vehicles(fleet(), cal).unwrap();
        let vid = w.spawn_vehicle("cart", CAR, Direction::East, 100).unwrap();
        w.spawn_monster(TURRET, "mon_turret_veh").unwrap();

        let gun = &w.firearms(&w.zombies[0])[0];
        assert!(w.find_target_vehicle(0, gun, 16, 0).is_none());

        w.set_vehicle_speed(vid, 1);
        let gun = &w.firearms(&w.zombies[0])[0];
        let target = w.find_target_vehicle(0, gun, 16, 0).expect("moving target");
        assert_eq!(target.defender, CombatTarget::Vehicle { id: vid, part: 1 });
        assert_eq!(target.position, CAR);

        // Fires directly without an aim turn.
        w.zombies[0].credit = 200;
        assert!(w.try_firearm(0, 0));
        let m = w.monsters().first().unwrap();
        assert_eq!(w.monster_gun_status(m)[0].shots, 9);
    }

    /// `GunClock::start` updates or clears `target` when firing at a different
    /// target or after the aim clock expires (no stale resident id left behind).
    #[test]
    fn gun_clock_updates_and_clears_aim_target_on_switch_and_expiry() {
        use super::super::{AimTarget, GunClock};
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [".#........", "##........", ".........."],
            "fill_ter": "t_floor",
            "terrain": { "#": "t_wall" }
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), PLAYER).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.prepare_gun_mods().unwrap();
        w.enable_ranged().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        w.enable_weapon_attacks().unwrap();
        w.enable_monster_guns().unwrap();
        w.spawn_monster(TURRET, "mon_turret_veh").unwrap();
        let gun = &w.firearms(&w.zombies[0])[0];

        let mut clock = GunClock::default();
        clock.start(gun, 0, true, Some(AimTarget::Resident(1)));
        assert!(clock.aimed_until > 0);
        assert_eq!(clock.target, Some(AimTarget::Resident(1)));

        // Switching target while firing updates/clears `target`.
        clock.start(gun, 100, false, None);
        assert_eq!(clock.target, None);

        // Expiring aim clears `target`.
        clock.start(gun, 0, true, Some(AimTarget::Resident(2)));
        clock.start(gun, 5000, false, Some(AimTarget::Resident(2)));
        assert_eq!(clock.aimed_until, 0);
        assert_eq!(clock.target, None);
    }
}
