//! Hacksaw, bolt cutters and cutting torch on neighbouring squares, sawn-off
//! guns and the lamp that burns welding gas, with the data of the checkout.

use crt_core::{
    character::{CharacterProfile, StartingItem},
    work::{Offer, Target, Work, WorkEnd},
    Action, BnSave, Calendar, Catalog, Direction, FieldKind, Item, MapSpec, Point, Survivor, Wave,
    World,
};
use serde_json::{json, Value};
use std::sync::OnceLock;

const HERE: Point = Point { x: 2, y: 1 };
const AT: Point = Point { x: 3, y: 1 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .unwrap()
    })
}

fn kind(id: &str) -> Item {
    data().item_kind(id).unwrap()
}

/// A map with `target` east of the survivor. `f_` names are furniture.
fn map(target: &str) -> crt_core::Map<'static> {
    let mut spec = json!({
        "rows":["......","...X..","......"],
        "fill_ter":"t_floor",
    });
    if target.starts_with("f_") {
        spec["furniture"] = json!({"X": target});
    } else {
        spec["terrain"] = json!({"X": target});
    }
    let spec: MapSpec = serde_json::from_value(spec).unwrap();
    spec.build(data()).unwrap()
}

fn gear(id: &str) -> StartingItem {
    StartingItem {
        id: id.to_owned(),
        count: 1,
        // Everything goes into the pack, so that handling times are fixed.
        flags: ["no_auto_equip".to_owned()].into(),
        ..StartingItem::default()
    }
}

fn tank(id: &str, gas: u32) -> StartingItem {
    StartingItem {
        ammo: Some("oxyacetylene".to_owned()),
        charges: Some(gas),
        ..gear(id)
    }
}

/// A survivor with STR 8, speed 100 and no skills next to `target`, who owns
/// `items`.
fn campaign(target: &str, wave: Option<Wave>, items: &[StartingItem]) -> World<'static> {
    let mut w = World::new(map(target), HERE).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.prepare_gun_mods().unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    let mut items = items.to_vec();
    // Room for what the test carries.
    items.insert(
        0,
        StartingItem {
            flags: Default::default(),
            ..gear("backpack")
        },
    );
    let profile: CharacterProfile = serde_json::from_value(json!({
        "scenario":"test","profession":"test","title":"test","female":false,"age":30,
        "cash":0,"start_day":0,"location":"test",
        "stats":{"strength":8,"dexterity":8,"intelligence":8,"perception":8},
        "traits":[],"skills":{},"items":items,"known_books":[],
        "points":{"stats":0,"traits":0,"skills":0}
    }))
    .unwrap();
    w.equip_profile(&profile).unwrap();
    w
}

fn game(target: &str, items: &[&str]) -> World<'static> {
    let items: Vec<_> = items.iter().map(|id| gear(id)).collect();
    campaign(target, Some(Wave::CURRENT), &items)
}

fn item(w: &World<'_>, id: &str) -> u64 {
    let wanted = kind(id);
    w.instances().find(|it| it.kind == wanted).unwrap().id
}

/// How many of `id` lie on the floor, counted in pieces or charges.
fn lying(w: &World<'_>, id: &str) -> u32 {
    let wanted = kind(id);
    let stacks = data().item_definition(id).unwrap().count_by_charges;
    w.instances()
        .filter(|it| it.kind == wanted && it.position.is_some())
        .map(|it| {
            if stacks {
                u32::from(
                    w.loose_rounds(it.id)
                        .unwrap_or_else(|| data().item_definition(id).unwrap().default_charges),
                )
            } else {
                1
            }
        })
        .sum()
}

fn offer(w: &World<'_>, job: &str, target: Target) -> Option<Offer> {
    let offers = w.work_offers(crt_core::work::Worker::Survivor, &target);
    offers.into_iter().find(|o| o.job.id == job)
}

/// Start `job` on the square for at most `budget` world moves.
fn start(w: &mut World<'_>, job: &str, budget: u32) -> (u32, WorkEnd) {
    let found = offer(w, job, Target::Square(AT));
    let order = found
        .unwrap_or_else(|| panic!("no {job} at {:?} from {:?}", tile(w), w.player()))
        .order;
    let report = w.start_work(job, order, budget).unwrap();
    (report.moves, report.end)
}

fn refusal(w: &World<'_>, job: &str, target: Target) -> String {
    offer(w, job, target).unwrap().plan.unwrap_err().en
}

fn tile(w: &World<'_>) -> (String, Option<String>) {
    let cell = w.map().at(AT).unwrap();
    (
        cell.terrain.id.clone(),
        cell.furniture.map(|f| f.id.clone()),
    )
}

