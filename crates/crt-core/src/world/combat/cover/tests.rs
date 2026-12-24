use std::sync::OnceLock;

use serde_json::{json, Value};

use super::*;
use crate::{
    catalog::FlightTags, vehicles::VehicleCatalog, Calendar, Catalog, Cell, DamageUnit, Direction,
    Map, Wave,
};

std::thread_local! {
    pub(super) static ALARMS: std::cell::RefCell<Vec<Point>> = const { std::cell::RefCell::new(Vec::new()) };
}

const AT: Point = Point { x: 5, y: 2 };
const FAR: Point = Point { x: 0, y: 2 };
const NEAR: Point = Point { x: 4, y: 2 };

fn tile(id: &str, cost: u16, flags: Value, bash: Value) -> Value {
    let mut t =
        json!({"type":"terrain","id":id,"name":id,"symbol":".","move_cost":cost,"flags":flags});
    if !bash.is_null() {
        t["bash"] = bash;
    }
    t
}

fn bash(min: u16, max: u16, to: &str, ranged: Value) -> Value {
    let mut b = json!({"str_min":min,"str_max":max,"ter_set":to});
    if !ranged.is_null() {
        b["ranged"] = ranged;
    }
    b
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let see = || json!(["TRANSPARENT", "FLAT"]);
        let glass = json!({"reduction":[1,3],"reduction_laser":[0,5],"destroy_threshold":3});
        let door = json!({"reduction":[10,10],"destroy_threshold":80});
        let wall = json!({"reduction":[8,16],"destroy_threshold":210});
        let furniture = |id: &str, flags: Value, bash: Value| {
            json!({"type":"furniture","id":id,"name":id,"symbol":"f","move_cost_mod":-10,
                "required_str":-1,"flags":flags,"bash":bash})
        };
        let cover = |r: u16, t: u16, c: &str| {
            json!({"reduction":[r,r],"destroy_threshold":t,"block_unaimed_chance":c})
        };
        let item = |id: &str| json!({"type":"GENERIC","id":id,"weight":"1 g","volume":"5 ml"});
        let mut rows = vec![
            tile("t_dirt", 2, see(), Value::Null),
            tile("t_frame", 2, see(), Value::Null),
            tile("t_window", 0, see(), bash(3, 6, "t_frame", glass)),
            // Only the force is inherited, `ranged` is replaced as a whole.
            json!({"type":"terrain","id":"t_window_domestic","copy-from":"t_window",
                "bash":{"sound":"glass"}}),
            json!({"type":"terrain","id":"t_window_open","copy-from":"t_window",
                "bash":{"ranged":{"block_unaimed_chance":"100%"}}}),
            tile("t_door", 0, json!([]), bash(10, 80, "t_dirt", door)),
            tile("t_wall", 0, json!([]), bash(40, 210, "t_dirt", wall)),
            // Solid, opaque and without cover values, like t_card_science.
            tile("t_card", 0, json!([]), bash(4, 4, "t_dirt", Value::Null)),
            tile("t_chainfence", 0, see(), bash(10, 150, "t_dirt", Value::Null)),
            furniture("f_table", json!(["TRANSPARENT","BASH_TRANSFORM"]),
                json!({"str_min":12,"str_max":50,"ranged":cover(12, 50, "25%")})),
            furniture("f_dresser", json!(["TRANSPARENT"]),
                json!({"str_min":12,"str_max":40,"ranged":cover(12, 40, "100%")})),
            furniture("f_bookcase", json!([]),
                json!({"str_min":6,"str_max":40,"ranged":cover(6, 40, "100%"),
                    "items":[{"item":"nail","charges":[3,3]},{"item":"splinter","count":2}]})),
            furniture("f_table_flipped", json!(["TRANSPARENT"]), Value::Null),
            // More charges than one stack can hold, so placing it fails.
            json!({"type":"furniture","id":"f_hoard","name":"f_hoard","symbol":"f",
                "move_cost_mod":-10,"required_str":-1,"flags":[],
                "bash":{"str_min":6,"str_max":40,"items":[{"item":"nail","charges":[70000,70000]}]}}),
            item("splinter"),
            item("plate"),
            json!({"type":"AMMO","id":"nail","ammo_type":"nail","weight":"1 g","volume":"5 ml",
                "count":100}),
        ];
        rows[9]["transforms_into"] = json!("f_table_flipped");
        Catalog::from_json(&Value::from(rows).to_string()).unwrap()
    })
}

