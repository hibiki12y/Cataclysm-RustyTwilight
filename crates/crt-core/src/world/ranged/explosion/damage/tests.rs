//! The numbers of one blast that need no world, calculated from BN.
use super::*;
use crate::{
    catalog::checkout::data as checkout, community::CommunityCatalog, Calendar, Cell,
    ExplosionStats, Map, Survivor, Wave,
};
use serde_json::{json, Value};

/// The passes over a square fall by a fifth of the power, and the remainder
/// of BN's single precision decides how many there are.
#[test]
fn passes_fall_by_a_fifth() {
    assert_eq!(passes(100, Share::Full), [100, 80, 60, 40, 20]);
    assert_eq!(passes(100, Share::Half), [50, 30, 10]);
    assert_eq!(passes(70, Share::Full), [70, 56, 42, 28, 14]);
    assert_eq!(passes(70, Share::Half), [35, 21, 7]);
    assert_eq!(passes(16, Share::Full), [16, 12, 9, 6, 3, 0]);
    assert_eq!(passes(5, Share::Half), [2, 1, 0]);
    assert!(passes(50, Share::None).is_empty());
    assert_eq!(share(5, 2), Share::Full);
    assert_eq!(share(5, 3), Share::Half);
    assert_eq!(share(2, 3), Share::None);
}

/// The distance raises the resistance of a tile, and items lose power in
/// single precision, which integers get wrong at 79 and 39.
#[test]
fn distance_shares() {
    assert!(resist_factor(6, 1, 0.0).abs() < 1e-6);
    assert!((resist_factor(6, 3, 0.0) - 1.0 / 3.0).abs() < 1e-6);
    assert!((resist_factor(6, 3, 0.3) - 1.0 / 30.0).abs() < 1e-6);
    assert!((resist_factor(2, 2, 0.0) - 0.5).abs() < 1e-6);
    let items = |power, radius: u16| -> Vec<u16> {
        (0..=radius).map(|d| item_power(power, radius, d)).collect()
    };
    assert_eq!(items(100, 6), [100, 83, 66, 50, 33, 16, 0]);
    assert_eq!(items(120, 6), [120, 100, 79, 60, 39, 20, 0]);
    assert_eq!(items(70, 2), [70, 35, 0]);
    assert!(smoke_stays(6, 3) && !smoke_stays(6, 4) && !smoke_stays(2, 2));
    assert_eq!([5, 11, 31].map(fire_level), [1, 2, 3]);
    assert!(sets_off(30, 30) && !sets_off(29, 30) && !sets_off(3000, 0));
}

fn item(chip: u32, per_quarter: Option<u64>) -> Durability {
    Durability {
        chip,
        wear: 0,
        limit: 4000,
        revives: false,
        per_quarter,
    }
}

/// The largest force and roll that BN compares. The roll is inclusive for a
/// pack, and a type without a damage range never breaks.
#[test]
fn what_a_blast_destroys() {
    // A rag: cotton, threshold 62, one charge per 250 ml.
    let rag = item(6, Some(1));
    assert_eq!(fate(100, &rag, 0.1532), Fate::Destroyed);
    assert_eq!(fate(100, &rag, 0.1533), Fate::Kept);
    assert_eq!(fate(61, &rag, 0.0), Fate::Kept);
    // roll * 62 == 9.5 * 1 is inclusive.
    assert_eq!(fate(100, &rag, 9.5 / 62.0), Fate::Destroyed);
    let none = Durability {
        limit: 0,
        ..item(2, Some(50))
    };
    assert_eq!(fate(3000, &none, 0.0), Fate::Kept);
    // A hammer of threshold 70: c = (3000 - 70) / 4, destroyed above 70 / c.
    let hammer = item(10, None);
    assert_eq!(fate(3000, &hammer, 0.096), Fate::Destroyed);
    assert_eq!(fate(3000, &hammer, 0.095), Fate::Kept);
    // Plastic at 400: 1 - 62 / 84.5.
    let drive = item(6, None);
    assert_eq!(fate(200, &drive, 1.0), Fate::Kept);
    assert_eq!(fate(400, &drive, 0.74), Fate::Destroyed);
    assert_eq!(fate(400, &drive, 0.73), Fate::Kept);
}

