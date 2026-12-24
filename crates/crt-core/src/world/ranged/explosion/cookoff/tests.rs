//! Ammunition that a blast sets off, and tiles with `bash.explosive`. The
//! numbers follow from BN `map::smash_items`, `item::detonate` and
//! `map::bash_ter_success`.
use super::super::BlastQueue;
use crate::{
    catalog::checkout::data as checkout, character::StartingItem, random::Random,
    world::death::KillCredit, Action, Calendar, Catalog, Cell, FieldKind, Map, Point, Survivor,
    Wave, World,
};
use serde_json::{json, Value};

const SIZE: (u16, u16) = (34, 23);
/// Where the rounds lie. The survivor stands far west of it.
const CENTER: Point = Point { x: 16, y: 11 };

fn at(dx: i16, dy: i16) -> Point {
    Point {
        x: CENTER.x.checked_add_signed(dx).unwrap(),
        y: CENTER.y.checked_add_signed(dy).unwrap(),
    }
}

/// Bare dirt with the tiles of a scene, under the rules of one wave.
fn yard(wave: Wave, tiles: &[(Point, &str, Option<&str>)]) -> World<'static> {
    ground(checkout(), wave, tiles)
}

fn ground(
    data: &'static Catalog,
    wave: Wave,
    tiles: &[(Point, &str, Option<&str>)],
) -> World<'static> {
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
    w.enable_senses(noon).unwrap();
    w
}

fn open() -> World<'static> {
    yard(Wave::CURRENT, &[])
}

/// Set off what lies on `p` with a blast of this force and run what follows.
fn hit(w: &mut World<'_>, p: Point, force: u16, seed: u64) {
    let mut queue = BlastQueue::default();
    w.blast_items(p, force, w.elapsed_moves, &mut Random(seed), &mut queue);
    queue.resolve(w);
}

/// Rounds of `id` that lie on any square.
fn lying(w: &World<'_>, id: &str) -> usize {
    w.instances()
        .filter(|i| i.position.is_some() && w.item_id(i.kind) == id)
        .map(|i| usize::from(w.pack_charges(i.id).unwrap_or(1)))
        .sum()
}

fn smoke(w: &World<'_>, p: Point) -> u8 {
    w.field_at(p, FieldKind::Smoke)
}