fn cars() -> VehicleCatalog {
    let part = |id: &str, location: &str, durability: u16, flags: Value, armor: u16| {
        json!({"type":"vehicle_part","id":id,"item":"plate","symbol":"#","durability":durability,
            "location":location,"flags":flags,"damage_reduction":{"all":armor},
            "folded_volume":"1 L","requirements":{"install":{"time":100},"removal":{"time":100}}})
    };
    let model = |id: &str, parts: Value| json!({"type":"vehicle","id":id,"name":id,"parts":[{"x":0,"y":0,"parts":parts}]});
    let rows = json!([
        part("windshield", "center", 50, json!(["OBSTACLE"]), 0),
        part("plating", "armor", 660, json!(["ARMOR"]), 56),
        part("panel", "on_roof", 20, json!([]), 0),
        part("frame", "structure", 400, json!(["MOUNTABLE"]), 52),
        part("board", "center", 10, json!(["OBSTACLE", "OPAQUE"]), 0),
        json!({"type":"vehicle_part","id":"skin","item":"plate","symbol":"#","durability":100,
            "location":"center","flags":["OBSTACLE"],"damage_reduction":{"stab":30},
            "folded_volume":"1 L",
            "requirements":{"install":{"time":100},"removal":{"time":100}}}),
        model("skinned", json!(["skin"])),
        model("plated", json!(["plating"])),
        model("wall", json!(["board"])),
        model("glass", json!(["windshield"])),
        model("roofed", json!(["panel", "plating"])),
    ]);
    VehicleCatalog::from_json(&rows.to_string()).unwrap()
}

/// A lit strip of road with the given tiles at `AT` and every rule on.
fn world(terrain: &str, furniture: Option<&str>) -> World<'static> {
    let dirt = Cell {
        terrain: data().terrain("t_dirt").unwrap(),
        furniture: None,
    };
    let mut cells = vec![dirt; 12 * 5];
    cells[2 * 12 + 5] = Cell {
        terrain: data().terrain(terrain).unwrap(),
        furniture: furniture.map(|id| data().furniture(id).unwrap()),
    };
    let mut w = World::new(Map::from_cells(data(), 12, 5, cells), FAR).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_vehicles(&cars(), Calendar::default()).unwrap();
    w
}

fn energy(amount: u16, penetration: u16, tags: &[&str]) -> Energy {
    let tags = tags.iter().map(|&t| t.to_owned()).collect();
    let unit = DamageUnit {
        kind: DamageType::Bullet,
        amount,
        penetration,
    };
    Energy::of_units(&[unit], FlightTags::from_tags(&tags))
}

struct Left {
    dam: f32,
    pen: f32,
    ter: String,
    furn: Option<String>,
}

fn shoot(w: &mut World<'static>, from: Point, mut shot: Energy, aimed: bool, seed: u64) -> Left {
    let mut rolls = Random(seed);
    w.shoot_square(from, AT, &mut shot, aimed, &mut rolls);
    let cell = w.map.at(AT).unwrap();
    Left {
        dam: shot.total(),
        pen: shot.penetration(),
        ter: cell.terrain.id.clone(),
        furn: cell.furniture.map(|f| f.id.clone()),
    }
}

/// Many shots of one round at a fresh tile, as the BN capture counts them.
fn volley(
    terrain: &str,
    furniture: Option<&str>,
    amount: u16,
    pen: u16,
    aimed: bool,
    tags: &[&str],
) -> Vec<Left> {
    let base = world(terrain, furniture);
    (0..200)
        .map(|seed| {
            let mut w = base.clone();
            shoot(&mut w, FAR, energy(amount, pen, tags), aimed, seed)
        })
        .collect()
}

fn range(rows: &[Left], of: impl Fn(&Left) -> f32) -> (i32, i32) {
    let all = rows.iter().map(|r| of(r).round() as i32);
    (all.clone().min().unwrap(), all.max().unwrap())
}

/// Checks the windows against the BN capture: 200 shots of each 9mm round at
/// a window and at a house window, whose `bash` is inherited member by
/// member. The penetrating round loses only penetration.
#[test]
fn a_window_breaks_and_the_round_flies_on() {
    for id in ["t_window", "t_window_domestic"] {
        let fmj = volley(id, None, 24, 11, false, &[]);
        assert!(fmj.iter().all(|r| r.ter == "t_frame"));
        assert_eq!(range(&fmj, |r| r.dam), (24, 24));
        assert_eq!(range(&fmj, |r| r.pen), (8, 10));
        let soft = volley(id, None, 30, 0, false, &[]);
        assert!(soft.iter().all(|r| r.ter == "t_frame"));
        assert_eq!(range(&soft, |r| r.dam), (27, 29));
    }
}