/// Wear lowers the threshold and reinforcement raises it.
#[test]
fn wear_changes_the_threshold() {
    let chance = |wear: i64| {
        let worn = Durability {
            wear,
            ..item(6, None)
        };
        let lost = (0..10_000)
            .filter(|&n| fate(400, &worn, f64::from(n) / 10_000.0) == Fate::Destroyed)
            .count();
        lost as f64 / 10_000.0
    };
    for (wear, odds) in [(0, 0.266), (4000, 0.349), (-1000, 0.245), (2000, 0.308)] {
        assert!(
            (chance(wear) - odds).abs() < 0.002,
            "{wear}: {}",
            chance(wear)
        );
    }
}

/// A body that can rise is pulped from its chip resistance alone: flesh at 66
/// with 1 - 2 / 16, plastic with 1 - 6 / 15.
#[test]
fn bodies_are_pulped() {
    let body = |chip| Durability {
        revives: true,
        ..item(chip, None)
    };
    let odds = |chip, force| {
        (0..1600)
            .filter(|&n| fate(force, &body(chip), f64::from(n) / 1600.0) != Fate::Kept)
            .count() as f64
            / 1600.0
    };
    assert!((odds(2, 66) - 0.875).abs() < 0.002);
    assert!((odds(6, 66) - 0.6).abs() < 0.002);
    assert_eq!(odds(2, 10), 0.0);
}

/// The center of the blasts. The survivor stands far west of every blast.
const CENTER: Point = Point { x: 16, y: 11 };
const SIZE: (u16, u16) = (34, 23);

fn at(dx: i16, dy: i16) -> Point {
    Point {
        x: CENTER.x.checked_add_signed(dx).unwrap(),
        y: CENTER.y.checked_add_signed(dy).unwrap(),
    }
}

/// Bare dirt with the tiles of a scene, under the rules of one wave.
fn yard(wave: Wave, tiles: &[(Point, &str, Option<&str>)]) -> World<'static> {
    let data = checkout();
    let cells = (0..SIZE.1)
        .flat_map(|y| (0..SIZE.0).map(move |x| Point { x, y }))
        .map(|p| {
            let (terrain, furniture) = tiles
                .iter()
                .find(|(q, ..)| *q == p)
                .map_or(("t_dirt", None), |&(_, t, f)| (t, f));
            Cell {
                terrain: data.terrain(terrain).unwrap(),
                furniture: furniture.map(|id| data.furniture(id).unwrap()),
            }
        })
        .collect();
    let map = Map::from_cells(data, SIZE.0, SIZE.1, cells);
    let mut w = World::new(map, Point { x: 2, y: 11 }).unwrap();
    let noon = Calendar::new(0, 12, 30).unwrap();
    w.enable_wave(wave).unwrap();
    w.seed_combat(42);
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_settlement(noon).unwrap();
    w.enable_environment(noon, 7).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_lifecycle(5).unwrap();
    w.enable_death_effects().unwrap();
    w.enable_death_spawns().unwrap();
    w.enable_death_blasts().unwrap();
    w.enable_senses(noon).unwrap();
    let people = CommunityCatalog::from_json(
        &json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"friend","name_suffix":"friend","class":"helper","faction":"camp"}
        ])
        .to_string(),
    )
    .unwrap();
    w.enable_community(&people).unwrap();
    w
}

fn charge(w: &World<'_>, id: &str) -> ExplosionStats {
    let catalog = w.map.catalog();
    catalog
        .explosion_stats(catalog.item_kind(id).unwrap())
        .unwrap()
}

fn set_off(w: &mut World<'_>, id: &str) {
    let stats = charge(w, id);
    w.blast_at(CENTER, stats, w.elapsed_moves);
}

fn terrain<'a>(w: &'a World<'_>, p: Point) -> &'a str {
    &w.map.at(p).unwrap().terrain.id
}

fn health(w: &World<'_>, p: Point) -> u16 {
    w.zombies.iter().find(|m| m.position == p).unwrap().hp
}

fn count(w: &World<'_>, p: Point, id: &str) -> usize {
    w.blast_item_ids(p)
        .into_iter()
        .filter(|&i| w.item_id(w.instance(i).unwrap().kind) == id)
        .map(|i| usize::from(w.pack_charges(i).unwrap_or(1)))
        .sum()
}

fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// Load the state into a game built the same way and compare.
fn reload(w: &World<'_>, mut fresh: World<'static>) -> World<'static> {
    fresh
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(saved(&fresh), saved(w));
    fresh
}