fn gas(w: &World<'_>, tank: u64) -> u32 {
    w.magazine_load(tank).map_or(0, |(_, n)| u32::from(n))
}

fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// Save `w` as JSON text and load it into a new world.
fn reload(w: &World<'_>, target: &str) -> World<'static> {
    let text = serde_json::to_string(&saved(w)).unwrap();
    let mut next = World::new(map(target), HERE).unwrap();
    if let Some(wave) = w.wave() {
        next.enable_wave(wave).unwrap();
    }
    next.prepare_gun_mods().unwrap();
    next.set_survivor(Survivor::new(data())).unwrap();
    next.enable_injuries().unwrap();
    next.enable_combat().unwrap();
    next.enable_ranged().unwrap();
    next.enable_senses(Calendar::default()).unwrap();
    next.enable_settlement(Calendar::default()).unwrap();
    next.restore_snapshot(&serde_json::from_str(&text).unwrap(), |_| {
        anyhow::bail!("one zone")
    })
    .unwrap();
    next
}

/// Each tool cuts the tiles of BN into the tiles of BN, in BN's time, and
/// leaves BN's by-products. A hacksaw at SAW_M 2, STR 8 works at 105 moves a
/// second, so 2 minutes are ceil(12000 * 100 / 105) world moves.
#[test]
fn every_tool_cuts_as_bn_does() {
    type Row = (
        &'static str,
        &'static str,
        &'static str,
        (&'static str, Option<&'static str>),
        u32,
        &'static [(&'static str, u32, u32)],
    );
    let rows: [Row; 7] = [
        (
            "hacksaw",
            "hacksaw",
            "t_chainfence_posts",
            ("t_dirt", None),
            11_429,
            &[("pipe", 6, 6)],
        ),
        (
            "hacksaw",
            "hacksaw",
            "t_chainfence",
            ("t_dirt", None),
            57_143,
            &[("pipe", 6, 6), ("steel_chunk", 20, 20)],
        ),
        (
            "boltcutters",
            "bolt_cutters",
            "t_chainfence",
            ("t_chainfence_posts", None),
            500,
            &[("wire", 20, 20)],
        ),
        (
            "boltcutters",
            "bolt_cutters",
            "t_chaingate_l",
            ("t_chaingate_c", None),
            100,
            &[("scrap", 3, 3)],
        ),
        (
            "oxy_torch",
            "cutting_torch",
            "t_chainfence",
            ("t_dirt", None),
            900,
            &[("pipe", 1, 4), ("wire", 4, 16)],
        ),
        (
            "oxy_torch",
            "cutting_torch",
            "f_rack",
            ("t_floor", None),
            100,
            &[("steel_chunk", 2, 6)],
        ),
        (
            "oxy_torch",
            "cutting_torch",
            "f_safe_l",
            ("t_floor", Some("f_safe_o")),
            1_500,
            &[],
        ),
    ];
    for (tool, job, target, after, moves, yields) in rows {
        let mut w = campaign(
            target,
            Some(Wave::CURRENT),
            &[gear(tool), gear("goggles_welding"), tank("weldtank", 240)],
        );
        assert_eq!(
            start(&mut w, job, 100_000),
            (moves, WorkEnd::Finished),
            "{job} {target}"
        );
        assert_eq!(
            tile(&w),
            (after.0.to_owned(), after.1.map(str::to_owned)),
            "{job} {target}"
        );
        for &(id, min, max) in yields {
            let n = lying(&w, id);
            assert!((min..=max).contains(&n), "{job} {target}: {n} {id}");
        }
    }
}

/// What BN cannot cut is not offered: a block of another tool, one's own
/// square and furniture without a block of the tool, which protects the fence
/// below it. CRT puts the floor where BN stores the result `t_null` of a junk
/// door.
#[test]
fn only_bn_blocks_are_offered() {
    // A fence with a safe on it, and a fence under the survivor.
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":["......","..YX..","......"],
        "fill_ter":"t_floor",
        "terrain":{"X":"t_chainfence_posts","Y":"t_chainfence_posts"},
        "furniture":{"X":"f_safe_l"},
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HERE).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.prepare_gun_mods().unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.place_item(Point { x: 2, y: 2 }, kind("hacksaw"), 1)
        .unwrap();
    assert!(offer(&w, "hacksaw", Target::Square(AT)).is_none());
    assert!(offer(&w, "hacksaw", Target::Square(HERE)).is_none());
    let w = game("t_bars", &["boltcutters"]);
    assert!(offer(&w, "bolt_cutters", Target::Square(AT)).is_none());
    assert!(offer(&w, "bolt_cutters", Target::Square(HERE)).is_none());
    let mut w = campaign(
        "t_junk_door_c",
        Some(Wave::CURRENT),
        &[
            gear("oxy_torch"),
            gear("goggles_welding"),
            tank("weldtank", 240),
        ],
    );
    assert_eq!(start(&mut w, "cutting_torch", 10_000).1, WorkEnd::Finished);
    assert_eq!(tile(&w).0, "t_rock_floor_no_roof");
}