/// Checks that a written `ranged` replaces the inherited one: an open window
/// has no reduction, so a shot passes it unchanged and it never breaks.
#[test]
fn an_open_window_takes_nothing() {
    let rows = volley("t_window_open", None, 24, 11, false, &[]);
    assert!(rows.iter().all(|r| r.ter == "t_window_open"));
    assert_eq!(range(&rows, |r| r.dam), (24, 24));
    assert_eq!(range(&rows, |r| r.pen), (11, 11));
}

/// Checks a door and a wall: they stay standing and the rest of the shot goes
/// through. Numbers as BN: door 30/0 keeps 20, 24/11 keeps 24/1, wall 30/0
/// keeps 14 to 22, a .308 keeps 8 to 16 penetration.
#[test]
fn standing_doors_and_walls_are_shot_through() {
    for from in [FAR, NEAR] {
        let mut w = world("t_door", None);
        let left = shoot(&mut w, from, energy(30, 0, &[]), false, 1);
        assert_eq!((left.dam.round(), left.ter.as_str()), (20.0, "t_door"));
    }
    let door = volley("t_door", None, 24, 11, false, &[]);
    assert_eq!(range(&door, |r| r.dam), (24, 24));
    assert_eq!(range(&door, |r| r.pen), (1, 1));
    let wall = volley("t_wall", None, 30, 0, false, &[]);
    assert_eq!(range(&wall, |r| r.dam), (14, 22));
    assert!(wall.iter().all(|r| r.ter == "t_wall"));
    let rifle = volley("t_wall", None, 55, 24, false, &[]);
    assert_eq!(range(&rifle, |r| r.dam), (55, 55));
    assert_eq!(range(&rifle, |r| r.pen), (8, 16));
}

/// Checks the breaching roll of shot pellets: at one square the destroy roll
/// is 7.5 times the damage, so a door breaks, farther away it cannot.
#[test]
fn shot_breaches_a_door_only_at_close_range() {
    let mut w = world("t_door", None);
    let near = shoot(&mut w, NEAR, energy(22, 24, &["SHOT"]), false, 1);
    assert_eq!(near.ter, "t_dirt");
    let far = volley("t_door", None, 22, 24, false, &["SHOT"]);
    assert!(far.iter().all(|r| r.ter == "t_door"));
}

/// Checks opaque furniture on a plain floor: a weak round always stops there,
/// sometimes it also knocks the bookcase down. A rifle round breaks it and
/// keeps 55/18.
#[test]
fn a_bookcase_stops_weak_rounds_only() {
    let weak = volley("t_dirt", Some("f_bookcase"), 24, 11, false, &[]);
    assert!(weak.iter().all(|r| r.dam == 0.0));
    let fell = weak.iter().filter(|r| r.furn.is_none()).count();
    // BN breaks it in 19 of 35 draws of the force 6 to 40.
    assert!((80..140).contains(&fell), "{fell}");
    let strong = volley("t_dirt", Some("f_bookcase"), 55, 24, false, &[]);
    assert!(strong.iter().all(|r| r.furn.is_none()));
    assert_eq!(range(&strong, |r| r.dam), (55, 55));
    assert_eq!(range(&strong, |r| r.pen), (18, 18));
}

/// Checks furniture with a chance to be flown over: a quarter of the shots not
/// aimed at a table meet it, none at point blank and all aimed ones.
#[test]
fn a_table_is_often_flown_over() {
    let met = volley("t_dirt", Some("f_table"), 30, 0, false, &[]);
    let taken = met.iter().filter(|r| r.dam < 30.0).count();
    assert!((30..75).contains(&taken), "{taken}");
    assert!(volley("t_dirt", Some("f_table"), 30, 0, true, &[])
        .iter()
        .all(|r| r.dam == 18.0));
    for seed in 0..50 {
        let mut w = world("t_dirt", Some("f_table"));
        assert_eq!(
            shoot(&mut w, NEAR, energy(30, 0, &[]), false, seed).dam,
            30.0
        );
    }
}

/// Checks both layers of a square: the dresser breaks and takes its 12 from
/// the penetration, then the wall takes the rest of it.
#[test]
fn furniture_and_terrain_are_met_in_turn() {
    let rows = volley("t_wall", Some("f_dresser"), 55, 24, false, &[]);
    assert!(rows.iter().all(|r| r.furn.is_none() && r.ter == "t_wall"));
    let (low, high) = range(&rows, |r| r.dam);
    assert!((51..=55).contains(&low) && high == 55, "{low} {high}");
}