const OPEN_FLOOR: &str = "t_rock_floor_no_roof";

/// The grenade of the BN capture blast_damage: the wall and the door beside
/// it open, the bookcase goes, the zombie behind the wall takes half the
/// pressure and no fragments, the armored one 2 + 24.
#[test]
fn a_grenade_does_what_bn_measured() {
    let tiles = [
        (at(0, -1), "t_wall", None),
        (at(0, 1), "t_door_c", None),
        (at(1, 0), "t_dirt", Some("f_bookcase")),
    ];
    let start = || {
        let mut w = yard(Wave::CURRENT, &tiles);
        w.spawn_monster(at(0, -2), "mon_zombie").unwrap();
        w.spawn_monster(at(-2, 0), "mon_zombie_soldier").unwrap();
        w
    };
    let mut w = start();
    let grenade = charge(&w, "grenade_act");
    assert_eq!(
        (
            grenade.damage,
            grenade.radius,
            grenade.fragment_damage,
            grenade.fragment_range
        ),
        (70, 2, 60, 7)
    );
    let behind = health(&w, at(0, -2));
    let soldier = health(&w, at(-2, 0));
    set_off(&mut w, "grenade_act");
    assert_eq!(terrain(&w, at(0, -1)), OPEN_FLOOR);
    assert_eq!(terrain(&w, at(0, 1)), OPEN_FLOOR);
    assert!(w.map.at(at(1, 0)).unwrap().furniture.is_none());
    assert_eq!(behind - health(&w, at(0, -2)), 35);
    assert_eq!(soldier - health(&w, at(-2, 0)), 26);
    reload(&w, start());
}

/// Dynamite opens walls up to three squares and leaves the fourth, and digs
/// shallow pits up to three squares. Its smoke stays within half the radius.
#[test]
fn dynamite_reaches_three_squares() {
    let tiles = [
        (at(0, -1), "t_wall", None),
        (at(3, 0), "t_wall", None),
        (at(0, 4), "t_wall", None),
    ];
    let mut w = yard(Wave::CURRENT, &tiles);
    set_off(&mut w, "dynamite_act");
    assert_eq!(terrain(&w, at(0, -1)), OPEN_FLOOR);
    assert_eq!(terrain(&w, at(3, 0)), OPEN_FLOOR);
    assert_eq!(terrain(&w, at(0, 4)), "t_wall");
    for r in 0..=6 {
        let expected = if r <= 3 { "t_pit_shallow" } else { "t_dirt" };
        assert_eq!(terrain(&w, at(-r, 0)), expected, "{r}");
        let smoke = w.field_at(at(-r, 0), FieldKind::Smoke);
        assert_eq!(smoke, if r <= 3 { 3 } else { 0 }, "{r}");
        assert_eq!(w.field_at(at(-r, 0), FieldKind::Fire), 0);
    }
    reload(&w, yard(Wave::CURRENT, &tiles));
}

/// A campaign of an earlier release keeps the single blow, the cover rule
/// and whole items and residents, and it saves without the new record.
#[test]
fn an_earlier_campaign_keeps_its_blasts() {
    let tiles = [(at(0, -1), "t_wall", None), (at(0, 4), "t_wall", None)];
    for release in ["0.207.0", "0.208.0", "0.209.0"] {
        let old = Wave::of_release(release).unwrap();
        let mut w = yard(old, &tiles);
        w.place_item_by_id(at(1, 0), "bottle_glass", 5).unwrap();
        w.spawn_npc("friend", at(0, 2)).unwrap();
        let hp = w.npcs().next().unwrap().hp;
        set_off(&mut w, "dynamite_act");
        assert_eq!(count(&w, at(1, 0), "bottle_glass"), 5);
        assert_eq!(w.npcs().next().unwrap().hp, hp);
        assert_eq!(terrain(&w, at(-1, 0)), "t_dirt");
        assert!(w.blast_toll().is_none());
        reload(&w, yard(old, &tiles));
    }
}