fn terrain<'a>(w: &'a World<'_>, p: Point) -> &'a str {
    &w.map.at(p).unwrap().terrain.id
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

/// What: special rounds and plain rounds in a fire never go off. Why: BN's
/// fire code never calls `item::detonate`. How: burn the square for a while
/// and look for the gas, the smoke of a round far away and the broken wall.
#[test]
fn fire_never_sets_off_ammunition() {
    let mut w = yard(Wave::CURRENT, &[(at(1, 0), "t_wall", None)]);
    for (id, n) in [("84x246mm_smoke", 1), ("bolt_explosive", 5), ("9mm", 50)] {
        w.place_item_by_id(CENTER, id, n).unwrap();
    }
    w.add_field(CENTER, FieldKind::Fire, 3).unwrap();
    for _ in 0..40 {
        w.apply(Action::Wait);
    }
    assert_eq!(terrain(&w, at(1, 0)), "t_wall");
    assert_eq!(smoke(&w, at(0, 6)), 0);
    assert!(w.blast_toll().is_none());
}

/// What: a smoke round lays its wide cloud. Why: BN `apply_ammo_effects` lays
/// the `aoe` field of `SMOKE_BIG`, radius 6. How: below force 30 nothing
/// happens; at 30 the square six away has smoke, and a save keeps it.
#[test]
fn a_smoke_round_lays_its_cloud() {
    let start = || {
        let mut w = open();
        w.place_item_by_id(CENTER, "84x246mm_smoke", 1).unwrap();
        w
    };
    let mut w = start();
    let rounds = lying(&w, "84x246mm_smoke");
    hit(&mut w, CENTER, 29, 3);
    assert_eq!(
        (lying(&w, "84x246mm_smoke"), smoke(&w, at(6, 0))),
        (rounds, 0)
    );
    hit(&mut w, CENTER, 30, 3);
    assert!(lying(&w, "84x246mm_smoke") < rounds);
    assert_eq!(smoke(&w, at(6, 0)), 3);
    assert_eq!(smoke(&w, at(7, 0)), 0);
    let mut fresh = reload(&w, start());
    fresh.apply(Action::Wait);
    w.apply(Action::Wait);
    assert_eq!(saved(&fresh), saved(&w));
}

/// What: a napalm round lays fire and blows up. Why: `NAPALM` has both an
/// `aoe` field and an explosion. How: fire around the round and the toll of
/// the blast on a wall two squares away.
#[test]
fn a_napalm_round_burns_and_bursts() {
    let mut w = yard(Wave::CURRENT, &[(at(0, 2), "t_door_c", None)]);
    w.spawn_monster(at(2, 0), "mon_zombie").unwrap();
    let hp = w.zombies[0].hp;
    w.place_item_by_id(CENTER, "incendiary_hm_rocket", 1)
        .unwrap();
    hit(&mut w, CENTER, 30, 3);
    assert_eq!(lying(&w, "incendiary_hm_rocket"), 0);
    assert!(w.field_at(at(1, 1), FieldKind::Fire) > 0);
    assert!(w.zombies.first().map_or(0, |m| m.hp) < hp);
}

/// What: an explosive round blows up, and a campaign of an earlier release
/// does not set anything off. Why: the rule is behind `W_COOKOFF`. How: a wall
/// beside the round opens only in the current campaign.
#[test]
fn an_explosive_round_bursts_only_with_the_rule() {
    let tiles = [(at(1, 0), "t_wall", None)];
    let scene = |wave| {
        let mut w = yard(wave, &tiles);
        w.place_item_by_id(CENTER, "bolt_explosive", 3).unwrap();
        w
    };
    let mut w = scene(Wave::CURRENT);
    hit(&mut w, CENTER, 30, 3);
    assert_ne!(terrain(&w, at(1, 0)), "t_wall");
    assert!(lying(&w, "bolt_explosive") < 3);
    let old = Wave::of_release("0.209.0").unwrap();
    let mut w = scene(old);
    let grenade = w
        .map
        .catalog()
        .explosion_stats(w.map.catalog().item_kind("grenade_act").unwrap());
    w.blast_at(CENTER, grenade.unwrap(), w.elapsed_moves);
    assert_eq!(lying(&w, "bolt_explosive"), 3);
    reload(&w, scene(old));
}

/// What: rounds with `COOKOFF` alone only vanish. Why: BN removes one to all
/// of the charges and leaves the rest, with no explosion. How: many seeds; the
/// rest stays, and every count from none to 49 of 50 occurs.
#[test]
fn cookoff_rounds_only_vanish() {
    let mut left = std::collections::BTreeSet::new();
    let mut start = open();
    start.place_item_by_id(CENTER, "9mm", 1).unwrap();
    assert_eq!(lying(&start, "9mm"), 50);
    for seed in 0..400 {
        let mut w = start.clone();
        let mut queue = BlastQueue::default();
        w.blast_items(CENTER, 30, 0, &mut Random(seed), &mut queue);
        assert!(queue.waiting.is_empty());
        assert_eq!(smoke(&w, CENTER), 0);
        let rest = lying(&w, "9mm");
        assert!(rest < 50);
        left.insert(rest);
    }
    assert!(left.contains(&0) && left.contains(&49));
}

/// What: rounds in a gun's magazine and in a bag go off too, once. Why: BN
/// `item::detonate` looks into every item and destroys the holder. How: a
/// loaded pistol and a sack with a smoke round; no round is left in two
/// places, and a second blast changes nothing.
#[test]
fn rounds_inside_go_off_once() {
    let start = || {
        let mut w = open();
        let gun = StartingItem {
            id: "glock_19".into(),
            count: 1,
            magazine: Some("glockmag".into()),
            ammo: Some("9mm".into()),
            charges: Some(10),
            ..Default::default()
        };
        w.place_overflowing(CENTER, std::slice::from_ref(&gun), true)
            .unwrap();
        let bag = w.place_single_by_id(at(0, 3), "bag_canvas").unwrap();
        let round = w.place_single_by_id(at(0, 3), "84x246mm_smoke").unwrap();
        w.nest(round, bag);
        w
    };
    let mut w = start();
    hit(&mut w, CENTER, 30, 5);
    hit(&mut w, at(0, 3), 30, 5);
    assert_eq!(lying(&w, "glock_19") + lying(&w, "bag_canvas"), 0);
    // The sack is gone; what did not go off lies on its square.
    assert!(lying(&w, "84x246mm_smoke") < 4);
    assert_eq!(smoke(&w, at(0, 9)), 3);
    let rounds = lying(&w, "9mm");
    assert!(rounds < 10, "{rounds}");
    let mut fresh = reload(&w, start());
    hit(&mut w, CENTER, 29, 5);
    hit(&mut fresh, CENTER, 29, 5);
    assert_eq!(lying(&w, "9mm"), rounds);
    assert_eq!(saved(&fresh), saved(&w));
}

/// What: a flash round blinds what sees it. Why: BN's `FLASHBANG` has no
/// explosion, only the flash. How: no shipped round has it, so a small catalog
/// defines one beside a monster.
#[test]
fn a_flash_round_dazzles() {
    static DATA: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
    let data = DATA.get_or_init(|| {
        let rows = json!([
            {"type":"terrain","id":"t_dirt","name":"dirt","symbol":".","color":"brown","move_cost":2},
            {"type":"ammo_effect","id":"FLASHBANG","do_flashbang":true},
            {"type":"AMMO","id":"glare","name":"glare","symbol":"=","weight":"10 g",
             "volume":"250 ml","ammo_type":"9mm","count":5,"effects":["FLASHBANG"]},
            {"type":"MONSTER","id":"mon_target","name":"target","hp":50,"speed":100}
        ]);
        Catalog::from_json(&rows.to_string()).unwrap()
    });
    let mut w = ground(data, Wave::CURRENT, &[]);
    w.spawn_monster(at(4, 0), "mon_target").unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    let id = w.place_single_by_id(CENTER, "glare").unwrap();
    let mut queue = BlastQueue::default();
    assert!(w.detonate_ground(id, CENTER, KillCredit::Other, &mut Random(1), &mut queue));
    assert!(queue.waiting.is_empty());
    assert!(w.zombies[0].stunned_until() > w.elapsed_moves);
}

/// The tiles of the checkout that have `bash.explosive`.
const EXPLOSIVE: [(&str, bool, u16); 18] = [
    ("t_nuclear_reactor", false, 100),
    ("t_gas_tank", false, 40),
    ("t_gas_tank_smashed", false, 40),
    ("t_gas_pump_smashed", false, 40),
    ("t_diesel_pump_smashed", false, 40),
    ("t_atm", false, 5),
    ("t_missile", false, 100),
    ("t_plut_generator", false, 25),
    ("t_oil_circ_brkr_l", false, 6),
    ("t_oil_circ_brkr_s", false, 4),
    ("t_switchgear_l", false, 3),
    ("t_switchgear_s", false, 2),
    ("t_lgtn_arrest", false, 4),
    ("t_station_disc", false, 3),
    ("t_current_trans", false, 5),
    ("t_potential_trans", false, 5),
    ("f_grid_plut_generator", true, 25),
    ("f_capacitor", true, 15),
];

/// What: the catalog reads the strength of all 16 terrains and 2 furnitures.
/// Why: a missed one would break silently. How: compare with the list above.
#[test]
fn the_catalog_reads_every_strength() {
    let data = checkout();
    for (id, furniture, strength) in EXPLOSIVE {
        let def = if furniture {
            data.furniture(id)
        } else {
            data.terrain(id)
        };
        let site = &def.unwrap().site;
        let bash = site.whole.bash.as_ref().or(site.bash.as_ref()).unwrap();
        assert_eq!(bash.explosive, strength, "{id}");
    }
}

/// The reactor beside a zombie, under one wave.
fn reactor(wave: Wave) -> World<'static> {
    let mut w = yard(wave, &[(CENTER, "t_nuclear_reactor", None)]);
    w.spawn_monster(at(1, 0), "mon_zombie").unwrap();
    w
}