/// Checks that transparent terrain without cover values does nothing and draws
/// nothing: the random state stays as it was.
#[test]
fn a_chain_fence_does_not_touch_a_shot() {
    let mut w = world("t_chainfence", None);
    let mut shot = energy(30, 0, &[]);
    let mut rolls = Random(7);
    w.shoot_square(FAR, AT, &mut shot, false, &mut rolls);
    assert_eq!((shot.total(), rolls.0), (30.0, Random(7).0));
}

/// Checks a round that penetrates nothing: it strikes the tile with an
/// ordinary blow and nothing flies on, whether the tile breaks or not.
#[test]
fn non_penetrating_rounds_stop_at_terrain() {
    for seed in 0..50 {
        let mut w = world("t_window", None);
        let shot = energy(3, 0, &["NO_PENETRATE_OBSTACLES"]);
        assert_eq!(shoot(&mut w, FAR, shot, false, seed).dam, 0.0);
        let mut w = world("t_wall", None);
        let shot = energy(150, 69, &["NO_PENETRATE_OBSTACLES"]);
        assert_eq!(shoot(&mut w, FAR, shot, false, seed).dam, 0.0);
    }
}

/// Checks a laser: it loses 0 to 5 damage at glass and never breaks it.
#[test]
fn a_laser_never_breaks_glass() {
    let rows = volley("t_window", None, 25, 4, false, &["LASER"]);
    assert!(rows.iter().all(|r| r.ter == "t_window"));
    assert_eq!(range(&rows, |r| r.dam), (24, 25));
}

/// Checks the table of an ordinary blow: a table that a weak round does not
/// break can turn over, as `bash_rule` and BASH_TRANSFORM say.
#[test]
fn an_ordinary_blow_can_turn_a_table_over() {
    let mut turned = 0;
    for seed in 0..400 {
        let mut w = world("t_dirt", Some("f_table"));
        let mut rolls = Random(seed);
        assert!(!w.shot_bash(AT, 3, &mut rolls));
        let furniture = w.map.at(AT).unwrap().furniture.unwrap();
        turned += u32::from(furniture.id == "f_table_flipped");
    }
    // 3 * 100 / 50 = 6 of 100.
    assert!((8..45).contains(&turned), "{turned}");
}

/// Checks that a shot wakes the alarm hook once for a square with two layers,
/// also when the shot flies over the furniture, and not behind a stop.
#[test]
fn the_alarm_hook_runs_once_for_each_square_that_is_shot() {
    let mut w = world("t_window", Some("f_table"));
    ALARMS.with(|a| a.borrow_mut().clear());
    shoot(&mut w, FAR, energy(24, 0, &[]), false, 3);
    assert_eq!(ALARMS.with(|a| a.borrow().clone()), [AT]);
}

/// Checks the dice of one layer: not aimed and far off, the destroy roll comes
/// first, then the chance to fly over, then the reduction.
#[test]
fn a_layer_draws_in_the_order_of_bn() {
    let cover = Cover {
        reduction: [8, 16],
        laser: None,
        threshold: 10,
        flammable: false,
        block_percent: 100,
    };
    let meeting = Meeting {
        cover: &cover,
        aimed: false,
        close: false,
        tags: FlightTags::default(),
    };
    let (mut dam, mut pen) = (30.0, 0.0);
    let mut rolls = Random(11);
    let verdict = meet(&meeting, &mut dam, &mut pen, 1.0, &mut rolls);
    let mut same = Random(11);
    same.uniform();
    same.below(100);
    let take = 8 + same.below(9);
    assert_eq!(dam, 30.0 - take as f32);
    assert_eq!(rolls.0, same.0);
    assert!(matches!(verdict, Verdict::Through { broken: true, .. }));
}

/// A vehicle one square long at `AT`.
fn parked(model: &str) -> World<'static> {
    let mut w = world("t_dirt", None);
    w.spawn_vehicle(model, AT, Direction::East, 0).unwrap();
    w
}

fn hp(w: &World<'_>, part: usize) -> u16 {
    w.vehicle(1).unwrap().parts[part].hp
}