/// The items of the BN capture: nails and bandages cannot break, a hammer and
/// a drive are too tough at this force, paper and glass go, and the message
/// record names what was destroyed.
#[test]
fn items_under_dynamite() {
    let mut w = yard(Wave::CURRENT, &[]);
    let pile = at(1, 0);
    for (id, n) in [
        ("nail", 100),
        ("bandages", 3),
        ("hammer", 1),
        ("usb_drive", 1),
    ] {
        w.place_item_by_id(pile, id, n).unwrap();
    }
    w.place_item_by_id(pile, "paper", 1).unwrap();
    w.place_item_by_id(pile, "bottle_glass", 20).unwrap();
    let count_any = |w: &World<'_>, id: &str| -> usize {
        w.instances()
            .filter(|i| w.item_id(i.kind) == id)
            .map(|i| usize::from(w.pack_charges(i.id).unwrap_or(1)))
            .sum()
    };
    let kept = ["nail", "bandages", "hammer", "usb_drive"];
    let before = kept.map(|id| count(&w, pile, id));
    set_off(&mut w, "dynamite_act");
    let after: Vec<usize> = kept.iter().map(|id| count_any(&w, id)).collect();
    assert_eq!(after, before);
    assert_eq!(count_any(&w, "paper"), 0);
    assert_eq!(count_any(&w, "bottle_glass"), 0);
    let toll = w.blast_toll().unwrap();
    assert!(toll.destroyed >= 2);
    reload(&w, yard(Wave::CURRENT, &[]));
}

/// A stick on the ground goes off after the first blast, and nobody is
/// credited with the zombie that only the second blast reaches.
#[test]
fn a_stick_on_the_ground_goes_off_without_credit() {
    let start = || {
        let mut w = yard(Wave::CURRENT, &[]);
        w.place_item_by_id(at(3, 0), "dynamite", 1).unwrap();
        w.spawn_monster(at(8, 0), "mon_zombie").unwrap();
        w
    };
    let mut w = start();
    w.zombies[0].hp = 1;
    set_off(&mut w, "dynamite_act");
    assert_eq!(count(&w, at(3, 0), "dynamite"), 0);
    assert!(w.zombies.is_empty());
    assert_eq!(w.kills, 0);
    reload(&w, start());
}

/// The trigger and the outcome are separate. At 30 a stick goes off, at 29 it
/// stays. Special rounds queue every explosion of their effects once.
#[test]
fn detonate_ground_follows_the_item() {
    let mut w = yard(Wave::CURRENT, &[]);
    let p = at(0, 0);
    w.place_item_by_id(p, "dynamite", 1).unwrap();
    let mut queue = BlastQueue::default();
    let mut rng = Random(3);
    w.blast_items(p, 29, 0, &mut rng, &mut queue);
    assert_eq!(count(&w, p, "dynamite"), 1);
    w.blast_items(p, 30, 0, &mut rng, &mut queue);
    assert_eq!(count(&w, p, "dynamite"), 0);
    assert_eq!(queue.waiting.len(), 1);
    let id = w.place_single_by_id(p, "RPG-7_tbg7v").unwrap();
    let mut queue = BlastQueue::default();
    assert!(w.detonate_ground(id, p, KillCredit::Other, &mut rng, &mut queue));
    let mut bursts: Vec<_> = queue
        .waiting
        .iter()
        .map(|b| (b.stats.damage, b.stats.radius))
        .collect();
    bursts.sort_unstable();
    assert_eq!(bursts, [(20, 3), (50, 3)]);
}

/// BN `item::detonate` looks into every container. Dynamite two sacks deep goes
/// off at force 30 and takes both sacks and the hammer beside it along. Below
/// that force nothing goes off.
#[test]
fn dynamite_inside_a_sack_goes_off() {
    let mut w = yard(Wave::CURRENT, &[]);
    let p = at(0, 0);
    let ids = ["bag_canvas", "bag_plastic", "hammer", "dynamite"]
        .map(|id| w.place_single_by_id(p, id).unwrap());
    let [outer, inner, hammer, stick] = ids;
    w.nest(stick, inner);
    w.nest(inner, outer);
    w.nest(hammer, outer);
    let mut queue = BlastQueue::default();
    let mut rng = Random(3);
    w.blast_items(p, 29, 0, &mut rng, &mut queue);
    assert_eq!((w.nested(outer).count(), queue.waiting.len()), (3, 0));
    w.blast_items(p, 30, 0, &mut rng, &mut queue);
    assert_eq!(queue.waiting.len(), 1);
    assert_eq!(w.blast_item_ids(p), [0; 0]);
    assert!(ids.into_iter().all(|id| !w.is_nested(id)));
}