/// A saw with the quality alone and the wire saw with the action alone both
/// cut metal.
#[test]
fn a_quality_or_an_action_makes_a_saw() {
    for tool in ["toolbox", "wire_saw", "hacksaw"] {
        let w = game("t_chainfence_posts", &[tool]);
        let plan = offer(&w, "hacksaw", Target::Square(AT)).unwrap().plan;
        assert_eq!(plan.unwrap().moves, 12_000, "{tool}");
    }
}

/// The torch burns gas of a tank: 2 charges a second, all of them asked for
/// at the start. A battery is no gas, and goggles must be on the person.
#[test]
fn the_torch_burns_the_gas_of_a_tank() {
    let mut w = campaign(
        "t_chainfence",
        Some(Wave::CURRENT),
        &[
            gear("oxy_torch"),
            gear("goggles_welding"),
            tank("tinyweldtank", 60),
        ],
    );
    let bottle = item(&w, "tinyweldtank");
    assert_eq!(
        offer(&w, "cutting_torch", Target::Square(AT))
            .unwrap()
            .plan
            .unwrap()
            .note
            .unwrap()
            .en,
        "18 charges"
    );
    assert_eq!(
        start(&mut w, "cutting_torch", 10_000),
        (900, WorkEnd::Finished)
    );
    assert_eq!(gas(&w, bottle), 42);

    let w = campaign(
        "t_chainfence",
        Some(Wave::CURRENT),
        &[
            gear("oxy_torch"),
            gear("goggles_welding"),
            tank("tinyweldtank", 17),
        ],
    );
    assert_eq!(
        refusal(&w, "cutting_torch", Target::Square(AT)),
        "Not enough charges to cut this, 18 required."
    );
    let w = game(
        "t_chainfence",
        &["oxy_torch", "goggles_welding", "heavy_battery_cell"],
    );
    assert!(refusal(&w, "cutting_torch", Target::Square(AT)).starts_with("Not enough"));
    let mut w = game("t_chainfence", &["oxy_torch"]);
    assert_eq!(
        refusal(&w, "cutting_torch", Target::Square(AT)),
        "You need welding goggles to do that."
    );
    w.place_item(Point { x: 2, y: 2 }, kind("goggles_welding"), 1)
        .unwrap();
    assert!(refusal(&w, "cutting_torch", Target::Square(AT)).contains("goggles"));
}

/// Of several tanks one must hold the whole cut, and the torch burns that one
/// alone, also after a save, as BN has one tank in the torch. An empty tank
/// has no load, which a save would refuse.
#[test]
fn gas_of_two_tanks_is_not_added() {
    let kit = |a, b| {
        campaign(
            "t_chainfence",
            Some(Wave::CURRENT),
            &[
                gear("oxy_torch"),
                gear("goggles_welding"),
                tank("tinyweldtank", a),
                tank("weldtank", b),
            ],
        )
    };
    assert!(refusal(&kit(10, 10), "cutting_torch", Target::Square(AT)).starts_with("Not"));
    let mut w = kit(10, 240);
    let (small, big) = (item(&w, "tinyweldtank"), item(&w, "weldtank"));
    assert_eq!(start(&mut w, "cutting_torch", 10_000).1, WorkEnd::Finished);
    assert_eq!((gas(&w, small), gas(&w, big)), (10, 222));
    let mut w = kit(10, 240);
    assert_eq!(start(&mut w, "cutting_torch", 500).1, WorkEnd::Spent);
    let mut w = reload(&w, "t_chainfence");
    assert_eq!(w.continue_work(10_000).unwrap().end, WorkEnd::Finished);
    assert_eq!((gas(&w, small), gas(&w, big)), (10, 222));
    let mut w = kit(18, 0);
    assert_eq!(start(&mut w, "cutting_torch", 10_000).1, WorkEnd::Finished);
    assert_eq!(w.magazine_load(small), None);
    assert_eq!(gas(&reload(&w, "t_chainfence"), small), 0);
}