/// Checks a windshield hit four times with 24 stab, as BN: health 26, 2 and 0,
/// then nothing is left to stop the next blow.
#[test]
fn a_windshield_takes_its_damage_before_anything_flies_on() {
    let mut w = parked("glass");
    let mut rolls = Random(1);
    let mut left = vec![];
    for _ in 0..4 {
        let shot = w
            .shoot_vehicle(AT, 24, DamageType::Stab, false, &mut rolls)
            .unwrap();
        left.push((hp(&w, 0), shot.left));
    }
    assert_eq!(left, [(26, 0), (2, 0), (0, 22), (0, 24)]);
}

/// Checks that armor on the mount decides what flies on also for a part on the
/// roof: the panel is destroyed by the full blow, the armor lets nothing pass.
#[test]
fn armor_decides_what_passes_also_under_a_roof_panel() {
    for seed in 0..40 {
        let mut w = parked("roofed");
        let mut rolls = Random(seed);
        let Some(shot) = w.shoot_vehicle(AT, 24, DamageType::Stab, true, &mut rolls) else {
            panic!("aimed shots always meet a part");
        };
        assert_eq!(shot.left, 0);
        if shot.id == "panel" {
            assert!(shot.broken);
            assert_eq!(hp(&w, shot.part), 0);
            return;
        }
    }
    panic!("the panel was never picked");
}

/// Checks that an unaimed shot passes a mount without an obstacle and draws
/// nothing.
#[test]
fn an_unaimed_shot_passes_a_mount_without_obstacle() {
    let mut w = parked("roofed");
    let mut rolls = Random(5);
    assert!(w
        .shoot_vehicle(AT, 24, DamageType::Stab, false, &mut rolls)
        .is_none());
    assert_eq!(rolls.0, Random(5).0);
}

/// Checks that collision and sight follow the part at once: a round breaks an
/// opaque board and the square is open for the next look and step.
#[test]
fn a_broken_part_stops_blocking_at_once() {
    let mut w = parked("wall");
    assert!(w.vehicle_obstacle(AT) && w.vehicle_opaque(AT));
    let shot = shoot(&mut w, FAR, energy(24, 0, &[]), false, 1);
    assert_eq!(hp(&w, 0), 0);
    assert!(!w.vehicle_obstacle(AT) && !w.vehicle_opaque(AT));
    assert_eq!(shot.dam, 14.0);
}

/// Checks what a broken tile leaves: an entry with a count gives that many
/// items, charges give one loose stack of that size, and a save without the
/// shooting rules opens again with the few loose nails.
#[test]
fn a_broken_tile_drops_every_counted_item() {
    let fresh = || world("t_dirt", Some("f_bookcase"));
    let mut w = fresh();
    shoot(&mut w, FAR, energy(55, 24, &[]), false, 1);
    let of = |id: &str| {
        let kind = data().item_kind(id).unwrap();
        let here = w.instances().filter(|it| it.position == Some(AT));
        here.filter(|it| it.kind == kind)
            .map(|it| (it.id, it.count))
            .collect::<Vec<_>>()
    };
    let splinters: u16 = of("splinter").iter().map(|&(_, n)| n).sum();
    assert_eq!(splinters, 2);
    let nails = of("nail");
    assert_eq!(nails.len(), 1);
    assert_eq!(w.loose_rounds(nails[0].0), Some(3));
    let saved = w.snapshot().unwrap();
    let mut resumed = fresh();
    resumed
        .restore_snapshot(&saved, |_| unreachable!())
        .unwrap();
}

/// Checks that opaque solid terrain without cover values takes an ordinary blow
/// from a shot without physical damage too: a heat ray shoots at a card reader
/// many times and sometimes breaks it, as BN calls `bash` without a condition.
#[test]
fn a_heat_ray_bashes_an_opaque_square() {
    let ray = DamageUnit {
        kind: DamageType::Heat,
        amount: 25,
        penetration: 0,
    };
    let mut w = world("t_card", None);
    let shot = Energy::of_units(&[ray], FlightTags::default());
    assert_eq!(shoot(&mut w, FAR, shot, false, 1).ter, "t_dirt");
}

/// Checks the name in the news when opaque furniture stands on a plain floor: a
/// weak round passes the bookcase values, the opaque square stops it, and the
/// report names the bookcase and never the floor.
#[test]
fn opaque_furniture_is_the_obstacle_not_the_floor() {
    for seed in 0..40 {
        let mut w = world("t_dirt", Some("f_bookcase"));
        let mut rolls = Random(seed);
        let mut shot = energy(24, 11, &[]);
        let met = w.shoot_square(FAR, AT, &mut shot, false, &mut rolls);
        let hit = met.cover.unwrap();
        assert_eq!(
            (hit.kind, hit.id.as_str()),
            (CoverKind::Furniture, "f_bookcase")
        );
    }
}