fn health(w: &World<'_>) -> u16 {
    w.zombies.first().map_or(0, |m| m.hp)
}

/// What: a tile bursts however it breaks. Why: BN calls the explosion in
/// `bash_ter_success`, which every break uses. How: a blow, a falling weight,
/// a shot's certain break and a grenade each hurt the zombie beside it, and a
/// save keeps the result.
#[test]
fn a_tile_bursts_however_it_breaks() {
    let breaks: [fn(&mut World<'_>); 3] = [
        |w| assert!(w.bash_with_force(CENTER, 1000).unwrap()),
        |w| w.batter_down(CENTER, 1000, 1, &mut Random(1)),
        |w| assert!(w.shot_bash(CENTER, 1000, &mut Random(1))),
    ];
    for (n, broken) in breaks.into_iter().enumerate() {
        let mut w = reactor(Wave::CURRENT);
        let hp = health(&w);
        broken(&mut w);
        assert_eq!(terrain(&w, CENTER), "t_concrete", "{n}");
        assert!(health(&w) < hp, "{n}");
        reload(&w, reactor(Wave::CURRENT));
    }
}

/// What: a tile broken inside a blast goes off after it. Why: BN queues the
/// explosion of `bash_ter_success`. How: the pressure of a wave breaks a tank,
/// and the charge joins the queue that hurts the zombie beside it.
#[test]
fn a_tank_broken_by_a_blast_joins_its_queue() {
    let mut w = reactor(Wave::CURRENT);
    let hp = health(&w);
    let hurts = w.batter(CENTER, 1000, 0.0, &mut Random(1));
    let mut queue = BlastQueue::default();
    w.deal_in(hurts, &mut queue);
    assert_eq!((queue.waiting.len(), health(&w)), (1, hp));
    queue.resolve(&mut w);
    assert!(health(&w) < hp);
}

/// What: an earlier campaign breaks the reactor without a blast. Why: the rule
/// is behind `W_COOKOFF`. How: the same blow under release 0.209.0.
#[test]
fn an_earlier_campaign_breaks_quietly() {
    let old = Wave::of_release("0.209.0").unwrap();
    let mut w = reactor(old);
    let hp = health(&w);
    assert!(w.bash_with_force(CENTER, 1000).unwrap());
    assert_eq!(health(&w), hp);
    reload(&w, reactor(old));
}