/// A paused cut goes on after a save and needs gas again: without the tank it
/// stops at once and keeps its work.
#[test]
fn a_cut_stops_without_gas_and_goes_on_after_a_reload() {
    let mut w = campaign(
        "t_chainfence",
        Some(Wave::CURRENT),
        &[
            gear("oxy_torch"),
            gear("goggles_welding"),
            tank("tinyweldtank", 60),
        ],
    );
    let bottle = item(&w, "tinyweldtank");
    assert_eq!(start(&mut w, "cutting_torch", 400), (400, WorkEnd::Spent));
    assert_eq!(gas(&w, bottle), 52);
    let mut w = reload(&w, "t_chainfence");
    assert_eq!(w.current_work().map(|work| work.worked), Some(400));
    let mut gone = w.clone();
    let dropped = Action::Drop {
        id: bottle,
        count: 1,
        position: Point { x: 2, y: 2 },
    };
    gone.apply(dropped);
    gone.apply(Action::Step(Direction::North));
    gone.apply(Action::Step(Direction::North));
    gone.apply(Action::Step(Direction::South));
    let report = gone.continue_work(10_000).unwrap();
    assert!(matches!(report.end, WorkEnd::Stopped(_)), "{report:?}");
    assert_eq!(gone.current_work().map(|work| work.worked), Some(400));
    let report = w.continue_work(10_000).unwrap();
    assert_eq!((report.moves, report.end), (500, WorkEnd::Finished));
    assert_eq!(gas(&w, bottle), 42);
    assert_eq!(tile(&w).0, "t_dirt");
}

/// A save in the middle of a cut ends in the same world as one run: the same
/// tile, by-products, dice and time.
#[test]
fn a_saved_cut_ends_like_one_run() {
    for (tool, job, total) in [
        ("oxy_torch", "cutting_torch", 900),
        ("hacksaw", "hacksaw", 57_143),
    ] {
        let fresh = campaign(
            "t_chainfence",
            Some(Wave::CURRENT),
            &[gear(tool), gear("goggles_welding"), tank("weldtank", 240)],
        );
        let mut whole = fresh.clone();
        assert_eq!(start(&mut whole, job, 100_000), (total, WorkEnd::Finished));
        for part in [1, 99, 450] {
            let mut w = fresh.clone();
            let (first, end) = start(&mut w, job, part);
            assert_eq!(end, WorkEnd::Spent);
            let mut w = reload(&w, "t_chainfence");
            let report = w.continue_work(100_000).unwrap();
            assert_eq!(report.end, WorkEnd::Finished);
            assert_eq!(first + report.moves, total, "{job} {part}");
            assert_eq!(saved(&w), saved(&whole), "{job} {part}");
        }
    }
}

/// A campaign of an earlier release has none of the jobs, keeps its save and
/// loads no cut.
#[test]
fn an_earlier_campaign_does_not_change() {
    let old = Wave::of_release("0.209.0");
    let items = [
        gear("hacksaw"),
        gear("oxy_torch"),
        tank("weldtank", 240),
        gear("goggles_welding"),
    ];
    let w = campaign("t_chainfence", old, &items);
    assert!(w.nearby_offers().is_empty());
    let before = saved(&w);
    assert_eq!(saved(&reload(&w, "t_chainfence")), before);
    let mut new = campaign("t_chainfence", Some(Wave::CURRENT), &items);
    assert_eq!(start(&mut new, "hacksaw", 500).1, WorkEnd::Spent);
    let work: Work = new.current_work().unwrap().clone();
    let mut old_world = w.clone();
    assert!(old_world.resume_work(work, 100).is_err());
}

fn with_gun(gun: &str, tools: &[&str]) -> (World<'static>, u64) {
    let mut items = vec![gear(gun)];
    items.extend(tools.iter().map(|id| gear(id)));
    let w = campaign("t_floor", Some(Wave::CURRENT), &items);
    let id = item(&w, gun);
    (w, id)
}

fn saw(w: &mut World<'_>, job: &str, gun: u64) -> u32 {
    let order = offer(w, job, Target::Item(gun)).unwrap().order;
    let report = w.start_work(job, order, 10_000).unwrap();
    assert_eq!(report.end, WorkEnd::Finished);
    report.moves
}

fn size(w: &World<'_>, gun: u64) -> (u64, u64, u16) {
    let parts: Vec<_> = w.gun_mods(gun).map(|(_, k)| k).collect();
    let stats = w.fitted_gun_stats(gun).unwrap();
    let it = w.instance(gun).unwrap();
    let (weight, volume) = w.dimensions(it);
    assert!(parts.iter().all(|&k| data().gun_mod_stats(k).is_some()));
    (weight, volume, stats.gun_dispersion(None))
}

