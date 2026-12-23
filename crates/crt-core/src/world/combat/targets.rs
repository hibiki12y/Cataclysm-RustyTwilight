//! One kind of target for every attack: the survivor, a monster, a resident
//! or a vehicle. A target is a live handle. A report outlives it and keeps
//! the saved name of a [`Combatant`] instead.
//!
//! Each kind takes its damage in exactly one function:
//!
//! | target | function |
//! |---|---|
//! | survivor | `resolve_impact` in `combat/armor.rs` |
//! | monster | `resolve_creature_damage` in `combat/mounted.rs`, or `damage_monster` for the survivor's own blows, which earn the kill |
//! | resident | `hit_resident` in `community/turns.rs` |
//! | vehicle | `hit_vehicle` below |
use super::{AttackReport, Combatant, DamageReport, Impact};
use crate::{Point, World};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::world) enum Target {
    Player,
    /// Spawn slot of the monster. The deaths of others do not change it.
    Monster(usize),
    /// Permanent id of the resident.
    Resident(u32),
    /// Permanent id of the vehicle and the struck part.
    Vehicle {
        id: u32,
        part: usize,
    },
}

impl World<'_> {
    /// Whoever stands on this square, or the vehicle on it. A mount comes
    /// before its rider, and an occupant before the vehicle.
    pub(in crate::world) fn target_at(&self, at: Point) -> Option<Target> {
        if let Some(m) = self.zombies.iter().find(|m| m.position == at) {
            return Some(Target::Monster(m.spawn_index));
        }
        if self.player == at {
            return Some(Target::Player);
        }
        if let Some(npc) = self.npc_at(at) {
            return Some(Target::Resident(npc.id));
        }
        let vehicle = self.vehicle_at(at)?;
        let part = vehicle
            .parts
            .iter()
            .position(|p| vehicle.position(p.offset) == Some(at))?;
        let id = vehicle.id;
        Some(Target::Vehicle { id, part })
    }

    /// Where the target is on this map. None once it died, left or was folded.
    pub(in crate::world) fn target_square(&self, target: Target) -> Option<Point> {
        match target {
            Target::Player => Some(self.player),
            Target::Monster(slot) => Some(self.zombies[self.monster_index(slot)?].position),
            Target::Resident(id) => {
                let npc = self.npc(id)?;
                (npc.alive() && npc.zone == self.active_zone()).then_some(npc.position)
            }
            Target::Vehicle { id, part } => {
                let vehicle = self.vehicle(id)?;
                if vehicle.zone != self.active_zone() || vehicle.folded_item.is_some() {
                    return None;
                }
                vehicle.position(vehicle.parts.get(part)?.offset)
            }
        }
    }

    /// The name under which a report keeps this target.
    pub(in crate::world) fn combatant(&self, target: Target) -> Combatant {
        match target {
            Target::Player => Combatant::Player,
            Target::Monster(slot) => {
                let index = self.monster_index(slot).expect("live target");
                Combatant::Monster(self.zombies[index].kind.id().to_owned())
            }
            Target::Resident(id) => Combatant::Resident(id),
            Target::Vehicle { id, .. } => Combatant::Vehicle(id),
        }
    }

    /// The part of a square a shot can hit. BN measures a square that blocks
    /// the way as a whole one and any other as a tenth (map::ranged_target_size).
    pub(super) fn defender_size(&self, target: Target) -> f64 {
        match target {
            Target::Player => match self.rider_size().0 {
                30 => 0.10,
                15 => 0.25,
                -10 => 0.75,
                -20 => 1.0,
                _ => 0.5,
            },
            Target::Monster(slot) => {
                self.target_size(self.monster_index(slot).expect("live target"), false)
            }
            Target::Resident(_) => 0.5,
            Target::Vehicle { .. } => {
                let blocks = self
                    .target_square(target)
                    .is_some_and(|p| self.vehicle_obstacle(p));
                if blocks {
                    1.0
                } else {
                    0.1
                }
            }
        }
    }

    /// Whether the survivor cannot make out who attacks from this square.
    /// BN asks g->u.sees( *this ) before monster::melee_attack prints a name.
    /// Earlier campaigns always name the attacker.
    pub(in crate::world) fn attacker_unseen(&self, from: Point) -> bool {
        self.in_wave(2) && !self.can_see(from)
    }

    /// Keep the record of a blow that earlier campaigns did not report.
    pub(in crate::world) fn record_blow(&mut self, report: AttackReport) {
        if self.combat_enabled() && self.in_wave(2) {
            self.combat_state().record(report);
        }
    }

    /// Break the struck mount the way a closing gate does and report what the
    /// part itself lost.
    pub(super) fn hit_vehicle(
        &mut self,
        id: u32,
        part: usize,
        mut report: AttackReport,
        impact: Impact<'_>,
    ) {
        report.damage.extend(impact.unarmored());
        let force = report.impact_damage().min(u32::from(u16::MAX)) as u16;
        let health = |w: &Self| {
            let vehicle = w.vehicle(id).expect("struck vehicle");
            vehicle.parts.get(part).map_or(0, |p| p.hp)
        };
        let before = health(self);
        let at = self.target_square(Target::Vehicle { id, part });
        if let Some(at) = at.filter(|_| force > 0) {
            self.gate_impact(at, force);
        }
        report.cap_damage(before.saturating_sub(health(self)));
        self.record_blow(report);
    }
}