/// A resident takes the fragments and then the pressure, both kept in one
/// report that a save accepts.
#[test]
fn a_resident_is_hit_and_can_be_saved() {
    let mut w = yard(Wave::CURRENT, &[]);
    w.spawn_npc("friend", at(0, 2)).unwrap();
    let hp = w.npcs().next().unwrap().hp;
    set_off(&mut w, "grenade_act");
    assert_eq!(w.npcs().next().unwrap().hp, hp.saturating_sub(95));
    let rows: Vec<u16> = w
        .combat_report()
        .unwrap()
        .attacks
        .iter()
        .flat_map(|a| &a.damage)
        .map(|d| d.raw)
        .collect();
    assert_eq!(rows, [60, 35]);
    reload(&w, yard(Wave::CURRENT, &[]));
}

/// A body that could rise is pulped by the pressure in most rolls, and the
/// pulped body is kept by the save.
#[test]
fn a_body_is_pulped() {
    let pulped = (0..20)
        .filter(|&seed| {
            let start = || {
                let mut w = yard(Wave::CURRENT, &[]);
                w.spawn_monster(at(2, 0), "mon_zombie").unwrap();
                w
            };
            let mut w = start();
            assert!(w.kill_monster(0));
            w.ranged.as_mut().unwrap().rolls = Random(seed);
            set_off(&mut w, "dynamite_act");
            let body = w.corpses().next().unwrap();
            if body.pulped {
                reload(&w, start());
            }
            body.pulped
        })
        .count();
    assert!(pulped >= 12, "{pulped}");
}

/// A charge that was lit and thrown has no item. The blast sets it off, so
/// its deadline is gone too.
#[test]
fn a_thrown_stick_goes_off_early() {
    let mut w = yard(Wave::CURRENT, &[]);
    let stats = ExplosionStats {
        fuse: 100,
        ..charge(&w, "dynamite_act")
    };
    w.arm_explosive("dynamite_act".into(), at(2, 0), stats, None);
    set_off(&mut w, "dynamite_act");
    assert!(w.active_explosives().is_empty());
}

/// An incendiary round leaves fire of the level of its power, and the
/// survivor beside it is touched at once.
#[test]
fn a_fiery_blast_leaves_fire() {
    let mut w = yard(Wave::CURRENT, &[]);
    let stats = charge(&w, "incendiary_hm_rocket");
    w.fired_blast(at(0, 0), stats, true);
    assert_eq!(
        w.field_at(at(0, 0), FieldKind::Fire),
        fire_level(stats.damage)
    );
    let catalog = w.map.catalog();
    assert!(catalog.fiery_round(catalog.item_kind("incendiary_hm_rocket").unwrap()));
    assert!(!catalog.fiery_round(catalog.item_kind("explosive_hm_rocket").unwrap()));
}

/// The death blast of a raptor runs through the same code as a thrown charge:
/// only a new campaign loses the glass beside it.
#[test]
fn a_death_blast_damages_what_is_around() {
    let left: Vec<usize> = [Wave::CURRENT, Wave::of_release("0.209.0").unwrap()]
        .into_iter()
        .map(|wave| {
            let mut w = yard(wave, &[]);
            w.place_item_by_id(at(1, 0), "bottle_glass", 20).unwrap();
            w.spawn_monster(CENTER, "mon_spawn_raptor_unstable")
                .unwrap();
            assert!(w.kill_monster(0));
            count(&w, at(1, 0), "bottle_glass")
        })
        .collect();
    assert!(left[0] < 20 && left[1] == 20, "{left:?}");
}

/// The mini-tank explodes and then leaves its wreck and rounds. BN runs the
/// death function EXPLODE before BROKEN, so its own blast cannot set the rounds
/// off. A grenade that kills the tank goes on after that and sets them off.
#[test]
fn a_tank_drops_its_rounds_after_its_blast() {
    let start = || {
        let mut w = yard(Wave::CURRENT, &[]);
        w.spawn_monster(CENTER, "mon_uafv_xm246e1").unwrap();
        w
    };
    for by_blast in [false, true] {
        let mut w = start();
        if by_blast {
            w.zombies[0].hp = 1;
            set_off(&mut w, "grenade_act");
        } else {
            assert!(w.kill_monster(0));
        }
        // BN puts the rounds on the square east of the wreck.
        let kept = if by_blast { 0 } else { 25 };
        assert_eq!(count(&w, at(1, 0), "120mm_usable_heat"), kept, "{by_blast}");
        assert_eq!(count(&w, CENTER, "broken_uafv_xm246e1"), 1);
        assert!(w.zombies.is_empty());
        reload(&w, start());
        set_off(&mut w, "grenade_act");
        assert_eq!(count(&w, at(1, 0), "120mm_usable_heat"), 0);
    }
}