/// Sawing puts BN's part into the gun. Weight and volume are those of BN, to
/// the milliliter, and a second cut is refused. A rifle without the mount
/// `barrel` takes the short barrel too.
#[test]
fn a_saw_shortens_guns_as_bn_does() {
    let (mut w, gun) = with_gun("shotgun_d", &["hacksaw", "saw"]);
    assert_eq!(size(&w, gun), (3_402_000, 2_946, 12));
    assert_eq!(saw(&mut w, "saw_barrel", gun), 247);
    assert_eq!(size(&w, gun), (2_652_000, 2_196, 16));
    assert_eq!(
        refusal(&w, "saw_barrel", Target::Item(gun)),
        "The barrel is already sawn-off."
    );
    saw(&mut w, "saw_stock", gun);
    assert_eq!(size(&w, gun), (1_801_500, 1_223, 21));
    assert_eq!(
        refusal(&w, "saw_stock", Target::Item(gun)),
        "The stock is already sawn-off."
    );
    let w = reload(&w, "t_floor");
    assert_eq!(size(&w, gun), (1_801_500, 1_223, 21));

    let (mut w, gun) = with_gun("rifle_22", &["hacksaw"]);
    assert_eq!(saw(&mut w, "saw_barrel", gun), 187);
    assert_eq!(size(&w, gun), (1_453_000, 1_250, 35));
    assert_eq!(size(&reload(&w, "t_floor"), gun), (1_453_000, 1_250, 35));
}

/// A short barrel cannot be taken off the gun in hand again.
#[test]
fn a_sawn_part_is_permanent() {
    let wielded = StartingItem {
        flags: Default::default(),
        ..gear("shotgun_d")
    };
    let mut w = campaign("t_floor", Some(Wave::CURRENT), &[wielded, gear("hacksaw")]);
    let gun = item(&w, "shotgun_d");
    assert_eq!(w.weapon_instance(), Some(gun));
    saw(&mut w, "saw_barrel", gun);
    let part = w.gun_mods(gun).next().unwrap().0;
    let refused = format!("{:?}", w.gun_mod_cost(part, true).unwrap_err());
    assert!(refused.contains("Permanent"), "{refused}");
}

/// BN takes the gun in hand first. A gun in hand costs nothing, one on the
/// floor at the feet is picked up and stays there in CRT.
#[test]
fn sawing_takes_the_time_of_taking_the_gun() {
    let wielded = StartingItem {
        flags: Default::default(),
        ..gear("shotgun_d")
    };
    let mut w = campaign("t_floor", Some(Wave::CURRENT), &[wielded, gear("hacksaw")]);
    let gun = item(&w, "shotgun_d");
    assert_eq!(saw(&mut w, "saw_barrel", gun), 0);
    for (position, moves) in [(HERE, 227), (Point { x: 2, y: 2 }, 327)] {
        let (mut w, gun) = with_gun("shotgun_d", &["hacksaw"]);
        w.apply(Action::Drop {
            id: gun,
            count: 1,
            position,
        });
        assert_eq!(saw(&mut w, "saw_barrel", gun), moves);
        assert_eq!(w.instance(gun).unwrap().position, Some(position));
    }
    let (mut w, gun) = with_gun("shotgun_d", &["hacksaw"]);
    saw(&mut w, "saw_barrel", gun);
    assert_eq!(size(&reload(&w, "t_floor"), gun), (2_652_000, 2_196, 16));
}

/// BN offers no cut for a type that can never have one, and names why a gun
/// cannot be cut now. A wire saw is too weak for a barrel, and of two equal
/// guns only one changes.
#[test]
fn sawing_follows_bn_refusals() {
    let (w, gun) = with_gun("glock_19", &["hacksaw", "saw"]);
    assert!(offer(&w, "saw_stock", Target::Item(gun)).is_none());
    let (w, gun) = with_gun("ar15", &["saw"]);
    assert!(offer(&w, "saw_stock", Target::Item(gun)).is_none());
    let (w, gun) = with_gun("shotgun_d", &["wire_saw"]);
    assert!(offer(&w, "saw_barrel", Target::Item(gun)).is_none());

    let (mut w, gun) = with_gun("shotgun_d", &["hacksaw", "shotgun_d"]);
    saw(&mut w, "saw_barrel", gun);
    let wanted = kind("shotgun_d");
    let cut = w
        .instances()
        .filter(|it| it.kind == wanted)
        .filter(|it| w.gun_mods(it.id).next().is_some())
        .count();
    assert_eq!(cut, 1);
    assert!(data()
        .configured_gun(kind("sw629"), &[kind("barrel_small")])
        .is_err());
}