impl Impact<'_> {
    /// One row for each kind of damage that no armor stops.
    pub(in crate::world) fn unarmored(&self) -> impl Iterator<Item = DamageReport> + '_ {
        self.units
            .iter()
            .map(|u| DamageReport::mitigated(u.kind, u.amount, u.amount, self.scale))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::{Firearm, Round},
        community::CommunityCatalog,
        vehicles::VehicleCatalog,
        Calendar, Catalog, DamageType,
        Direction::East,
        HitResult, MapLibrary, MapSpec, Survivor, Wave,
    };
    use serde_json::{json, Value};
    use std::{path::Path, sync::OnceLock};

    const TURRET: &str = "mon_turret_light";
    const NOON: u8 = 12;
    const MIDNIGHT: u8 = 0;

    fn at(x: u16, y: u16) -> Point {
        Point { x, y }
    }

    fn data() -> &'static (Catalog, CommunityCatalog, VehicleCatalog) {
        static DATA: OnceLock<(Catalog, CommunityCatalog, VehicleCatalog)> = OnceLock::new();
        DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            let (items, _): (Catalog, MapLibrary) = Catalog::load_with_maps(&root).unwrap();
            let people = CommunityCatalog::load(&root).unwrap();
            let cars = items.vehicle_catalog().unwrap().clone();
            (items, people, cars)
        })
    }

    /// A gunner in the west, a resident and a parked car in the middle, and
    /// the survivor in the east. A wave of None is a campaign from before.
    fn range(hour: u8, wave: Option<Wave>) -> World<'static> {
        let (items, people, cars) = data();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows":vec![".".repeat(24); 24],"fill_ter":"t_pavement"
        }))
        .unwrap();
        let mut w = World::new(spec.build(items).unwrap(), at(13, 10)).unwrap();
        if let Some(wave) = wave {
            w.enable_wave(wave).unwrap();
        }
        w.set_survivor(Survivor::new(items)).unwrap();
        w.seed_combat(42);
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_lifecycle(42).unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        w.enable_weapon_attacks().unwrap();
        w.enable_monster_guns().unwrap();
        let day = Calendar::new(15, hour, 30).unwrap();
        w.enable_senses(day).unwrap();
        // A shot at the survivor asks for the height of a rider.
        w.enable_mobility(0).unwrap();
        w.enable_environment(day, 9).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        w.enable_web_fields().unwrap();
        w.enable_animal_mounts(175).unwrap();
        w.enable_vehicles(cars, day).unwrap();
        w.enable_community(people).unwrap();
        w.spawn_monster(at(4, 10), TURRET).unwrap();
        w.spawn_npc("survivor_camper", at(10, 10)).unwrap();
        w.spawn_vehicle("car", at(10, 17), East, 0).unwrap();
        w
    }

    fn gun() -> (&'static Firearm, &'static Round) {
        let gun = &data().0.monster_guns().unwrap().for_kind(TURRET)[0];
        let round = gun.rounds.iter().find(|r| r.id == "9mmfmj").unwrap();
        (gun, round)
    }

    fn shoot(w: &mut World<'_>, target: Target) -> AttackReport {
        let (gun, round) = gun();
        w.fire_at(0, target, gun, round, 0, w.elapsed_moves);
        w.combat_report().unwrap().attacks.last().unwrap().clone()
    }

    fn save(w: &World<'_>) -> Value {
        serde_json::to_value(w.snapshot().unwrap()).unwrap()
    }

    fn load(mut start: World<'static>, save: Value) -> anyhow::Result<World<'static>> {
        start.restore_snapshot(&serde_json::from_value(save)?, |_| unreachable!())?;
        Ok(start)
    }

    /// Fire at a resident and at a car until each is hit. The report names
    /// the target and the health it lost. A game saved after the hit opens
    /// and the next shot has the same result. A changed name is refused.
    #[test]
    fn a_shot_hurts_a_resident_or_a_car_and_its_report_survives_a_save() {
        let begin = || range(NOON, Some(Wave::CURRENT));
        let resident = Target::Resident(1);
        // The first square of the car on the way to its middle.
        let mut way = at(4, 10).line_to(at(10, 17));
        let car = way.find_map(|p| begin().target_at(p)).unwrap();
        let Target::Vehicle { id: 1, part } = car else {
            panic!("{car:?}")
        };
        let health = |w: &World<'_>, target| match target {
            Target::Resident(id) => w.npc(id).unwrap().hp,
            _ => w.vehicle(1).unwrap().parts[part].hp,
        };
        for (target, name, unknown) in [
            (resident, json!({"resident":1}), json!({"resident":2})),
            (car, json!({"vehicle":1}), json!({"vehicle":2})),
        ] {
            let mut w = begin();
            let full = health(&w, target);
            let hit = (0..20)
                .map(|_| shoot(&mut w, target))
                .find(|shot| shot.result == HitResult::Hit)
                .expect("a hit in twenty shots");
            let dealt: u16 = hit.damage.iter().map(|row| row.dealt).sum();
            assert!(dealt > 0);
            assert_eq!(full - health(&w, target), dealt);
            assert_eq!(hit.damage[0].kind, DamageType::Bullet);
            assert_eq!(hit.part.is_some(), target == resident);
            assert_eq!(
                hit.trajectory.as_ref().unwrap().landing,
                w.target_square(target).unwrap()
            );

            let saved = save(&w);
            let last = saved["combat"]["report"]["attacks"]
                .as_array()
                .unwrap()
                .len()
                - 1;
            let path = format!("/combat/report/attacks/{last}");
            assert_eq!(saved.pointer(&path).unwrap()["defender"], name);
            let mut again = load(begin(), saved.clone()).unwrap();
            assert_eq!(shoot(&mut again, target), shoot(&mut w, target));
            assert_eq!(save(&again), save(&w));

            for (field, value) in [("defender", unknown), ("part", json!("torso"))] {
                if (target, field) == (resident, "part") {
                    continue;
                }
                let mut forged = saved.clone();
                forged.pointer_mut(&path).unwrap()[field] = value;
                assert!(load(begin(), forged).is_err(), "{field}");
            }
        }
    }

    /// A shot at the survivor stops at the resident in its way and hurts
    /// nobody, as before. A dead resident is no target any more.
    #[test]
    fn a_resident_in_the_way_stops_a_shot_and_a_dead_one_cannot_be_aimed_at() {
        for wave in [None, Some(Wave::CURRENT)] {
            let mut w = range(NOON, wave);
            for _ in 0..5 {
                let shot = shoot(&mut w, Target::Player);
                assert_eq!(shot.defender, Combatant::Player);
                assert_eq!(shot.result, HitResult::Miss);
            }
            assert_eq!((w.damage_taken(), w.npc(1).unwrap().hp), (0, 84));
            let shots = w.combat_report().unwrap().attacks.len();
            assert_eq!(w.target_at(at(10, 10)), Some(Target::Resident(1)));
            w.hurt_npc(1, u16::MAX);
            assert_eq!(w.target_at(at(10, 10)), None);
            let (gun, round) = gun();
            w.fire_at(0, Target::Resident(1), gun, round, 0, 0);
            assert_eq!(w.combat_report().unwrap().attacks.len(), shots);
        }
    }

    /// The same shot by day and at midnight, in a new game and in one from
    /// before this wave. Only the report of the new game marks the shooter in
    /// the dark, and that mark cannot be added to any other save.
    #[test]
    fn only_a_new_game_marks_a_shooter_in_the_dark() {
        for (hour, wave, unseen) in [
            (NOON, Some(Wave::CURRENT), false),
            (MIDNIGHT, Some(Wave::CURRENT), true),
            (MIDNIGHT, None, false),
        ] {
            let mut w = range(hour, wave);
            assert_eq!(w.can_see(at(4, 10)), hour == NOON);
            let shot = shoot(&mut w, Target::Player);
            assert_eq!(shot.unseen_attacker, unseen);
            assert_eq!(shot.attacker, Combatant::Monster(TURRET.into()));
            let saved = save(&w);
            assert_eq!(saved.to_string().contains("unseen_attacker"), unseen);
            let open = |save| load(range(hour, wave), save);
            assert_eq!(save(&open(saved.clone()).unwrap()), saved);
            let mut forged = saved.clone();
            let attack = &mut forged["combat"]["report"]["attacks"][0];
            attack["unseen_attacker"] = json!(true);
            assert_eq!(open(forged.clone()).is_ok(), wave.is_some());
            let attack = &mut forged["combat"]["report"]["attacks"][0];
            attack["attacker"] = json!("player");
            assert!(open(forged).is_err());
        }
    }
}