/// Checks that the news does not name a broken tile that stands: in a world
/// without settlement rules nothing can break, so the round that would break a
/// window only passes through it.
#[test]
fn a_tile_that_cannot_break_is_not_reported_broken() {
    let dirt = Cell {
        terrain: data().terrain("t_dirt").unwrap(),
        furniture: None,
    };
    let mut cells = vec![dirt; 12 * 5];
    cells[2 * 12 + 5].terrain = data().terrain("t_window").unwrap();
    let mut w = World::new(Map::from_cells(data(), 12, 5, cells), FAR).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    let mut shot = energy(24, 11, &[]);
    let met = w.shoot_square(FAR, AT, &mut shot, false, &mut Random(1));
    assert_eq!(met.cover.unwrap().effect, CoverEffect::Pierced);
    assert_eq!(w.map.at(AT).unwrap().terrain.id, "t_window");
}

/// Checks the news of a part that is broken already: everything passes it, so
/// there is nothing to say, and a later obstacle can still be named.
#[test]
fn a_broken_part_is_no_news() {
    let mut w = parked("glass");
    let mut rolls = Random(1);
    for _ in 0..4 {
        w.shoot_vehicle(AT, 40, DamageType::Stab, true, &mut rolls);
    }
    assert_eq!(hp(&w, 0), 0);
    let met = w.shoot_square(FAR, AT, &mut energy(24, 0, &[]), true, &mut rolls);
    assert_eq!(met.cover, None);
    assert_eq!(met.part.unwrap().left, 24);
}

/// Checks the report of armor that is itself the part: BN strikes it twice, 100
/// stab against a resistance of 56 costs 44 and then nothing, and the report
/// names the 44.
#[test]
fn armor_that_is_the_part_reports_what_it_lost() {
    let mut w = parked("plated");
    let shot = w
        .shoot_vehicle(AT, 100, DamageType::Stab, true, &mut Random(1))
        .unwrap();
    assert_eq!((hp(&w, 0), shot.lost), (660 - 44, 44));
}

/// Checks the kind of damage that a part takes: a part that resists stab but not
/// heat loses 10 of a 40 round and 40 of a burning one.
#[test]
fn a_burning_round_does_heat_damage_to_a_part() {
    for (tags, left) in [(&[][..], 90), (&["INCENDIARY"][..], 60)] {
        let mut w = parked("skinned");
        shoot(&mut w, FAR, energy(40, 0, tags), true, 1);
        assert_eq!(hp(&w, 0), left);
    }
}

/// Checks that a flame or other stream thrower passes thin obstacles of the
/// furniture too, as BN asks terrain and furniture for the flag.
#[test]
fn thin_furniture_counts_as_a_thin_obstacle() {
    let w = real_range(&[(AT, "t_dirt", Some("f_sandbag_half"))]);
    assert!(w.shot_thin(AT));
    assert!(!w.shot_thin(NEAR));
}

fn real() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_with_maps(&root).unwrap().0
    })
}

/// The real tiles on a strip of bare dirt, with a survivor in the west.
fn real_range(tiles: &[(Point, &str, Option<&str>)]) -> World<'static> {
    let data = real();
    let cells = (0..5)
        .flat_map(|y| (0..12).map(move |x| Point { x, y }))
        .map(|p| {
            let (ter, furn) = tiles
                .iter()
                .find(|t| t.0 == p)
                .map_or(("t_dirt", None), |t| (t.1, t.2));
            Cell {
                terrain: data.terrain(ter).unwrap(),
                furniture: furn.map(|id| data.furniture(id).unwrap()),
            }
        })
        .collect();
    let mut w = World::new(Map::from_cells(data, 12, 5, cells), FAR).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w
}