/// A BN save with a short barrel on a rifle without that mount loads, with
/// BN's weight. CRT refused the whole save before, and an import into an
/// earlier campaign still does.
#[test]
fn a_bn_save_with_a_sawn_gun_loads() {
    let source = json!({"turn":90062,"player":{"name":"Range","abs_pos":[-20,60,1],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"base_age":25,"stamina":7654,
        "worn":[{"typeid":"jacket_leather"}],
        "weapon":{"typeid":"rifle_22","contents":{"items":[{"typeid":"barrel_small"}]}}}});
    let save = BnSave::parse(&format!("# version 30\n{source}"), data()).unwrap();
    let mut w = World::new(map("t_floor"), HERE).unwrap();
    let mut old = w.clone();
    old.enable_wave(Wave::of_release("0.209.0").unwrap())
        .unwrap();
    old.prepare_gun_mods().unwrap();
    assert!(old.import_bn_save(&save).is_err());
    w.enable_wave(Wave::CURRENT).unwrap();
    w.prepare_gun_mods().unwrap();
    w.import_bn_save(&save).unwrap();
    let gun = item(&w, "rifle_22");
    assert_eq!(w.gun_mods(gun).count(), 1);
    assert_eq!(w.dimensions(w.instance(gun).unwrap()).0, 1_453_000);
}

/// The acetylene lamp takes a charge to light and one each 240 turns after
/// that, and goes out when its tank is empty. The tank goes into the lamp and
/// comes back, and a lit lamp survives a save.
#[test]
fn the_acetylene_lamp_burns_tank_gas() {
    let mut w = campaign(
        "t_floor",
        Some(Wave::CURRENT),
        &[gear("oxylamp"), tank("tinyweldtank", 3)],
    );
    let (lamp, bottle) = (item(&w, "oxylamp"), item(&w, "tinyweldtank"));
    let light = |w: &World<'_>| {
        w.item_uses()
            .into_iter()
            .find(|u| u.item == lamp)
            .unwrap()
            .slot
    };
    let slot = light(&w);
    w.use_item(lamp, slot).unwrap();
    assert!(w.tool_running(lamp));
    assert_eq!(w.running_charges(lamp), Some(2));
    let wait = |w: &mut World<'_>, turns: u32| {
        for _ in 0..turns {
            w.apply(Action::Wait);
        }
    };
    wait(&mut w, 241);
    assert_eq!(w.running_charges(lamp), Some(1));
    let mut w = reload(&w, "t_floor");
    assert_eq!(w.running_charges(lamp), Some(1));
    wait(&mut w, 240);
    assert!(!w.tool_running(lamp));
    assert_eq!(w.instance(lamp).unwrap().kind, kind("oxylamp"));
    assert_eq!(gas(&w, bottle), 0);
    assert!(w.instance(bottle).is_some());

    let old = campaign(
        "t_floor",
        Wave::of_release("0.209.0"),
        &[gear("oxylamp"), tank("tinyweldtank", 3)],
    );
    let lamp = item(&old, "oxylamp");
    let uses = old.item_uses();
    assert!(uses.iter().all(|u| u.item != lamp || u.denial.is_some()));
}

fn ran_out() -> crt_core::work::Words {
    crt_core::work::Words {
        ko: "도구의 충전량이 바닥났습니다.".into(),
        en: "The tool ran out of charges.".into(),
    }
}

/// The tank inside the only imported tool of this type.
fn tank_of(w: &World<'_>, tool: &str) -> u64 {
    let tank = w.nested(item(w, tool)).next().expect("a tank inside");
    assert_eq!(w.item_id(tank.kind), "tinyweldtank");
    tank.id
}

/// BN keeps the tank inside the torch or the lamp, and so does the import,
/// with the same gas. A lit lamp of a BN save must not stop the import.
#[test]
fn a_bn_save_keeps_the_gas_of_a_tool() {
    let tank = json!({"typeid":"tinyweldtank",
        "contents":{"items":[{"typeid":"oxyacetylene","charges":60}]}});
    for (tool, active) in [
        ("oxy_torch", false),
        ("oxylamp", false),
        ("oxylamp_on", true),
    ] {
        let source = json!({"turn":90062,"player":{"name":"Welder","abs_pos":[-20,60,1],
            "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"base_age":25,"stamina":7654,
            "worn":[{"typeid":"backpack"}],
            "inv":[{"typeid":tool,"active":active,"contents":{"items":[tank]}}]}});
        let save = BnSave::parse(&format!("# version 30\n{source}"), data()).unwrap();
        let mut w = World::new(map("t_floor"), HERE).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.prepare_gun_mods().unwrap();
        w.import_bn_save(&save).unwrap();
        let bottle = tank_of(&w, tool);
        assert_eq!(gas(&w, bottle), 60, "{tool}");
        let id = item(&w, tool);
        match tool {
            "oxylamp" => {
                let uses = w.item_uses();
                let slot = uses.into_iter().find(|u| u.item == id).unwrap().slot;
                w.use_item(id, slot).unwrap();
                assert!(w.tool_running(id));
                assert_eq!(w.running_charges(id), Some(59));
                for _ in 0..241 {
                    w.apply(Action::Wait);
                }
                assert_eq!(w.running_charges(id), Some(58));
            }
            // CRT imports a lit lamp dark, with the tank inside it.
            "oxylamp_on" => assert!(!w.tool_running(id)),
            _ => {}
        }
    }
}

