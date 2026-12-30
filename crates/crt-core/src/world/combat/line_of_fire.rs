//! Who and what stands in the way of a shot: a resident on the line, and the
//! two walls of a turned vehicle that close a diagonal step.
use crate::{gates::COMBAT_LINE_OF_FIRE, Point, World};

/// The two squares beside a diagonal step, in the order of BN's `one_in(2)`.
/// None for a straight step.
pub(in crate::world) fn corners(from: Point, to: Point) -> Option<[Point; 2]> {
    (from.x.abs_diff(to.x) == 1 && from.y.abs_diff(to.y) == 1)
        .then_some([Point { x: from.x, y: to.y }, Point { x: to.x, y: from.y }])
}

/// BN rolls a new miss distance for whoever stands in the way of a shot.
/// `aim` is the miss distance at the aimed square (ballistics.cpp).
pub(in crate::world) fn stray_miss(aim: f64, size: f64, uniform: f64) -> f64 {
    ((0.1 + uniform * (1.4 - aim)) / size).max(0.4)
}

/// What a shot from the survivor can meet, as far as the survivor can see.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ShotLine {
    /// Squares that a shot can enter or strike, without a square behind a
    /// closed corner.
    pub reach: Vec<Point>,
    /// The first visible creature before the target.
    pub meets: Option<Meeting>,
    pub stop: Option<ShotStop>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Meeting {
    pub at: Point,
    pub resident: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShotStop {
    Obstacle(Point),
    Corner {
        walls: [Point; 2],
        behind: Point,
    },
    /// Something that the survivor does not see stops the shot.
    Hidden,
}

impl World<'_> {
    /// Both walls of a turned vehicle that close a diagonal step.
    pub(in crate::world) fn vehicle_corner(&self, from: Point, to: Point) -> Option<[Point; 2]> {
        if !self.in_wave(COMBAT_LINE_OF_FIRE) {
            return None;
        }
        let walls = corners(from, to)?;
        self.vehicle_closes(walls, [from, to]).then_some(walls)
    }

    /// Whether a shooter leaves this resident out, because BN skips friends
    /// beside the muzzle. `aim` is the square the shooter aims at. Ask this
    /// only for the survivor and their side.
    pub(in crate::world) fn spared(&self, from: Point, at: Point, aim: Point) -> bool {
        at != aim && from.x.abs_diff(at.x).max(from.y.abs_diff(at.y)) == 1 && self.ally_at(at)
    }

    /// The resident whom a shot of the survivor or their side can meet here.
    pub(in crate::world) fn resident_in_line(
        &self,
        from: Point,
        at: Point,
        aim: Point,
    ) -> Option<u32> {
        if !self.in_wave(COMBAT_LINE_OF_FIRE) {
            return None;
        }
        let id = self.npc_at(at)?.id;
        (!self.spared(from, at, aim)).then_some(id)
    }

    /// The miss distance at the aimed square of the survivor's shot, which
    /// counts for everybody else on the line. `monster` gives the size of the
    /// monster there. Nothing hits an empty square without a floor.
    pub(in crate::world) fn aim_miss(
        &self,
        target: Point,
        error: f64,
        monster: impl Fn(usize) -> f64,
    ) -> f64 {
        let size = if let Some(index) = self.zombies.iter().position(|m| m.position == target) {
            monster(index)
        } else if self.npc_at(target).is_some() {
            0.5
        } else if self.map.at(target).is_some_and(|c| !self.map.supported(c)) {
            return 1.0;
        } else if self.obstacle(target) || self.vehicle_obstacle(target) {
            1.0
        } else {
            0.1
        };
        (error / size).min(1.0)
    }

    /// What the survivor can see of the way to `target`.
    pub fn shot_line(&self, target: Point) -> ShotLine {
        let cover = self.in_wave(crate::gates::COMBAT_COVER_DAMAGE);
        let path = self.shot_path(target);
        let seen = |p: Point| !self.senses_enabled() || self.can_see(p);
        let mut line = ShotLine {
            reach: path.clone(),
            ..ShotLine::default()
        };
        // The first closed corner on the way. From the cover rules on the
        // shot can go on behind it, so the line does not end there.
        let mut before = self.player;
        let corner = path.iter().find_map(|&p| {
            let from = std::mem::replace(&mut before, p);
            Some((p, self.vehicle_corner(from, p)?))
        });
        if let Some(&last) = path.last() {
            if let Some((behind, walls)) = corner {
                if !cover {
                    line.reach.pop();
                }
                line.stop = Some(if walls.iter().all(|&p| seen(p)) {
                    ShotStop::Corner { walls, behind }
                } else {
                    ShotStop::Hidden
                });
            } else if if cover {
                self.shot_wall_for_sure(last)
            } else {
                self.obstacle(last)
            } {
                line.stop = Some(if seen(last) {
                    ShotStop::Obstacle(last)
                } else {
                    ShotStop::Hidden
                });
            }
        }
        let occ = crate::world::occupancy::BoxGrid::for_points(self, &line.reach);
        line.meets = line
            .reach
            .iter()
            .copied()
            .filter(|&at| at != target && self.can_see(at))
            .find_map(|at| {
                let has_monster = occ.has_monster(at);
                let has_npc = occ.has_npc(at);
                #[cfg(test)]
                debug_assert_eq!(has_monster, self.zombies.iter().any(|m| m.position == at));
                #[cfg(test)]
                debug_assert_eq!(has_npc, self.npc_at(at).is_some());
                if has_monster {
                    Some(Meeting {
                        at,
                        resident: false,
                    })
                } else if has_npc {
                    self.resident_in_line(self.player, at, target)
                        .map(|_| Meeting { at, resident: true })
                } else {
                    None
                }
            });
        line
    }
}

#[cfg(test)]
mod geometry {
    use super::*;

    fn at(x: u16, y: u16) -> Point {
        Point { x, y }
    }

    /// BN's formula for a bystander: a tenth of a square at least, a new roll
    /// over the rest of the aim, and never better than 0.4. The numbers follow
    /// from ballistics.cpp for a person (size 0.5).
    #[test]
    fn a_bystander_gets_a_new_miss_distance() {
        for (aim, uniform, expected) in [
            (0.0, 0.0, 0.4),
            (0.0, 0.25, 0.9),
            (0.5, 0.25, 0.65),
            (1.0, 0.25, 0.4),
            (0.0, 0.5, 1.6),
        ] {
            assert!((stray_miss(aim, 0.5, uniform) - expected).abs() < 1e-12);
        }
    }