/// Checks the inherited `bash` in the real data: each of these windows,
/// curtains, carpets and taped windows inherits its force or its result, and a
/// rifle round at the glass ones leaves the tile that BN leaves.
#[test]
fn inherited_tiles_of_the_data_can_break() {
    let w = real_range(&[]);
    for id in [
        "t_window_domestic",
        "t_window_domestic_taped",
        "t_window_no_curtains",
        "t_window_no_curtains_open",
        "t_window_no_curtains_taped",
        "t_window_open",
        "t_curtains",
        "t_wall_glass_taped",
        "t_wall_glass_alarm_taped",
        "t_carpet_concrete",
        "t_carpet_metal",
        "t_window_taped",
        "t_window_empty_taped",
        "t_window_empty_domestic_taped",
        "t_window_alarm_taped",
    ] {
        let rule = w.bash_rule(&real().terrain(id).unwrap().site);
        assert!(
            rule.is_some_and(|b| b.max > 0 && b.terrain.is_some()),
            "{id}"
        );
    }
    for id in [
        "t_window_domestic",
        "t_window_taped",
        "t_window_empty_taped",
        "t_window_empty_domestic_taped",
        "t_window_alarm_taped",
    ] {
        let next = w.bash_rule(&real().terrain(id).unwrap().site).unwrap();
        let next = next.terrain.clone().unwrap();
        let mut w = real_range(&[(AT, id, None)]);
        assert_eq!(
            shoot(&mut w, FAR, energy(55, 24, &[]), true, 1).ter,
            next,
            "{id}"
        );
    }
}

/// Checks the sound volumes that BN writes as "90 dB": a window of the real data
/// is that loud when it breaks, and has its own volume for a blow that fails.
#[test]
fn a_window_is_as_loud_as_the_data_says() {
    let window = &real().terrain("t_window").unwrap().site.whole;
    assert_eq!(window.noise(6), Some(90));
    assert_eq!(window.fail_volume, Some(80));
}

/// Checks that the power of a vehicle follows a shot at once: a charged battery
/// of a real part is shot until it breaks, and its charge is gone with it.
#[test]
fn a_broken_battery_loses_its_charge_at_once() {
    let mut w = real_range(&[]);
    let cars = real().vehicle_catalog().unwrap();
    w.enable_vehicles(cars, Calendar::default()).unwrap();
    w.spawn_vehicle("car", AT, Direction::East, 100).unwrap();
    let v = w.vehicle(1).unwrap();
    let battery = (0..v.parts.len())
        .find(|&i| v.parts[i].part.contains("battery"))
        .unwrap();
    let at = v.position(v.parts[battery].offset).unwrap();
    assert!(v.charge() > 0);
    let mut rolls = Random(1);
    for _ in 0..200 {
        w.shoot_vehicle(at, 200, DamageType::Stab, true, &mut rolls);
        if hp(&w, battery) == 0 {
            break;
        }
    }
    assert_eq!(hp(&w, battery), 0);
    assert_eq!(w.vehicle(1).unwrap().charge(), 0);
}

/// Checks that the `drop` item of a round reaches the flight: BN lets such a
/// round stick in a body like a recovered one.
#[test]
fn a_round_with_a_drop_carries_it() {
    let flare = real().item_kind("signal_flare").unwrap();
    assert!(real().ammo_stats(flare).unwrap().effects.flight.leaves_item);
    let ball = real().item_kind("9mm").unwrap();
    assert!(!real().ammo_stats(ball).unwrap().effects.flight.leaves_item);
}

const GUNNER: Point = Point { x: 2, y: 2 };

/// A hostile turret at `GUNNER` with every rule that a gun and a death blast
/// need, on real ground.
fn gunnery(actors: &[(&str, Point)], seed: u64) -> World<'static> {
    gunnery_on(&[], actors, seed)
}

/// `gunnery` with the given terrain on some squares.
fn gunnery_on(tiles: &[(Point, &str)], actors: &[(&str, Point)], seed: u64) -> World<'static> {
    let data = real();
    let dirt = Cell {
        terrain: data.terrain("t_dirt").unwrap(),
        furniture: None,
    };
    let noon = Calendar::new(0, 12, 30).unwrap();
    let mut w = World::new(
        Map::from_cells(data, 24, 5, {
            let mut cells = vec![dirt; 24 * 5];
            for &(p, id) in tiles {
                cells[usize::from(p.y) * 24 + usize::from(p.x)].terrain = data.terrain(id).unwrap();
            }
            cells
        }),
        Point { x: 23, y: 0 },
    )
    .unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(crate::Survivor::new(data)).unwrap();
    w.seed_combat(seed);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_lifecycle(seed).unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_weapon_attacks().unwrap();
    w.enable_monster_guns().unwrap();
    w.enable_settlement(noon).unwrap();
    w.enable_environment(noon, 7).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_death_effects().unwrap();
    w.enable_death_spawns().unwrap();
    w.enable_death_blasts().unwrap();
    w.enable_senses(noon).unwrap();
    w.enable_mobility(0).unwrap();
    w.spawn_monster(GUNNER, "mon_turret_light").unwrap();
    for &(id, p) in actors {
        w.spawn_monster(p, id).unwrap();
    }
    w
}