/// The torch of a BN save cuts a fence with the tank inside it.
#[test]
fn an_imported_torch_cuts_with_its_tank() {
    let tank = json!({"typeid":"tinyweldtank",
        "contents":{"items":[{"typeid":"oxyacetylene","charges":60}]}});
    let source = json!({"turn":90062,"player":{"name":"Welder","abs_pos":[-20,60,1],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"base_age":25,"stamina":7654,
        "worn":[{"typeid":"backpack"},{"typeid":"goggles_welding"}],
        "inv":[{"typeid":"oxy_torch","contents":{"items":[tank]}}]}});
    let save = BnSave::parse(&format!("# version 30\n{source}"), data()).unwrap();
    let mut w = World::new(map("t_chainfence"), HERE).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.prepare_gun_mods().unwrap();
    w.import_bn_save(&save).unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    let at = w.player().neighbor(Direction::East).unwrap();
    assert_eq!(at, AT);
    let bottle = tank_of(&w, "oxy_torch");
    assert_eq!(start(&mut w, "cutting_torch", 10_000).1, WorkEnd::Finished);
    assert_eq!(gas(&w, bottle), 42);
}

/// A survivor with the implant `bio_tools` switched on beside fence posts.
fn implanted(power: u64) -> World<'static> {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    let data = DATA.get_or_init(|| {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let mut data = Catalog::load_for_mission(&path).unwrap();
        data.enable_implant_rules();
        data
    });
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":["......","...X..","......"],
        "fill_ter":"t_floor",
        "terrain":{"X":"t_chainfence_posts"},
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), HERE).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.prepare_gun_mods().unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_surgery(&["bio_power_storage_mkII", "bio_tools"], power, 20)
        .unwrap();
    w.set_bionic("bio_tools", true).unwrap();
    w
}

/// The hacksaw of the implant `bio_tools` takes 1 kJ each second of the work,
/// as BN's toolset does, and does not work without power. Sawing a gun asks
/// for power and takes none.
#[test]
fn the_implant_saw_runs_on_bionic_power() {
    let mut w = implanted(200_000);
    let before = w.bionic_power_j();
    assert_eq!(start(&mut w, "hacksaw", 100_000).1, WorkEnd::Finished);
    // 120 seconds at 105 moves a second are 114 turns, the last one free.
    assert_eq!(before - w.bionic_power_j(), 113_000);

    let mut w = implanted(50_000);
    assert_eq!(
        start(&mut w, "hacksaw", 100_000).1,
        WorkEnd::Stopped(ran_out())
    );
    assert!(w.bionic_power_j() < 1_000);
    assert!(refusal(&w, "hacksaw", Target::Square(AT)).starts_with("Not enough"));

    let data = w.map().catalog();
    let gun = data.item_kind("shotgun_d").unwrap();
    w.place_item(Point { x: 2, y: 2 }, gun, 1).unwrap();
    let gun = w.instances().find(|it| it.kind == gun).unwrap().id;
    assert!(refusal(&w, "saw_barrel", Target::Item(gun)).starts_with("Not enough"));
}

/// The sounds that the world remembers at `volume`, by the time of each.
fn noises(w: &World<'_>, volume: u64) -> Vec<u64> {
    let state = saved(w);
    let zones = state["senses"]["zones"].as_object().unwrap().clone();
    zones
        .values()
        .flat_map(|zone| zone["sounds"].as_array().cloned().unwrap_or_default())
        .filter(|sound| sound["volume"] == volume)
        .filter_map(|sound| sound["at"].as_u64())
        .collect()
}

/// A saw with charges takes them by the second and makes its noise once a
/// minute, not for each 100 moves of work: a forge takes 4 a second, so the
/// 114 seconds of this cut are 113 uses. A torch is heard every other second.
#[test]
fn a_saw_counts_seconds_not_moves_of_work() {
    let battery = StartingItem {
        charges: Some(1_000),
        ..gear("heavy_battery_cell")
    };
    let mut w = campaign(
        "t_chainfence_posts",
        Some(Wave::CURRENT),
        &[gear("forge"), battery],
    );
    let cell = item(&w, "heavy_battery_cell");
    let level = |w: &World<'_>| w.battery(cell).unwrap().charges;
    let before = level(&w);
    let mut heard = std::collections::BTreeSet::new();
    let mut end = start(&mut w, "hacksaw", 100).1;
    while end == WorkEnd::Spent {
        heard.extend(noises(&w, 80));
        end = w.continue_work(100).unwrap().end;
    }
    heard.extend(noises(&w, 80));
    assert_eq!(end, WorkEnd::Finished);
    assert_eq!(before - level(&w), 113 * 4);
    assert_eq!(heard.len(), 2, "{heard:?}");

    let mut w = campaign(
        "t_chainfence",
        Some(Wave::CURRENT),
        &[
            gear("oxy_torch"),
            gear("goggles_welding"),
            tank("weldtank", 240),
        ],
    );
    assert_eq!(start(&mut w, "cutting_torch", 200).1, WorkEnd::Spent);
    assert_eq!(noises(&w, 65).len(), 1);
}