/// BN holds blasts back while it processes the items on the ground. A tank
/// that an EMP grenade lying there kills therefore drops its rounds first, and
/// its blast sets them off. A grenade in the hand is not held back.
#[test]
fn a_tank_killed_from_the_ground_loses_its_rounds() {
    for on_ground in [true, false] {
        let start = || {
            let mut w = yard(Wave::CURRENT, &[]);
            w.enable_robot_pulses(5).unwrap();
            w.spawn_monster(CENTER, "mon_uafv_xm246e1").unwrap();
            w
        };
        let mut w = start();
        w.zombies[0].hp = 1;
        let tool = w.map.catalog().item_kind("grenade_emp_act").unwrap();
        let radii = w.pulse_radii(tool).unwrap();
        w.apply_pulses(CENTER, radii, 0, on_ground);
        assert!(w.zombies.is_empty());
        assert_eq!(count(&w, CENTER, "broken_uafv_xm246e1"), 1);
        let kept = if on_ground { 0 } else { 25 };
        assert_eq!(
            count(&w, at(1, 0), "120mm_usable_heat"),
            kept,
            "{on_ground}"
        );
        reload(&w, start());
    }
}

/// A car beside a grenade loses health in random parts of the squares that
/// the blast reaches. An earlier campaign leaves it whole. Both reload.
#[test]
fn a_blast_damages_vehicle_parts() {
    let lost = |wave: Wave| {
        let start = || {
            let mut w = yard(wave, &[]);
            let cars = w.map.catalog().vehicle_catalog().unwrap();
            w.enable_vehicles(cars, Calendar::default()).unwrap();
            w.spawn_vehicle("car", at(4, 0), crate::Direction::East, 0)
                .unwrap();
            w
        };
        let mut w = start();
        let total = |w: &World<'_>| -> u32 {
            w.vehicles()
                .flat_map(|v| &v.parts)
                .map(|p| u32::from(p.hp))
                .sum()
        };
        let whole = total(&w);
        let stats = charge(&w, "grenade_act");
        let near = w
            .vehicles()
            .flat_map(|v| {
                v.parts.iter().map(|p| {
                    let x = i32::from(v.origin.x) + i32::from(p.offset[0]);
                    let y = i32::from(v.origin.y) + i32::from(p.offset[1]);
                    Point {
                        x: x as u16,
                        y: y as u16,
                    }
                })
            })
            .min_by_key(|p| (p.x, p.y.abs_diff(CENTER.y)))
            .unwrap();
        let center = Point {
            x: near.x - 1,
            y: near.y,
        };
        w.blast_at(center, stats, w.elapsed_moves);
        reload(&w, start());
        whole - total(&w)
    };
    assert!(lost(Wave::CURRENT) > 0);
    assert_eq!(lost(Wave::of_release("0.209.0").unwrap()), 0);
}

/// Fire that a blast leaves under the survivor burns at once, one time, and
/// again in the next second. The difference to the same blast without fire is
/// that one contact.
#[test]
fn fire_of_a_blast_touches_the_survivor_once() {
    let health = |w: &World<'_>| -> i32 {
        w.injuries()
            .unwrap()
            .parts()
            .map(|(_, p)| i32::from(p.hp))
            .sum::<i32>()
    };
    let run = |fiery| {
        let mut w = yard(Wave::CURRENT, &[]);
        let stats = ExplosionStats {
            damage: 31,
            radius: 1,
            ..charge(&w, "incendiary_hm_rocket")
        };
        let before = health(&w);
        w.fired_blast(Point { x: 3, y: 11 }, stats, fiery);
        let lost = before - health(&w);
        (w, lost)
    };
    let (mut burning, with_fire) = run(true);
    let (_, without) = run(false);
    assert_eq!(burning.field_at(burning.player, FieldKind::Fire), 3);
    // One contact of fire 3 is nine draws from 3 to 12. Two cannot stay this low.
    let contact = with_fire - without;
    assert!((1..=100).contains(&contact), "{contact}");
    let before = health(&burning);
    burning.apply(crate::Action::Wait);
    assert!(health(&burning) < before);
}