    /// Only a diagonal step has two squares beside it, in the order in which
    /// BN chooses one of them.
    #[test]
    fn only_a_diagonal_step_has_corners() {
        assert_eq!(corners(at(5, 5), at(6, 4)), Some([at(5, 4), at(6, 5)]));
        assert_eq!(corners(at(5, 5), at(6, 5)), None);
        assert_eq!(corners(at(5, 5), at(5, 4)), None);
    }
}

#[cfg(test)]
pub(in crate::world) mod tests {
    use super::*;
    use crate::random::Random;
    use crate::{
        community::{CommunityCatalog, Duty, NpcGear, QuestStatus},
        vehicles::{VehicleAction, VehicleCatalog},
        world::{
            combat::{Impact, Target},
            ranged::flight::{dodge_share, person_avoid},
        },
        Action, AttackReport, BodyPart, Calendar, Catalog, Combatant, DamageType, DamageUnit,
        Direction::{self, East, SouthEast},
        FieldKind, HitResult, MapLibrary, MapSpec, Outcome, SpecialAttack, Survivor, Wave,
    };
    use serde_json::{json, Value};
    use std::{path::Path, sync::OnceLock};

    const TURRET: &str = "mon_turret_light";
    /// A broker of the scavengers, a faction with a standing of its own.
    const BROKER: &str = "NPC_homeless_broker";
    const HOME: Point = Point { x: 13, y: 10 };

    pub(in crate::world) fn at(x: u16, y: u16) -> Point {
        Point { x, y }
    }