/// A saved cut that play cannot write is refused: a cut without any work
/// would end at once, without gas.
#[test]
fn an_edited_cut_is_refused() {
    let mut w = campaign(
        "t_chainfence",
        Some(Wave::CURRENT),
        &[
            gear("oxy_torch"),
            gear("goggles_welding"),
            tank("weldtank", 240),
        ],
    );
    assert_eq!(start(&mut w, "cutting_torch", 400).1, WorkEnd::Spent);
    let work = w.current_work().unwrap().clone();
    assert!(work.notes.is_u64());
    let mut empty = work.clone();
    (empty.total, empty.worked) = (0, 0);
    let mut elsewhere = work.clone();
    elsewhere.order.target = Target::Here;
    let mut noted = work.clone();
    noted.notes = json!("x");
    for bad in [empty, elsewhere, noted] {
        assert!(w.clone().resume_work(bad, 100).is_err());
    }
    assert!(w.clone().resume_work(work, 100).is_ok());
}

/// A finished torch cut lights goods on the square that can burn, on one side
/// of BN's coin, with a fire that is 10 minutes old. A square with goods that
/// do not burn never catches fire. The waits before the cut change its dice,
/// and both squares see the same dice.
#[test]
fn a_torch_cut_lights_goods_that_burn() {
    let cut = |goods: &str, waits: u32| {
        let mut w = campaign(
            "f_rack",
            Some(Wave::CURRENT),
            &[
                gear("oxy_torch"),
                gear("goggles_welding"),
                tank("weldtank", 240),
            ],
        );
        w.enable_environment(Calendar::default(), 7).unwrap();
        w.place_item(AT, kind(goods), 1).unwrap();
        for _ in 0..waits {
            w.apply(Action::Wait);
        }
        assert_eq!(start(&mut w, "cutting_torch", 10_000).1, WorkEnd::Finished);
        let fire = w.field_at(AT, FieldKind::Fire);
        (fire, w.signed_field_age_at(AT, FieldKind::Fire))
    };
    let mut lit = std::collections::BTreeSet::new();
    for waits in 0..12 {
        let (fire, age) = cut("paper", waits);
        if fire > 0 {
            assert_eq!((fire, age), (1, Some(600)), "{waits}");
        }
        lit.insert(fire);
        assert_eq!(cut("steel_chunk", waits).0, 0, "{waits}");
    }
    assert_eq!(lit.into_iter().collect::<Vec<_>>(), [0, 1]);
}

/// A slow worker spends two seconds of work in some turns. A saw that cannot
/// pay both does not work at all, so that no command gives work for nothing.
/// Pain, written into a save, slows the survivor to 73 moves of work a second:
/// the third turn covers two seconds, and a forge takes 4 for each.
#[test]
fn a_slow_saw_does_not_work_without_charges() {
    let battery = StartingItem {
        charges: Some(12),
        ..gear("heavy_battery_cell")
    };
    let w = campaign(
        "t_chainfence_posts",
        Some(Wave::CURRENT),
        &[gear("forge"), battery],
    );
    let cell = item(&w, "heavy_battery_cell");
    let mut state = saved(&w);
    state["injuries"]["pain"] = json!(200);
    let mut next = reload(&w, "t_chainfence_posts");
    next.restore_snapshot(&serde_json::from_value(state).unwrap(), |_| {
        anyhow::bail!("one zone")
    })
    .unwrap();
    let mut w = next;
    assert_eq!(w.speed(), 70);
    let mut end = start(&mut w, "hacksaw", 100).1;
    for _ in 0..3 {
        if end == WorkEnd::Spent {
            end = w.continue_work(100).unwrap().end;
        }
    }
    assert_eq!(end, WorkEnd::Stopped(ran_out()));
    for _ in 0..3 {
        let again = w.continue_work(100).unwrap();
        assert_eq!((again.moves, again.end), (0, WorkEnd::Stopped(ran_out())));
    }
    assert_eq!(w.current_work().map(|work| work.worked), Some(200));
    assert_eq!(w.battery(cell).unwrap().charges, 4);
}