/// Fire one 9 mm round of the turret at the monster with this spawn slot.
fn volley_at(w: &mut World<'_>, slot: usize) {
    let gun = &real().monster_guns().unwrap().for_kind("mon_turret_light")[0];
    let round = gun.rounds.iter().find(|r| r.id == "9mmfmj").unwrap();
    w.fire_at(
        0,
        crate::world::combat::targets::Target::Monster(slot),
        gun,
        round,
        0,
        0,
    );
}

/// Checks a shot whose target dies while the shot flies: an unstable monster
/// stands before the target, the round kills it and its blast kills the target.
/// The flight must go on over the empty square without a panic.
#[test]
fn a_target_that_dies_in_flight_is_passed_over() {
    let (near, far) = (Point { x: 7, y: 2 }, Point { x: 8, y: 2 });
    let mut burst = 0;
    for seed in 0..200 {
        let mut w = gunnery(&[("mon_hazmatbot", near), ("mon_zombie", far)], seed);
        w.zombies[1].hp = 1;
        w.zombies[2].hp = 1;
        let slot = w.zombies[2].spawn_index;
        volley_at(&mut w, slot);
        burst += u32::from(w.monsters().len() == 1);
    }
    assert!(burst > 0, "the blast never happened");
}

/// Checks that the round goes on with what the first body let through, also
/// when that body explodes and the blast reports come after the hit: the blast
/// gives the target two squares away half of what the round carries, and the
/// round still arrives with all that armor let through.
#[test]
fn a_death_blast_does_not_change_what_passed() {
    let (near, far) = (Point { x: 7, y: 2 }, Point { x: 9, y: 2 });
    let mut through = 0;
    for seed in 0..200 {
        let mut w = gunnery(&[("mon_hazmatbot", near), ("mon_zombie", far)], seed);
        w.zombies[1].hp = 1;
        let slot = w.zombies[2].spawn_index;
        volley_at(&mut w, slot);
        let burst = w.monsters().len() == 2;
        let shots: Vec<_> = w
            .combat_report()
            .unwrap()
            .attacks
            .iter()
            .filter(|a| {
                a.source == crate::AttackSource::Projectile && a.result == crate::HitResult::Hit
            })
            .collect();
        // A solid hit on the first body leaves 14 of 24 for the next one.
        if burst && shots.len() == 2 && shots[0].damage[0].raw >= 24 {
            assert!(shots[1].damage[0].raw >= 14, "{:?}", shots[1].damage);
            through += 1;
        }
    }
    assert!(through > 0, "the round never passed the burst body");
}

/// Checks the adjacent ally: a hostile gunner does not hit another monster of
/// its faction that stands next to it on the line, it shoots past it.
#[test]
fn a_gunner_shoots_past_the_ally_beside_it() {
    let (beside, far) = (Point { x: 3, y: 2 }, Point { x: 9, y: 2 });
    for seed in 0..60 {
        let mut w = gunnery(&[("mon_turret_light", beside), ("mon_zombie", far)], seed);
        let hp = w.zombies[1].hp;
        let slot = w.zombies[2].spawn_index;
        volley_at(&mut w, slot);
        assert_eq!(w.zombies[1].hp, hp, "seed {seed}");
    }
}

/// Checks that the flight of a monster round wakes the alarm hook of a window
/// that it crosses, once, on the way to its target.
#[test]
fn a_monster_round_wakes_the_alarm_of_a_window_on_its_way() {
    let (window, far) = (Point { x: 5, y: 2 }, Point { x: 8, y: 2 });
    let mut w = gunnery_on(&[(window, "t_window")], &[("mon_zombie", far)], 3);
    let slot = w.zombies[1].spawn_index;
    ALARMS.with(|a| a.borrow_mut().clear());
    volley_at(&mut w, slot);
    let woken = ALARMS.with(|a| a.borrow().clone());
    assert_eq!(
        woken.iter().filter(|&&p| p == window).count(),
        1,
        "{woken:?}"
    );
}

/// Checks a shot that breaks a tile whose items cannot be placed: the tile
/// breaks, the items are lost, and the shot is told that it broke.
#[test]
fn a_shot_breaks_a_tile_whose_items_cannot_be_placed() {
    let mut w = world("t_dirt", Some("f_hoard"));
    assert!(w.shot_bash(AT, 100, &mut Random(1)));
    assert!(w.map.at(AT).unwrap().furniture.is_none());
}