    pub(in crate::world) fn data() -> &'static (Catalog, CommunityCatalog, VehicleCatalog) {
        static DATA: OnceLock<(Catalog, CommunityCatalog, VehicleCatalog)> = OnceLock::new();
        DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            let (items, _): (Catalog, MapLibrary) = Catalog::load_with_maps(&root).unwrap();
            let people = CommunityCatalog::load(&root).unwrap();
            let cars = items.vehicle_catalog().unwrap().clone();
            (items, people, cars)
        })
    }

    fn earlier() -> [Option<Wave>; 4] {
        let of = |release| Some(Wave::of_release(release).unwrap());
        [None, of("0.207.0"), of("0.208.0"), of("0.209.0")]
    }

    /// An open square by day with the survivor at `home`.
    pub(in crate::world) fn field(wave: Option<Wave>, home: Point, seed: u64) -> World<'static> {
        let (items, people, cars) = data();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows":vec![".".repeat(24); 24],"fill_ter":"t_pavement"
        }))
        .unwrap();
        let mut w = World::new(spec.build(items).unwrap(), home).unwrap();
        if let Some(wave) = wave {
            w.enable_wave(wave).unwrap();
        }
        w.set_survivor(Survivor::new(items)).unwrap();
        w.seed_combat(seed);
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_lifecycle(42).unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        w.enable_weapon_attacks().unwrap();
        w.enable_monster_guns().unwrap();
        let day = Calendar::new(15, 12, 30).unwrap();
        w.enable_senses(day).unwrap();
        w.enable_mobility(0).unwrap();
        w.enable_environment(day, 9).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        w.enable_web_fields().unwrap();
        w.enable_animal_mounts(175).unwrap();
        w.enable_vehicles(cars, day).unwrap();
        w.enable_community(people).unwrap();
        w
    }

    /// The broker stands at (10,10), three squares west of the survivor.
    fn range(wave: Option<Wave>, seed: u64) -> World<'static> {
        let mut w = field(wave, HOME, seed);
        let id = w.spawn_npc(BROKER, at(10, 10)).unwrap();
        w.clear_npc_gear(id);
        w
    }

    fn armed(mut w: World<'static>) -> World<'static> {
        let beside = Point {
            x: w.player.x + 1,
            y: w.player.y,
        };
        let ids =
            ["glock_19", "glockmag", "9mm"].map(|name| w.place_single_by_id(beside, name).unwrap());
        for id in ids {
            assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
        }
        assert!(matches!(
            w.apply(Action::ToggleInstance(ids[0])),
            Outcome::Wielded(_)
        ));
        assert_eq!(w.apply(Action::Reload), Outcome::Reloaded);
        w
    }

    fn dress(w: &mut World<'_>, garment: &str) {
        let id = w
            .place_single_by_id(
                Point {
                    y: w.player.y + 1,
                    ..w.player
                },
                garment,
            )
            .unwrap();
        w.store_cargo(id).unwrap();
        w.npc_mut(1)
            .gear
            .get_or_insert_with(NpcGear::default)
            .worn
            .push(id);
    }

    fn attacks(w: &World<'_>) -> Vec<AttackReport> {
        w.combat_report()
            .map_or_else(Vec::new, |log| log.attacks.clone())
    }

    fn on_resident(w: &World<'_>) -> Vec<AttackReport> {
        attacks(w)
            .into_iter()
            .filter(|a| a.defender == Combatant::Resident(1))
            .collect()
    }

    pub(in crate::world) fn save(w: &World<'_>) -> Value {
        serde_json::to_value(w.snapshot().unwrap()).unwrap()
    }

    pub(in crate::world) fn load(
        mut start: World<'static>,
        save: &Value,
    ) -> anyhow::Result<World<'static>> {
        let save = serde_json::from_value(save.clone())?;
        start.restore_snapshot(&save, |_| unreachable!())?;
        Ok(start)
    }

    /// A burst of the survivor past the resident at an empty square. BN gives
    /// a bystander a miss distance of its own, so some of them are hit. Each
    /// hit is reported with a struck part and costs that much health. A stray
    /// hit makes nobody angry (npc::on_attacked is not called for it). The
    /// game saved after it opens, and forged reports are refused.
    #[test]
    fn a_stray_shot_of_the_survivor_hurts_a_resident_without_anger() {
        let mut hits = 0;
        for seed in 0..30 {
            let mut w = armed(range(Some(Wave::CURRENT), seed));
            let full = w.npc(1).unwrap().hp;
            let standing = w.reputation("wasteland_scavengers");
            assert_eq!(w.apply(Action::Shoot(at(8, 10))), Outcome::Fired);
            for report in on_resident(&w) {
                assert_eq!(report.attacker, Combatant::Player);
                assert!(report.trajectory.is_none());
                if report.result != HitResult::Hit && report.result != HitResult::Critical {
                    assert!(report.damage.is_empty() && report.part.is_none());
                    continue;
                }
                hits += 1;
                assert!(report.part.is_some() && report.dodge_roll >= 200);
                let dealt: u16 = report.damage.iter().map(|row| row.dealt).sum();
                let part = report.part.unwrap();
                assert_eq!(full - w.npc(1).unwrap().part_hp(part), dealt);
                let saved = save(&w);
                let start = || range(Some(Wave::CURRENT), seed);
                let again = load(start(), &saved).unwrap();
                assert_eq!(save(&again), saved);
                let last = saved["combat"]["report"]["attacks"]
                    .as_array()
                    .unwrap()
                    .len()
                    - 1;
                let mut forged = saved.clone();
                forged["combat"]["report"]["attacks"][last]
                    .as_object_mut()
                    .unwrap()
                    .remove("part");
                assert!(load(start(), &forged).is_err());
                // A person has size 500 and no hit is that far off.
                for (field, value) in [
                    ("attack_roll", 400),
                    ("dodge_roll", 500),
                    ("dodge_roll", -5),
                ] {
                    let mut forged = saved.clone();
                    forged["combat"]["report"]["attacks"][last][field] = json!(value);
                    assert!(load(start(), &forged).is_err(), "{field} {value}");
                }
            }
            assert!(!w.npc(1).unwrap().hostile);
            assert!(!save(&w).to_string().contains("grudge"));
            assert_eq!(w.reputation("wasteland_scavengers"), standing);
        }
        assert!(hits > 2, "{hits} hits in thirty shots");
    }

    /// A shot at a person is graded like one at a monster: critical below a
    /// fifth of the size (100 of 500), where the older rule stops at a tenth.
    /// The save opens, and a critical hit beyond the limit is refused.
    #[test]
    fn a_shot_at_a_resident_is_graded() {
        let start = |seed| {
            let mut w = field(Some(Wave::CURRENT), HOME, seed);
            w.spawn_npc(BROKER, at(12, 10)).unwrap();
            w
        };
        let mut between = 0;
        for seed in 0..80 {
            let mut w = armed(start(seed));
            assert_eq!(w.apply(Action::Shoot(at(12, 10))), Outcome::Fired);
            let Some(report) = on_resident(&w).pop() else {
                continue;
            };
            let critical = report.result == HitResult::Critical;
            if report.part.is_some() {
                assert_eq!(critical, report.dodge_roll < 100, "{seed}");
            }
            if !critical || report.dodge_roll <= 50 {
                continue;
            }
            between += 1;
            let saved = save(&w);
            assert_eq!(save(&load(start(seed), &saved).unwrap()), saved);
            let mut forged = saved.clone();
            let all = attacks(&w);
            let shot = all.iter().position(|a| *a == report).unwrap();
            forged["combat"]["report"]["attacks"][shot]["dodge_roll"] = json!(100);
            assert!(load(start(seed), &forged).is_err());
        }
        assert!(between > 0);
    }

    /// A thrown rock meets a resident on the way like a bullet, and a thrown
    /// bolas (NO_DAMAGE) hits without costing health.
    #[test]
    fn a_throw_hits_a_resident_in_the_way_and_a_bolas_does_no_damage() {
        for (name, harmful) in [("rock", true), ("bolas", false)] {
            let (mut hits, mut wounded) = (0, 0);
            for seed in 0..40 {
                let mut w = range(Some(Wave::CURRENT), seed);
                let id = w.place_single_by_id(at(14, 10), name).unwrap();
                assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
                let full = w.npc(1).unwrap().hp;
                let target = at(8, 10);
                assert_eq!(w.apply(Action::Throw { id, target }), Outcome::Thrown);
                let struck = on_resident(&w)
                    .iter()
                    .any(|a| matches!(a.result, HitResult::Hit | HitResult::Critical));
                hits += u32::from(struck);
                // A graze can round down to nothing, and a limb hit leaves
                // the vital health bar alone.
                let lost = on_resident(&w)
                    .iter()
                    .any(|a| a.part.is_some_and(|p| w.npc(1).unwrap().part_hp(p) < full))
                    || w.npc(1).unwrap().hp < full;
                assert!(!lost || struck && harmful);
                wounded += u32::from(lost);
                assert!(!w.npc(1).unwrap().hostile);
                let saved = save(&w);
                assert_eq!(
                    save(&load(range(Some(Wave::CURRENT), seed), &saved).unwrap()),
                    saved
                );
            }
            assert!(hits > 0 && (wounded > 0) == harmful, "{name}");
        }
    }

    /// BN adds the dodge of the target to the dispersion of a throw, five
    /// times on the next square. A visible person with dodge 2.0 therefore
    /// costs a survivor of dexterity 8 with free hands 250 and 50.
    #[test]
    fn a_throw_at_a_person_counts_their_dodge() {
        for (distance, extra) in [(1, 250), (2, 50)] {
            let mut w = field(Some(Wave::CURRENT), HOME, 1);
            let id = w.place_single_by_id(at(14, 10), "rock").unwrap();
            assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
            let target = at(13 - distance, 10);
            let empty = w.throw_preview(id, target).unwrap().dispersion;
            w.spawn_npc(BROKER, target).unwrap();
            let dodge = w.resident_dodge(1);
            let held = w.throw_preview(id, target).unwrap().dispersion;
            let penalty = (25.0 * dodge * if distance == 1 { 5.0 } else { 1.0 }) as u32;
            assert_eq!(held - empty, penalty);
            assert_eq!(penalty, (f64::from(extra) * f64::from(dodge) / 2.0) as u32);
        }
    }

    /// The turret decides by itself. It holds its fire for a resident in the
    /// way in earlier campaigns, which stay unchanged. Under the new rules it
    /// fires, and some of its bullets hit the resident.
    #[test]
    fn a_hostile_turret_fires_past_a_resident_and_can_hit_them() {
        let fire = |wave, seed| {
            let mut w = range(wave, seed);
            w.spawn_monster(at(4, 10), TURRET).unwrap();
            let mut before = w.npc(1).unwrap().position;
            for _ in 0..6 {
                before = w.npc(1).unwrap().position;
                w.advance_time(100).unwrap();
                if !on_resident(&w).is_empty() {
                    break;
                }
            }
            (w, before)
        };
        for wave in earlier() {
            let (w, _) = fire(wave, 3);
            assert_eq!(w.npc(1).unwrap().hp, w.npc(1).unwrap().max_hp());
            assert!(attacks(&w).is_empty(), "{wave:?}");
        }
        let mut hurt = 0;
        for seed in 0..30 {
            // A resident of this release moves against the turret.
            let (w, before) = fire(Some(Wave::CURRENT), seed);
            let lost = w.npc(1).unwrap().max_hp() - w.npc(1).unwrap().hp;
            hurt += u32::from(lost > 0);
            for report in on_resident(&w) {
                if report.result == HitResult::Hit || report.result == HitResult::Critical {
                    assert!(
                        report.part.is_some()
                            && (w.in_wave(crate::world::gates::COMBAT_GUN_TARGETS)
                                || report.dodge_roll >= 200)
                    );
                    let landing = report.trajectory.unwrap().landing;
                    assert!([before, w.npc(1).unwrap().position].contains(&landing));
                }
            }
            let saved = save(&w);
            let mut start = range(Some(Wave::CURRENT), seed);
            start.spawn_monster(at(4, 10), TURRET).unwrap();
            assert_eq!(save(&load(start, &saved).unwrap()), saved);
        }
        assert!(hurt > 3, "{hurt}");
    }

    /// Dodge is dexterity / 4 plus skill, less the encumbrance of both legs
    /// over 20 and of the torso over 10 (character_turn.cpp:830). The avoid
    /// roll is compared with 0.01 after the division by the dice.
    #[test]
    fn clothes_hinder_the_dodge_of_a_resident() {
        let mut w = range(Some(Wave::CURRENT), 1);
        let bare = w.resident_dodge(1);
        assert!(bare >= 1.0);
        dress(&mut w, "long_underpants");
        dress(&mut w, "coat_winter");
        let (items, ..) = data();
        let burden = |part| {
            ["long_underpants", "coat_winter"]
                .iter()
                .map(|id| {
                    let item = items.item_kind(id).unwrap();
                    w.armor_stats(item).unwrap().encumbrance_on(part)
                })
                .sum::<u32>() as f32
        };
        let torso = burden(BodyPart::Torso);
        let legs = burden(BodyPart::LegL) + burden(BodyPart::LegR);
        assert!(torso > 0.0);
        assert_eq!(
            w.resident_dodge(1),
            (bare - legs / 20.0 - torso / 10.0).max(0.0)
        );
        // Ten dice of one side always add up to ten.
        let mut rolls = Random(7);
        assert_eq!(dodge_share(0.1, 1, &mut rolls), 0.01);
        assert_eq!(dodge_share(0.099, 1, &mut rolls), 0.0);
    }

    /// Acid flies at speed 10, slow enough to be dodged. With a resident on
    /// the way of a monster's spit at a survivor on foot, a free resident is
    /// hit less often than one whom clothes keep from dodging, and a shot
    /// that is dodged flies on. Each hit goes through the resident's gear.
    #[test]
    fn a_resident_dodges_slow_acid_and_it_flies_on() {
        let count = |dressed: bool| {
            let (mut struck, mut passed) = (0, 0);
            for seed in 0..300 {
                let mut w = range(Some(Wave::CURRENT), seed);
                if dressed {
                    for _ in 0..3 {
                        dress(&mut w, "coat_winter");
                    }
                    assert_eq!(w.resident_dodge(1), 0.0);
                }
                w.spawn_monster(at(6, 10), "mon_zombie_spitter").unwrap();
                w.monster_projectile(0, SpecialAttack::Acid, 0);
                let report = attacks(&w).pop().unwrap();
                if report.defender == Combatant::Resident(1) {
                    if struck == 0 {
                        check_saved_glob(&w, seed, dressed);
                    }
                    struck += 1;
                } else {
                    passed += 1;
                }
            }
            (struck, passed)
        };
        let (free, past_free) = count(false);
        let (held, past_held) = count(true);
        assert!(free < held, "{free} of {held}");
        assert!(past_free > past_held);
    }

    fn check_saved_glob(w: &World<'_>, seed: u64, dressed: bool) {
        let start = || {
            let mut start = range(Some(Wave::CURRENT), seed);
            if dressed {
                for _ in 0..3 {
                    dress(&mut start, "coat_winter");
                }
            }
            start
                .spawn_monster(at(6, 10), "mon_zombie_spitter")
                .unwrap();
            start
        };
        let saved = save(w);
        assert_eq!(save(&load(start(), &saved).unwrap()), saved);
        for field in ["part", "damage"] {
            let mut forged = saved.clone();
            forged["combat"]["report"]["attacks"][0]
                .as_object_mut()
                .unwrap()
                .remove(field);
            assert!(load(start(), &forged).is_err(), "{field}");
        }
    }

    /// The garments over the struck part take their resistance, less the
    /// penetration, off the bullet before the factor of the hit: 28 raw with
    /// penetration 11 and a factor of 1.1. Nothing else changes elsewhere.
    #[test]
    fn a_garment_protects_the_part_it_covers() {
        let mut w = range(Some(Wave::CURRENT), 5);
        dress(&mut w, "kevlar");
        let item = data().0.item_kind("kevlar").unwrap();
        let profile = w.armor_profile(item).unwrap();
        let armor = u32::from(profile.resistance(DamageType::Bullet, 0));
        let dealt = ((28 - armor.saturating_sub(11)) as f64 * 1.1).round() as u16;
        assert!(dealt < 31);
        let units = [DamageUnit {
            kind: DamageType::Bullet,
            amount: 28,
            penetration: 11,
        }];
        let impact = Impact {
            units: &units,
            scale: 1.1,
            shot: None,
        };
        let mut covered = 0;
        for _ in 0..40 {
            // Reset wear between trials so the vest keeps its full resistance.
            let worn = w
                .npc(1)
                .unwrap()
                .gear
                .as_ref()
                .and_then(|g| g.worn.first().copied());
            match worn {
                Some(id) => w.set_cargo_damage(id, 0),
                None => dress(&mut w, "kevlar"),
            }
            let row = w.resident_armor(1, BodyPart::Torso, &impact)[0];
            assert_eq!(row.raw, 31);
            assert!(row.dealt == dealt || row.dealt == 31);
            covered += u32::from(row.dealt == dealt);
            let head = w.resident_armor(1, BodyPart::Head, &impact)[0];
            assert_eq!((head.blocked, head.dealt), (0, 31));
        }
        assert!(covered > 20);
    }

    /// npc::make_angry: aiming at a neutral resident lowers the faction to
    /// -15 and makes them hostile, hit or miss, once. It is saved, and the
    /// reloaded game shoots the same next shot.
    #[test]
    fn aiming_at_a_resident_makes_them_hostile_for_good() {
        let start = || range(Some(Wave::CURRENT), 11);
        let mut w = armed(start());
        assert_eq!(
            w.reputation("wasteland_scavengers")
                .map(|r| (r.likes, r.respect)),
            Some((0, 0))
        );
        assert_eq!(w.apply(Action::Shoot(at(10, 10))), Outcome::Fired);
        let standing = |w: &World<'_>| {
            let r = w.reputation("wasteland_scavengers").unwrap();
            (r.likes, r.respect)
        };
        assert!(w.npc(1).unwrap().hostile);
        assert_eq!(standing(&w), (-15, -15));
        let saved = save(&w);
        assert!(saved.to_string().contains("grudge"));
        let mut again = load(start(), &saved).unwrap();
        assert_eq!(save(&again), saved);
        assert!(again.npc(1).unwrap().hostile);
        for world in [&mut w, &mut again] {
            world.apply(Action::Shoot(at(10, 10)));
        }
        assert_eq!(standing(&w), (-15, -15));
        assert_eq!(save(&again), save(&w));

        for (field, value) in [("hostile", json!(false)), ("duty", json!("follow"))] {
            let mut forged = saved.clone();
            forged["community"]["npcs"][0][field] = value;
            assert!(load(start(), &forged).is_err(), "{field}");
        }
        let mut forged = saved.clone();
        forged["community"]["npcs"][0]["features"]["grudge"]["since"] = json!(u32::MAX);
        assert!(load(start(), &forged).is_err());
    }

    /// Already disliked factions fall by five from where they are (BN takes
    /// the lower of -15 and the value less 5), and an ally leaves first: the
    /// survivor's own faction pays (mutiny), and theirs does not.
    #[test]
    fn standing_falls_as_in_make_angry() {
        let mut w = range(Some(Wave::CURRENT), 1);
        w.spawn_npc(BROKER, at(10, 12)).unwrap();
        for (id, expected) in [(1, -15), (2, -20)] {
            w.anger(id);
            let r = w.reputation("wasteland_scavengers").unwrap();
            assert_eq!((r.likes, r.respect), (expected, expected));
        }

        let mut w = range(Some(Wave::CURRENT), 1);
        let own = w.reputation("your_followers").unwrap();
        let theirs = w.reputation("wasteland_scavengers").unwrap();
        w.npc_mut(1).duty = Duty::Settled;
        w.anger(1);
        let saved = save(&w);
        let mut again = load(range(Some(Wave::CURRENT), 1), &saved).unwrap();
        assert_eq!(self::save(&again), saved);
        assert!(again.npc(1).unwrap().hostile);
        again.anger(1);
        assert_eq!(self::save(&again), saved);
        let after = w.reputation("your_followers").unwrap();
        assert_eq!(after.likes, (own.likes / 2 + 10).max(0));
        assert_eq!(after.respect, own.respect - 5);
        assert_eq!(w.reputation("wasteland_scavengers"), Some(theirs));
        let npc = w.npc(1).unwrap();
        assert!(npc.hostile && npc.duty == Duty::Guard);
    }

    /// A shot that cannot be fired, or aimed in an earlier campaign, angers
    /// nobody, and earlier campaigns store nothing about it.
    #[test]
    fn only_a_fired_shot_of_the_new_rules_angers() {
        let mut w = range(Some(Wave::CURRENT), 1);
        assert_eq!(w.apply(Action::Shoot(at(10, 10))), Outcome::NoGun);
        assert!(!w.npc(1).unwrap().hostile);
        for wave in earlier() {
            let mut w = armed(range(wave, 11));
            let full = w.npc(1).unwrap().hp;
            w.apply(Action::Shoot(at(10, 10)));
            w.apply(Action::Shoot(at(8, 10)));
            assert_eq!(w.npc(1).unwrap().hp, full, "{wave:?}");
            assert!(!w.npc(1).unwrap().hostile);
            assert!(on_resident(&w).is_empty());
            let saved = save(&w);
            assert!(!saved.to_string().contains("grudge"));
            assert_eq!(save(&load(range(wave, 11), &saved).unwrap()), saved);
        }
    }

    /// BN skips friends beside the muzzle: a follower on the next square is
    /// never hit by a shot past them, a neutral neighbor can be.
    #[test]
    fn an_ally_beside_the_shooter_is_left_out() {
        for (duty, spared) in [(Duty::Settled, true), (Duty::Guard, false)] {
            let mut hits = 0;
            for seed in 0..30 {
                let mut w = field(Some(Wave::CURRENT), HOME, seed);
                w.spawn_npc(BROKER, at(12, 10)).unwrap();
                w.npc_mut(1).duty = duty;
                let mut w = armed(w);
                assert_eq!(w.spared(HOME, at(12, 10), at(8, 10)), spared);
                assert!(!w.spared(HOME, at(12, 10), at(12, 10)));
                w.apply(Action::Shoot(at(8, 10)));
                hits += u32::from(w.npc(1).unwrap().hp < w.npc(1).unwrap().max_hp());
            }
            assert_eq!(hits == 0, spared, "{hits}");
        }
    }

    /// An angry passenger cannot stay in the seat, because a save with a
    /// hostile passenger is refused. They stand beside the car after the shot.
    #[test]
    fn an_angry_passenger_leaves_the_car() {
        let mut w = field(Some(Wave::CURRENT), at(1, 1), 4);
        w.spawn_vehicle("car", at(10, 17), East, 0).unwrap();
        let car = w.vehicle(1).unwrap().clone();
        let driver = car
            .parts
            .iter()
            .find(|p| p.part.starts_with("controls"))
            .and_then(|p| car.position(p.offset))
            .unwrap();
        w.player = driver;
        w.spawn_npc(BROKER, at(20, 20)).unwrap();
        w.npc_mut(1).duty = Duty::Follow;
        w.npc_mut(1).position = Point {
            x: driver.x,
            y: driver.y - 2,
        };
        w.vehicle_action(1, VehicleAction::Board).unwrap();
        assert!(w.is_vehicle_passenger(1));
        let mut w = armed(w);
        let seat = w.npc(1).unwrap().position;
        assert!(w.can_see(seat));
        assert_eq!(w.apply(Action::Shoot(seat)), Outcome::Fired);
        assert!(w.npc(1).unwrap().hostile);
        assert!(!w.is_vehicle_passenger(1) || !w.npc(1).unwrap().alive());
        let saved = save(&w);
        let mut start = field(Some(Wave::CURRENT), at(1, 1), 4);
        start.spawn_vehicle("car", at(10, 17), East, 0).unwrap();
        assert_eq!(save(&load(start, &saved).unwrap()), saved);
    }

    /// The shot proved a free exit, but what it did filled every square around
    /// the car. The angry passenger still leaves the seat, to the nearest free
    /// square farther away, and the game saves.
    #[test]
    fn an_angry_passenger_leaves_even_when_the_exits_fill_up() {
        let crowded = || {
            let mut w = field(Some(Wave::CURRENT), at(1, 1), 4);
            w.spawn_vehicle("car", at(10, 17), East, 0).unwrap();
            let car = w.vehicle(1).unwrap().clone();
            let driver = car
                .parts
                .iter()
                .find(|p| p.part.starts_with("controls"))
                .and_then(|p| car.position(p.offset))
                .unwrap();
            w.player = driver;
            w.spawn_npc(BROKER, at(20, 20)).unwrap();
            let waits = Point {
                x: driver.x,
                y: driver.y - 2,
            };
            w.npc_mut(1).duty = Duty::Follow;
            w.npc_mut(1).position = waits;
            for part in &car.parts {
                let mount = car.position(part.offset).unwrap();
                for p in Direction::ALL.into_iter().filter_map(|d| mount.neighbor(d)) {
                    if w.vehicle_at(p).is_none() && w.npc_at(p).is_none() && p != w.player {
                        let _ = w.spawn_monster(p, "mon_zombie");
                    }
                }
            }
            w.spawn_monster(at(3, 3), "mon_zombie").unwrap();
            w
        };
        let mut w = crowded();
        let waited = w.npc(1).unwrap().position;
        w.vehicle_action(1, VehicleAction::Board).unwrap();
        assert!(w.is_vehicle_passenger(1));
        // The square that the passenger left is taken too.
        w.zombies.last_mut().unwrap().position = waited;
        w.anger(1);
        assert!(w.clone().release_hostile_riders().is_err());
        w.set_down_angry(Some(1));
        assert!(!w.is_vehicle_passenger(1));
        let at = w.npc(1).unwrap().position;
        assert!(w.vehicle_at(at).is_none() && w.zombies.iter().all(|m| m.position != at));
        let saved = save(&w);
        assert_eq!(save(&load(crowded(), &saved).unwrap()), saved);
    }

    /// Missions have earned 7 with the faction. BN lowers the number that the
    /// survivor sees, so the shown standing falls to -15 all the same, and the
    /// campaign keeps it without what the missions have earned.
    #[test]
    fn anger_lowers_the_shown_standing_that_missions_have_raised() {
        let mut w = field(Some(Wave::CURRENT), HOME, 1);
        w.enable_mission_events(None).unwrap();
        w.enable_mission_standing(1).unwrap();
        w.spawn_npc(BROKER, at(10, 10)).unwrap();
        w.earn_standing("wasteland_scavengers", 7);
        let shown = |w: &World<'_>| {
            let r = w.reputation("wasteland_scavengers").unwrap();
            (r.likes, r.respect)
        };
        assert_eq!(shown(&w), (7, 7));
        w.anger(1);
        assert_eq!(shown(&w), (-15, -15));
    }

    /// Pellets have no error of their own (ranged.cpp fire_gun): each one that
    /// ends on the square of the resident meets them squarely, with a miss
    /// distance of 0, and a fast pellet cannot be dodged.
    #[test]
    fn a_pellet_on_the_square_of_a_resident_meets_them_squarely() {
        let mut squarely = 0;
        for seed in 0..10 {
            let mut w = field(Some(Wave::CURRENT), HOME, seed);
            w.spawn_npc(BROKER, at(8, 10)).unwrap();
            let beside = at(14, 10);
            let ids = ["remington_870", "shot_00"]
                .map(|name| w.place_single_by_id(beside, name).unwrap());
            for id in ids {
                assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
            }
            assert!(matches!(
                w.apply(Action::ToggleInstance(ids[0])),
                Outcome::Wielded(_)
            ));
            assert_eq!(w.apply(Action::Reload), Outcome::Reloaded);
            assert_eq!(w.apply(Action::Shoot(at(8, 10))), Outcome::Fired);
            squarely += on_resident(&w)
                .iter()
                .filter(|a| a.dodge_roll == 0 && a.result != HitResult::Miss)
                .count();
        }
        assert!(squarely > 2, "{squarely}");
    }

    /// Dexterity 8, no skill and a torso encumbrance of 2 give a dodge of 1.8.
    /// BN multiplies it by five as a float, which is 9, and then cuts.
    #[test]
    fn the_avoid_roll_of_a_person_is_multiplied_as_a_float() {
        assert_eq!(person_avoid(2.0 - 2.0 / 10.0), 9.0);
        assert_eq!(person_avoid(1.19), 5.0);
    }

    /// BN map::clear_path refuses a step between the walls of a turned car, so
    /// a spitter on foot does not spit across the closed corner.
    #[test]
    fn a_spitter_does_not_spit_through_a_closed_corner() {
        let ready = |turned: bool| {
            let mut w = field(Some(Wave::CURRENT), at(1, 1), 9);
            if turned {
                w.spawn_vehicle("car", at(10, 17), SouthEast, 0).unwrap();
            }
            w.player = at(9, 15);
            w.spawn_monster(at(5, 19), "mon_zombie_spitter").unwrap();
            let def = w.monster_definition(w.zombies[0].kind).unwrap();
            w.can_use_special(0, SpecialAttack::Acid, 4, 0, def)
        };
        assert!(ready(false));
        assert!(!ready(true));
    }

    /// Each garment takes its share from a real bullet: of the survivor and of
    /// a turret. The report and the lost health agree, and some bullets that
    /// hit the torso are stopped in part.
    #[test]
    fn real_bullets_go_through_the_armor_of_a_resident() {
        let (mut mine, mut theirs) = (0, 0);
        for seed in 0..80 {
            for turret in [false, true] {
                let mut w = range(Some(Wave::CURRENT), seed);
                dress(&mut w, "kevlar");
                if turret {
                    w.spawn_monster(at(6, 10), TURRET).unwrap();
                    let gun = &data().0.monster_guns().unwrap().for_kind(TURRET)[0];
                    let round = gun.rounds.iter().find(|r| r.id == "9mmfmj").unwrap();
                    w.fire_at(0, Target::Resident(1), gun, round, 0, 0);
                } else {
                    w = armed(w);
                    assert_eq!(w.apply(Action::Shoot(at(10, 10))), Outcome::Fired);
                }
                let Some(report) = on_resident(&w).pop() else {
                    continue;
                };
                let lost = match report.part {
                    Some(part) => w.npc(1).unwrap().max_hp() - w.npc(1).unwrap().part_hp(part),
                    None => w.npc(1).unwrap().max_hp() - w.npc(1).unwrap().hp,
                };
                assert_eq!(report.damage.iter().map(|r| r.dealt).sum::<u16>(), lost);
                let stopped = report.damage.iter().any(|r| r.blocked > 0);
                if report.part == Some(BodyPart::Torso) && stopped {
                    if turret {
                        theirs += 1;
                    } else {
                        mine += 1;
                    }
                }
            }
        }
        assert!(mine > 0 && theirs > 3, "{mine} {theirs}");
    }

    /// A giver who dies from a stray shot fails the job by the usual rule.
    #[test]
    fn a_dead_giver_fails_the_job() {
        for seed in 0..20 {
            let mut w = range(Some(Wave::CURRENT), seed);
            w.npc_mut(1).quest.as_mut().unwrap().status = QuestStatus::Active;
            w.npc_mut(1).hp = 1;
            let mut w = armed(w);
            for _ in 0..4 {
                if w.npc(1).unwrap().alive() {
                    w.apply(Action::Shoot(at(8, 10)));
                }
            }
            if !w.npc(1).unwrap().alive() {
                assert_eq!(
                    w.npc(1).unwrap().quest.as_ref().unwrap().status,
                    QuestStatus::Failed
                );
                return;
            }
        }
        panic!("no stray shot killed the giver");
    }

    pub(in crate::world) fn car_field(
        wave: Option<Wave>,
        facing: Direction,
        home: Point,
    ) -> World<'static> {
        let mut w = field(wave, home, 9);
        w.spawn_vehicle("car", at(10, 17), facing, 0).unwrap();
        w
    }

    /// The walls (7,16) and (8,17) of a car turned to the south-east close the
    /// step from (7,17) to (8,16), both ways, as BN's cache does
    /// (vehicle.cpp check_rotated_intervening). A car in one of the four main
    /// directions closes no step, and a broken wall opens it.
    #[test]
    fn walls_of_a_turned_car_close_the_corner() {
        let new = Some(Wave::CURRENT);
        let w = car_field(new, SouthEast, at(6, 18));
        let walls = [at(7, 16), at(8, 17)];
        assert!(walls.iter().all(|&p| w.vehicle_obstacle(p)));
        assert!(!w.vehicle_obstacle(at(7, 17)) && !w.vehicle_obstacle(at(8, 16)));
        for (from, to) in [(at(7, 17), at(8, 16)), (at(8, 16), at(7, 17))] {
            assert!(w.vehicle_corner(from, to).is_some(), "{from:?}");
        }
        assert_eq!(w.projectile_path(at(8, 16)), [at(7, 17), at(8, 16)]);
        // From the cover rules on a wall of the corner is shot and what is
        // left flies on, so nothing blocks for sure and the line goes on.
        assert_eq!(w.blocked_at(at(8, 16)), None);
        let line = w.shot_line(at(8, 16));
        assert_eq!(line.reach, [at(7, 17), at(8, 16)]);
        assert!(matches!(line.stop, Some(ShotStop::Corner { .. })));

        for wave in earlier() {
            let w = car_field(wave, SouthEast, at(6, 18));
            assert_eq!(w.blocked_at(at(8, 16)), None, "{wave:?}");
        }
        use Direction::{North, South, West};
        for facing in [East, South, West, North] {
            let w = car_field(new, facing, at(1, 1));
            for x in 4..17 {
                for y in 11..23 {
                    for step in [at(x + 1, y + 1), at(x - 1, y + 1)] {
                        assert_eq!(w.vehicle_corner(at(x, y), step), None, "{facing:?}");
                    }
                }
            }
        }
        for wall in walls {
            let mut w = car_field(new, SouthEast, at(6, 18));
            let car = w.vehicle(1).unwrap().clone();
            for (index, part) in car.parts.iter().enumerate() {
                if car.position(part.offset) == Some(wall) {
                    while w.vehicle(1).unwrap().parts[index].hp > 0 {
                        w.damage_vehicle_part(1, index, DamageType::Stab, 60000)
                            .unwrap();
                    }
                }
            }
            assert_eq!(w.vehicle_corner(at(7, 17), at(8, 16)), None);
        }
    }

    /// The survivor's shot and a turret's bullet end before the closed square
    /// and hurt nobody behind it. The turret still fires (gun_actor does not
    /// look for corners), and the game saves.
    #[test]
    fn a_corner_stops_shots_from_both_sides() {
        let new = Some(Wave::CURRENT);
        let start = || {
            let mut w = car_field(new, SouthEast, at(6, 18));
            w.spawn_npc(BROKER, at(20, 20)).unwrap();
            w.npc_mut(1).position = at(8, 16);
            armed(w)
        };
        let mut w = start();
        assert_eq!(w.apply(Action::Shoot(at(8, 16))), Outcome::Fired);
        assert!(on_resident(&w).is_empty());
        assert_eq!(w.npc(1).unwrap().hp, w.npc(1).unwrap().max_hp());
        assert!(w.npc(1).unwrap().hostile, "aimed all the same");

        let start = || {
            let mut w = car_field(new, SouthEast, at(1, 1));
            w.player = at(8, 16);
            w.spawn_monster(at(6, 18), TURRET).unwrap();
            w
        };
        let mut w = start();
        for _ in 0..6 {
            w.advance_time(100).unwrap();
            if !attacks(&w).is_empty() {
                break;
            }
        }
        let shots = attacks(&w);
        assert!(!shots.is_empty());
        for shot in &shots {
            let path = shot.trajectory.as_ref().unwrap();
            if path.path.contains(&at(8, 16)) {
                assert_eq!(path.landing, at(7, 17));
                assert_eq!(shot.result, HitResult::Miss);
            }
        }
        assert_eq!(w.damage_taken(), 0);

        // A save cannot keep anybody on a car square without a seat, so the
        // report of a stopped bullet is reloaded with a resident farther along
        // the same diagonal and the survivor far off.
        let start = || {
            let mut w = car_field(new, SouthEast, at(1, 1));
            w.spawn_monster(at(6, 18), TURRET).unwrap();
            w.spawn_npc(BROKER, at(11, 13)).unwrap();
            w
        };
        let mut w = start();
        let gun = &data().0.monster_guns().unwrap().for_kind(TURRET)[0];
        let round = gun.rounds.iter().find(|r| r.id == "9mmfmj").unwrap();
        w.fire_at(0, Target::Resident(1), gun, round, 0, 0);
        let shot = attacks(&w).pop().unwrap();
        assert_eq!(shot.trajectory.as_ref().unwrap().landing, at(7, 17));
        assert_eq!(shot.result, HitResult::Miss);
        let saved = save(&w);
        assert_eq!(save(&load(start(), &saved).unwrap()), saved);
    }

    /// From the cover rules on a resident does not end a round: it goes on
    /// with what their body let through (creature.cpp). Stand a hulk behind
    /// a resident and fire past them with many seeds, as the survivor at open
    /// ground and as a turret at the hulk, until one round hits both. A body
    /// also shortens the reach, so the survivor aims past the hulk.
    #[test]
    fn a_round_goes_through_a_resident_and_hits_behind() {
        let zombie = Combatant::Monster("mon_zombie_hulk".into());
        let both = |w: &World<'_>| {
            let hits: Vec<_> = attacks(w)
                .into_iter()
                .filter(|a| matches!(a.result, HitResult::Hit | HitResult::Critical))
                .map(|a| a.defender)
                .collect();
            hits == [Combatant::Resident(1), zombie.clone()]
        };
        let line = |home, resident, behind| {
            let mut w = field(Some(Wave::CURRENT), home, 9);
            w.spawn_npc(BROKER, at(20, 20)).unwrap();
            w.npc_mut(1).position = resident;
            w.spawn_monster(behind, "mon_zombie_hulk").unwrap();
            w
        };
        let survivor = (0..80).any(|seed| {
            // Arm before placing the creatures so the hulk does not move or
            // smash the survivor back while picking up and loading the gun.
            let mut w = armed(field(Some(Wave::CURRENT), at(4, 10), 9));
            w.spawn_npc(BROKER, at(20, 20)).unwrap();
            w.npc_mut(1).position = at(5, 10);
            w.spawn_monster(at(6, 10), "mon_zombie_hulk").unwrap();
            w.seed_combat(seed);
            w.apply(Action::Shoot(at(8, 10)));
            both(&w)
        });
        assert!(survivor, "no round of the survivor passed the resident");
        let turret = (0..80).any(|seed| {
            let mut w = line(at(1, 1), at(6, 10), at(8, 10));
            w.spawn_monster(at(4, 10), TURRET).unwrap();
            w.seed_combat(seed);
            let gun = &data().0.monster_guns().unwrap().for_kind(TURRET)[0];
            let round = gun.rounds.iter().find(|r| r.id == "9mmfmj").unwrap();
            let slot = w.zombies[0].spawn_index;
            w.fire_at(1, Target::Monster(slot), gun, round, 0, 0);
            both(&w)
        });
        assert!(turret, "no round of the turret passed the resident");
    }

    /// BN shoots a wall of a closed corner and goes on with what is left
    /// (map.cpp shoot). Leave one point on both walls of a turned car and fire
    /// a turret at a resident behind them with many seeds, until a round
    /// arrives.
    #[test]
    fn a_round_breaks_through_a_weak_corner() {
        let reached = (0..80).any(|seed| {
            let mut w = car_field(Some(Wave::CURRENT), SouthEast, at(1, 1));
            let car = w.vehicle(1).unwrap().clone();
            let weak: Vec<_> = (0..car.parts.len())
                .filter(|&i| {
                    let p = car.position(car.parts[i].offset);
                    p == Some(at(7, 16)) || p == Some(at(8, 17))
                })
                .collect();
            for i in weak {
                w.vehicle_mut(1).parts[i].hp = 1;
            }
            w.spawn_monster(at(6, 18), "mon_turret_antimateriel")
                .unwrap();
            w.spawn_npc(BROKER, at(20, 20)).unwrap();
            w.npc_mut(1).position = at(8, 16);
            w.seed_combat(seed);
            let gun = &data()
                .0
                .monster_guns()
                .unwrap()
                .for_kind("mon_turret_antimateriel")[0];
            let round = &gun.rounds[0];
            w.fire_at(0, Target::Resident(1), gun, round, 0, 0);
            !on_resident(&w)
                .into_iter()
                .all(|a| a.result == HitResult::Miss)
        });
        assert!(reached, "no round passed the corner");
    }

    /// A boomer's spray lands on one of the two walls (BN one_in(2)) and does
    /// not reach the survivor behind the corner.
    #[test]
    fn a_boomer_sprays_a_wall_of_the_corner() {
        let mut walls = std::collections::BTreeSet::new();
        for seed in 0..24 {
            let mut w = field(Some(Wave::CURRENT), at(1, 1), seed);
            w.spawn_vehicle("car", at(10, 17), SouthEast, 0).unwrap();
            w.player = at(8, 16);
            w.spawn_monster(at(6, 18), "mon_boomer").unwrap();
            w.monster_projectile(0, SpecialAttack::Boomer, 0);
            let shot = attacks(&w).pop().unwrap();
            assert_eq!(shot.result, HitResult::Miss);
            for p in [at(7, 16), at(8, 17)] {
                if w.field_at(p, FieldKind::Bile) > 0 {
                    walls.insert((p.x, p.y));
                }
            }
            assert_eq!(w.field_at(at(8, 16), FieldKind::Bile), 0);
        }
        assert_eq!(walls.len(), 2);
    }

    /// The aimed square counts as a whole one when it blocks, a tenth on open
    /// ground and a person as half. A pellet has no error there.
    #[test]
    fn the_aimed_square_sets_the_aim_for_bystanders() {
        let mut w = car_field(Some(Wave::CURRENT), East, at(1, 1));
        w.spawn_npc(BROKER, at(10, 10)).unwrap();
        let wall = (0..24)
            .flat_map(|x| (11..23).map(move |y| at(x, y)))
            .find(|&p| w.vehicle_obstacle(p))
            .unwrap();
        for (target, expected) in [(wall, 0.1), (at(3, 3), 1.0), (at(10, 10), 0.2)] {
            let miss = |error| w.aim_miss(target, error, |i| w.target_size(i, false));
            assert!((miss(0.1) - expected).abs() < 1e-12);
            assert_eq!(miss(0.0), 0.0);
        }
    }

    /// Target::Resident keeps the same value through the dodge of a shot.
    #[test]
    fn an_earlier_campaign_gives_a_resident_no_dodge() {
        for wave in earlier() {
            let mut w = range(wave, 1);
            assert_eq!(w.projectile_dodge(Target::Resident(1), 0), 0.0);
        }
        let mut w = range(Some(Wave::CURRENT), 1);
        assert!(w.projectile_dodge(Target::Resident(1), 0) > 0.0);
    }
}
