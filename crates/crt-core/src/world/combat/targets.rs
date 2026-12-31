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
//! | vehicle | `damage_vehicle_part` in `vehicles/damage.rs`, through `hit_vehicle` below |
use super::{AttackReport, Combatant, DamageReport, Impact};
use crate::{DamageType, Point, World};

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
        if self.zones.edge.is_none() && self.player == at {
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
            Target::Player => self.zones.edge.is_none().then_some(self.player),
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
            Target::Player => match self.mounts.map_or(0, |_| self.rider_size().0) {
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
    /// A sleeper only notices an attacker in the next square, unless clear
    /// eyelids leave the sight on (Character::recalc_sight_limits). Earlier
    /// campaigns always name the attacker.
    pub(in crate::world) fn attacker_unseen(&self, from: Point) -> bool {
        let shut = || {
            let (x, y) = self.melee_delta(from);
            self.asleep() && x.abs().max(y.abs()) > 1 && !self.has_mutation("SEESLEEP")
        };
        self.in_wave(2) && (shut() || !self.can_see(from))
    }

    /// Whether the survivor sleeps on. The first wound ends the sleep at once
    /// (Character::on_hurt), so the next attacker of the same turn is seen.
    pub(in crate::world) fn asleep(&self) -> bool {
        self.damage_taken == 0 && self.needs.as_ref().is_some_and(|n| n.sleeping)
    }

    /// Keep the record of an attack. Earlier campaigns have none of an attack
    /// by or on a resident or a vehicle.
    pub(in crate::world) fn record_blow(&mut self, mut report: AttackReport) {
        if self.debug_god_mode() && report.defender == Combatant::Player {
            report.cap_damage(0);
        }
        let newer = [&report.attacker, &report.defender]
            .iter()
            .any(|who| matches!(who, Combatant::Resident(_) | Combatant::Vehicle(_)));
        if self.combat_enabled() && (!newer || self.in_wave(2)) {
            self.combat_state().record(report);
        }
    }

    /// A shot is an aimed blow at the struck part, so armor on the mount takes
    /// it. As in BN `map::shoot` it burns with any heat and stabs otherwise.
    /// The report says what the part itself lost.
    ///
    /// No attacker aims at a vehicle yet. The change that adds the first one
    /// binds its games to the BN field `damage_reduction`, which holds the
    /// resistance to these two kinds.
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
        let target_pos = self.target_square(Target::Vehicle { id, part });
        let before = health(self);
        let kind = if impact.units.iter().any(|u| u.kind == DamageType::Heat) {
            DamageType::Heat
        } else {
            DamageType::Stab
        };
        if force > 0 && target_pos.is_some() {
            self.damage_vehicle_part(id, part, kind, force)
                .expect("struck part");
        }
        report.cap_damage(before.saturating_sub(health(self)));
        let seen_vehicle = !self.faction_fights()
            || !matches!(report.attacker, Combatant::Monster(_))
            || (!self.asleep()
                && (!report.unseen_attacker
                    || target_pos.is_some_and(|p| !self.attacker_unseen(p))));
        if seen_vehicle {
            self.record_blow(report);
        }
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

    /// Campaigns from before the waves and from the release before this one.
    fn earlier() -> [Option<Wave>; 2] {
        [None, Some(Wave::of_release("0.208.0").unwrap())]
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
        // A new moon. The full moon of day 15 shows the turret at midnight.
        let day = Calendar::new(10, hour, 30).unwrap();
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
        shoot_nth(w, target, 0)
    }

    /// A shot after `nth` others of one burst, whose recoil spoils the aim.
    fn shoot_nth(w: &mut World<'_>, target: Target, nth: u16) -> AttackReport {
        let (gun, round) = gun();
        w.fire_at(0, target, gun, round, nth, w.elapsed_moves);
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
    /// the target and the health it lost. The shot is aimed at one part of
    /// the car, so no other part of it loses health. With the cover rules of BN a
    /// shot picks the part of the square by chance and does stab damage. A game
    /// saved after the hit opens and the next shot has the same result. A changed
    /// name is refused.
    #[test]
    fn a_shot_hurts_a_resident_or_a_car_and_its_report_survives_a_save() {
        for wave in [Wave::of_release("0.209.0"), Some(Wave::CURRENT)] {
            hurts_and_reports(wave);
        }
    }

    fn hurts_and_reports(wave: Option<Wave>) {
        let begin = || range(NOON, wave);
        let cover = wave == Some(Wave::CURRENT);
        let resident = Target::Resident(1);
        // The first square of the car on the way to its middle. The frame
        // there shrugs off a 9 mm bullet, as in BN, so aim at the door on it.
        let mut way = at(4, 10).line_to(at(10, 17));
        let frame = way.find_map(|p| begin().target_at(p)).unwrap();
        let Target::Vehicle { id: 1, part } = frame else {
            panic!("{frame:?}")
        };
        let parts = begin().vehicle(1).unwrap().parts.clone();
        let part = parts
            .iter()
            .position(|p| p.offset == parts[part].offset && p.part.starts_with("door"))
            .expect("a door on the frame");
        let car = Target::Vehicle { id: 1, part };
        let health = |w: &World<'_>, target, body| match (target, body) {
            (Target::Resident(id), Some(body)) => w.npc(id).unwrap().part_hp(body),
            (Target::Resident(id), None) => w.npc(id).unwrap().hp,
            _ => w.vehicle(1).unwrap().parts[part].hp,
        };
        for (target, name, unknown) in [
            (resident, json!({"resident":1}), json!({"resident":2})),
            (car, json!({"vehicle":1}), json!({"vehicle":2})),
        ] {
            let mut w = begin();
            let parts = |w: &World<'_>| w.vehicle(1).unwrap().parts.clone();
            let chance = target == car && cover;
            let (before, hit) = (0..40)
                .find_map(|_| {
                    let before_parts = parts(&w);
                    let before_hp = health(&w, target, None);
                    let shot = shoot(&mut w, target);
                    let dealt: u16 = shot.damage.iter().map(|row| row.dealt).sum();
                    (shot.result == HitResult::Hit && dealt > 0)
                        .then_some(((before_hp, before_parts), shot))
                })
                .expect("a hit that hurts in forty shots");
            let dealt: u16 = hit.damage.iter().map(|row| row.dealt).sum();
            if chance {
                // The report names the loss of the part that chance picked.
                let after = parts(&w);
                assert!(before
                    .1
                    .iter()
                    .zip(&after)
                    .any(|(a, b)| a.hp - b.hp == dealt));
            } else {
                assert_eq!(before.0 - health(&w, target, hit.part), dealt);
            }
            if target == car && !cover {
                let lost = |(a, b): &(&_, &_)| a != b;
                let old = begin();
                assert_eq!(parts(&old).iter().zip(&parts(&w)).filter(lost).count(), 1);
            }
            let kind = if chance {
                DamageType::Stab
            } else {
                DamageType::Bullet
            };
            assert_eq!(hit.damage[0].kind, kind);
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

            if chance {
                // No round of the gun gives this much, nor this kind.
                for (field, value) in [("raw", json!(65535)), ("kind", json!("heat"))] {
                    let mut forged = saved.clone();
                    let row = &mut forged.pointer_mut(&path).unwrap()["damage"][0];
                    row[field] = value;
                    if field == "raw" {
                        row["blocked"] = json!(65535 - row["dealt"].as_u64().unwrap());
                    }
                    assert!(load(begin(), forged).is_err(), "{field}");
                }
            }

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

    /// In a campaign from before the shared line of fire, a shot at the
    /// survivor stops at the resident in its way and hurts nobody (line_of_fire.rs
    /// checks the new rule). A dead resident is no target in any campaign.
    #[test]
    fn a_resident_in_the_way_stops_a_shot_and_a_dead_one_cannot_be_aimed_at() {
        let [_, last] = earlier();
        for wave in [None, last, Some(Wave::CURRENT)] {
            let mut w = range(NOON, wave);
            if wave != Some(Wave::CURRENT) {
                for _ in 0..5 {
                    let shot = shoot(&mut w, Target::Player);
                    assert_eq!(shot.defender, Combatant::Player);
                    assert_eq!(shot.result, HitResult::Miss);
                }
                assert_eq!((w.damage_taken(), w.npc(1).unwrap().hp), (0, 84));
            }
            let shots = w.combat_report().map_or(0, |r| r.attacks.len());
            assert_eq!(w.target_at(at(10, 10)), Some(Target::Resident(1)));
            w.hurt_npc(1, u16::MAX);
            assert_eq!(w.target_at(at(10, 10)), None);
            let (gun, round) = gun();
            w.fire_at(0, Target::Resident(1), gun, round, 0, 0);
            assert_eq!(w.combat_report().map_or(0, |r| r.attacks.len()), shots);
        }
    }

    /// The same shot by day and at midnight, in a new game and in one from
    /// before this wave. Only the report of the new game marks the shooter in
    /// the dark, and that mark cannot be added to any other save.
    #[test]
    fn only_a_new_game_marks_a_shooter_in_the_dark() {
        let [oldest, last] = earlier();
        for (hour, wave, unseen) in [
            (NOON, Some(Wave::CURRENT), false),
            (MIDNIGHT, Some(Wave::CURRENT), true),
            (MIDNIGHT, last, false),
            (MIDNIGHT, oldest, false),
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
            assert_eq!(open(forged.clone()).is_ok(), wave == Some(Wave::CURRENT));
            let attack = &mut forged["combat"]["report"]["attacks"][0];
            attack["attacker"] = json!("player");
            assert!(open(forged).is_err());
        }
    }

    /// A turret fires at noon at a survivor who sleeps seven squares away. A
    /// new game stores it as unseen, an earlier one does not, and neither does
    /// a game with the survivor awake. Sleep shuts out the distance only: an
    /// attacker in the next square is noticed, clear eyelids see everything,
    /// and a wound wakes the survivor for the next attack of the same turn.
    #[test]
    fn a_sleeper_does_not_see_a_distant_shooter() {
        let [oldest, last] = earlier();
        for (wave, sleeps, unseen) in [
            (Some(Wave::CURRENT), true, true),
            (Some(Wave::CURRENT), false, false),
            (last, true, false),
            (oldest, true, false),
        ] {
            let mut w = range(NOON, wave);
            w.enable_needs().unwrap();
            // A turret holds its fire while a resident stands in the way.
            w.hurt_npc(1, u16::MAX);
            w.player = at(11, 10);
            for _ in 0..40 {
                if sleeps {
                    w.sleep(100).unwrap();
                } else {
                    w.advance_time(100).unwrap();
                }
                if w.combat_report().is_some() {
                    break;
                }
            }
            let shot = &w.combat_report().expect("a shot in forty turns").attacks[0];
            assert_eq!(shot.attacker, Combatant::Monster(TURRET.into()));
            assert_eq!(shot.unseen_attacker, unseen, "{wave:?} asleep: {sleeps}");
        }

        let mut w = range(NOON, Some(Wave::CURRENT));
        w.enable_needs().unwrap();
        w.needs.as_mut().unwrap().sleeping = true;
        let (far, near) = (at(4, 10), at(12, 9));
        assert!(w.attacker_unseen(far) && !w.attacker_unseen(near));
        let mut lidless = w.clone();
        lidless.enable_mutations(&["SEESLEEP"]).unwrap();
        assert!(!lidless.attacker_unseen(far));
        w.damage_taken = 1;
        assert!(!w.attacker_unseen(far));
    }

    /// A wild burst at a car from the next square. Some shots miss the car but
    /// still cross the aimed square. In a game of 0.209.0 they end there and
    /// land in front of it, like a shot at a wall, and hurt nothing. With the
    /// cover rules the square is shot as BN shoots it, and the car is hurt.
    /// Each save opens again.
    #[test]
    fn a_shot_that_misses_a_blocking_car_does_not_fly_through_it() {
        misses_a_blocking_car(Wave::of_release("0.209.0"));
        misses_a_blocking_car(Some(Wave::CURRENT));
    }

    fn misses_a_blocking_car(wave: Option<Wave>) {
        let begin = || range(NOON, wave);
        let cover = wave == Some(Wave::CURRENT);
        let mut start = begin();
        let mut way = at(4, 10).line_to(at(10, 17));
        let square = way.find(|&p| start.vehicle_obstacle(p)).unwrap();
        let car = start.target_at(square).unwrap();
        let muzzle = crate::Direction::ALL
            .into_iter()
            .filter_map(|side| square.neighbor(side))
            .find(|&p| start.target_at(p).is_none())
            .unwrap();
        start.zombies[0].position = muzzle;
        let (mut stopped, mut hurt) = (0, 0);
        for seed in 0..200 {
            let mut w = start.clone();
            w.combat_state().rolls = crate::random::Random(seed);
            let shot = shoot_nth(&mut w, car, 100);
            if cover {
                hurt += usize::from(w.vehicles().next() != start.vehicles().next());
                assert_eq!(save(&load(begin(), save(&w)).unwrap()), save(&w));
                continue;
            }
            let trail = shot.trajectory.unwrap();
            if shot.result != HitResult::Miss || !trail.path.contains(&square) {
                continue;
            }
            stopped += 1;
            assert_eq!(trail.path, [square]);
            assert_eq!(trail.landing, muzzle);
            assert_eq!(w.vehicles().next(), start.vehicles().next());
            assert_eq!(save(&load(begin(), save(&w)).unwrap()), save(&w));
        }
        assert!(if cover { hurt > 0 } else { stopped > 0 });
    }

    /// No rule of an earlier campaign aims at a resident or a car. If one
    /// did, neither a hit nor a miss could leave a report, because the save
    /// would not open again. The same shots are on record in a new game.
    #[test]
    fn an_earlier_campaign_keeps_no_report_of_a_new_target() {
        let mut way = at(4, 10).line_to(at(10, 17));
        let car = way.find_map(|p| range(NOON, None).target_at(p)).unwrap();
        for target in [Target::Resident(1), car] {
            let fire = |wave| {
                let mut w = range(NOON, wave);
                let (gun, round) = gun();
                for shot in 0..20 {
                    // Every other one with the recoil of a long burst.
                    w.fire_at(0, target, gun, round, shot % 2 * 100, 0);
                }
                assert_eq!(save(&load(range(NOON, wave), save(&w)).unwrap()), save(&w));
                w
            };
            let w = fire(Some(Wave::CURRENT));
            let shots = &w.combat_report().unwrap().attacks;
            for result in [HitResult::Hit, HitResult::Miss] {
                assert!(shots.iter().any(|a| a.result == result), "{result:?}");
            }
            for wave in earlier() {
                assert_eq!(fire(wave).combat_report(), None);
            }
        }
    }

    /// Each kind of blow that a rule makes with a resident opens from a save.
    /// The same record with one detail that no rule makes is refused: a car
    /// that attacks, a blow on a car, or another way to attack.
    #[test]
    fn a_save_holds_only_attacks_that_a_rule_makes() {
        let begin = || range(NOON, Some(Wave::CURRENT));
        let saved = save(&begin());
        let open = |attack: &Value| {
            let mut save = saved.clone();
            save["combat"]["report"] = json!({"attacks":[attack],"armor":[]});
            load(begin(), save).map(drop).map_err(|e| e.to_string())
        };
        let (resident, car) = (json!({"resident":1}), json!({"vehicle":1}));
        let monster = json!({ "monster": TURRET });
        let blow = |attacker: &Value, defender: &Value, part: Value| {
            json!({
                "attacker":attacker,"defender":defender,"result":"hit","part":part,
                "attack_roll":0,"dodge_roll":0,"retaliation":false,"damage":[]
            })
        };
        let you = json!("player");
        for (attacker, defender, part, forged) in [
            (&you, &resident, json!("torso"), Value::Null),
            (&monster, &resident, json!("torso"), Value::Null),
            (&resident, &monster, Value::Null, json!("torso")),
            (&resident, &you, json!("torso"), Value::Null),
        ] {
            let good = blow(attacker, defender, part);
            assert_eq!(open(&good), Ok(()));
            let mut edits = vec![
                ("attacker", car.clone()),
                ("defender", car.clone()),
                ("part", forged),
                ("result", json!("miss")),
                ("retaliation", json!(true)),
                ("source", json!("projectile")),
            ];
            if defender == &monster {
                edits.push(("unseen_attacker", json!(true)));
            }
            for (field, value) in edits {
                let mut bad = good.clone();
                bad[field] = value;
                let error = open(&bad).unwrap_err();
                assert!(error.contains("invalid attack"), "{field} {bad}: {error}");
            }
        }
        let error = open(&blow(&resident, &resident, Value::Null)).unwrap_err();
        assert!(error.contains("invalid attack"), "{error}");
    }

    /// What: an unseen monster hitting an unseen vehicle (both via the cover
    /// path in `fly_monster_shot` and directly via `hit_vehicle`) records no
    /// combat report, while visible hits still record.
    /// Why: fixes `#312` #2 (`#44` P0-1 remaining vehicle FoW leaks).
    /// How: fire `TURRET` at the car at midnight with the survivor moved out
    /// of night sight of both endpoints, confirm the car takes damage with no
    /// report, call `hit_vehicle` directly with the same unseen report, and
    /// confirm a noon shot still records `Combatant::Vehicle(1)`.
    #[test]
    fn unseen_vehicle_hits_record_no_report() {
        let car = Target::Vehicle { id: 1, part: 0 };
        let mut dark = range(MIDNIGHT, Some(Wave::CURRENT));
        dark.player = at(22, 10);
        assert!(!dark.can_see(at(4, 10)) && !dark.can_see(at(10, 17)));
        let (gun, round) = gun();
        let mut damaged = false;
        for _ in 0..40 {
            let before: Vec<_> = dark
                .vehicle(1)
                .unwrap()
                .parts
                .iter()
                .map(|p| p.hp)
                .collect();
            dark.fire_at(0, car, gun, round, 0, dark.elapsed_moves);
            // Ignore wild misses that actually land within the survivor's night sight.
            if let Some(log) = dark.combat_report() {
                assert!(
                    log.attacks.iter().all(|a| {
                        a.result == HitResult::Miss
                            && a.trajectory
                                .as_ref()
                                .is_some_and(|t| dark.can_see(t.landing))
                    }),
                    "vehicle hit leaked in dark: {log:?}"
                );
            }
            let after: Vec<_> = dark
                .vehicle(1)
                .unwrap()
                .parts
                .iter()
                .map(|p| p.hp)
                .collect();
            if before.iter().zip(&after).any(|(a, b)| b < a) {
                assert!(dark.combat_report().is_none(), "vehicle hit leaked in dark");
                damaged = true;
                break;
            }
        }
        assert!(damaged, "turret never hit the unseen car");
        // Also exercise `hit_vehicle` directly (used on the non-cover path).
        let mut direct_report = AttackReport::incoming(crate::ZombieKind::Dynamic(TURRET), 1000, 0);
        direct_report.source = crate::AttackSource::Projectile;
        direct_report.result = HitResult::Hit;
        direct_report.defender = Combatant::Vehicle(1);
        direct_report.unseen_attacker = dark.attacker_unseen(at(4, 10));
        dark.combat_state().report = None;
        dark.hit_vehicle(1, 0, direct_report, Impact::ordinary(&[]));
        assert!(
            dark.combat_report().is_none(),
            "direct hit_vehicle leaked in dark"
        );
        let mut lit = range(NOON, Some(Wave::CURRENT));
        let hit = shoot(&mut lit, car);
        assert_eq!(hit.defender, Combatant::Vehicle(1));
    }
}
