//! Movement modes, physical obstacles and interruptible working time.
use crt_core::{
    crafting::RecipeCatalog,
    Action, Calendar, Catalog,
    Direction::{East, West},
    FieldKind, MapSpec, Outcome, Point, Posture, Survivor, World,
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path, sync::OnceLock};

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}
fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(||Catalog::from_json(&json!([
        {"type":"terrain","id":"t_dirt","name":"path","move_cost":2,"symbol":".","flags":["FLAT","TRANSPARENT"]},
        {"type":"terrain","id":"t_water_dp","copy-from":"t_dirt","move_cost":8,"flags":["TRANSPARENT","DEEP_WATER","SWIMMABLE"]},
        {"type":"terrain","id":"t_chainfence","copy-from":"t_dirt","move_cost":0,"flags":["THIN_OBSTACLE","CLIMBABLE","TRANSPARENT"]},
        {"type":"terrain","id":"t_wall","copy-from":"t_dirt","move_cost":0,"flags":["WALL"]},
        {"type":"terrain","id":"door","copy-from":"t_dirt","move_cost":0,"open":"open"},
        {"type":"terrain","id":"open","copy-from":"t_dirt","close":"door"},
        {"type":"furniture","id":"f_barricade_road","name":"barrier","symbol":"#","flags":["CLIMB_SIMPLE","CLIMBABLE","TRANSPARENT"],"move_cost_mod":-1,"required_str":5},
        {"type":"GENERIC","id":"heavy","name":"weight","weight":"12 kg","volume":"50 ml"},
        {"type":"GENERIC","id":"wood","name":"plank","weight":"3 g","volume":"5 ml"},
        {"type":"GENERIC","id":"product","name":"output","weight":"6 g","volume":"5 ml"},
        {"type":"construction","id":"block","post_terrain":"t_wall","time":"1m","pre_special":"check_empty","components":[[["wood",1]]]},
        {"type":"MONSTER","id":"watch","hp":20,"speed":100,"aggression":100,"melee_dice":1,"melee_dice_sides":1,"flags":["SEES"],"vision_day":8,"vision_night":8}
    ]).to_string()).unwrap())
}
fn game<'a>(d: &'a Catalog, row: &str, skill: u8) -> World<'a> {
    let spec:MapSpec=serde_json::from_value(json!({"rows":[row],"fill_ter":"t_dirt","terrain":{"~":"t_water_dp","f":"t_chainfence","#":"t_wall"},"furniture":{"B":"f_barricade_road"}})).unwrap();
    let mut w = World::new(spec.build(d).unwrap(), p(0)).unwrap();
    w.set_survivor(Survivor::new(d)).unwrap();
    let calendar = Calendar::new(0, 12, 14).unwrap();
    w.enable_senses(calendar).unwrap();
    w.enable_settlement(calendar).unwrap();
    w.enable_mobility(skill).unwrap();
    w
}
fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn reload(w: &World<'_>, row: &str) -> World<'static> {
    let mut other = game(data(), row, 0);
    other
        .restore_snapshot(
            &serde_json::from_value(save(w)).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(save(&other), save(w));
    other
}

/// A closed door takes a bump before the step. Follow the route to the
/// western map edge on land and in water and compare the preview clock.
#[test]
fn an_opening_bump_does_not_advance_the_preview_position() {
    for (row, moves) in [("..+.", 400), ("~.+.", 660)] {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [row], "fill_ter": "t_dirt", "terrain": {"+":"door", "~":"t_water_dp"}
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), p(3)).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_mobility(0).unwrap();
        let path = w.walking_route(p(0)).unwrap();
        assert_eq!(path.steps, [West; 4]);
        assert_eq!(path.moves, moves);
        for direction in path.steps {
            w.apply(Action::Step(direction));
        }
        assert_eq!(w.elapsed_moves(), path.moves);
        assert_eq!(w.player(), p(0));
    }
}

/// Occupied landing squares cannot accept a vaulted player, furniture
/// or a retreating mover. A blocked command leaves both actors in place.
#[test]
fn no_crossing_or_furniture_move_can_displace_a_resident() {
    let residents = crt_core::community::CommunityCatalog::from_json(
        &json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":0,"respects_u":0},
            {"type":"npc_class","id":"helper","name":"helper"},
            {"type":"npc","id":"friend","class":"helper","faction":"camp"}
        ])
        .to_string(),
    )
    .unwrap();
    for row in [".B.", ".f."] {
        let mut w = game(data(), row, 0);
        w.enable_community(&residents).unwrap();
        w.spawn_npc("friend", p(2)).unwrap();
        let before = save(&w);
        assert!(w.climb(East).is_err());
        assert!(w.vault(East).is_err());
        assert!(w.push_furniture(East).is_err());
        assert_eq!(save(&w), before);
    }
    let mut w = game(data(), "..B", 0);
    w.enable_community(&residents).unwrap();
    w.spawn_npc("friend", p(1)).unwrap();
    assert_eq!(w.apply(Action::Step(East)), Outcome::Moved);
    let before = save(&w);
    assert!(w.pull_furniture(East).is_err());
    assert_eq!(save(&w), before);
    let mut w = game(data(), ".~.", 0);
    w.enable_community(&residents).unwrap();
    w.spawn_npc("friend", p(2)).unwrap();
    w.apply(Action::Step(East));
    assert_eq!(w.apply(Action::Step(East)), Outcome::Blocked);
    assert_eq!(w.npc(1).unwrap().position, p(2));
    assert_eq!(w.player(), p(1));
}

/// Low stances cost two or five movement units per normal unit. Check the
/// walking preview, noise and visual pursuit using real player steps.
#[test]
fn posture_controls_speed_and_detection() {
    for (pose, cost, sound) in [
        (Posture::Standing, 100, 60),
        (Posture::Crouching, 200, 50),
        (Posture::Prone, 500, 40),
    ] {
        let mut w = game(data(), "..........", 0);
        w.set_posture(pose).unwrap();
        assert_eq!(w.walking_route(p(2)).unwrap().moves, 2 * cost);
        w.spawn_monster(p(8), "watch").unwrap();
        assert_eq!(w.apply(Action::Step(East)), Outcome::Moved);
        assert_eq!(w.elapsed_moves(), cost);
        assert_eq!(w.monsters()[0].position == p(8), pose != Posture::Standing);
        if cost < 300 {
            assert_eq!(w.sound_at(p(1)), sound);
        }
        assert_eq!(w.apply(Action::ToggleRun), Outcome::Running);
        assert_eq!(w.posture(), Posture::Standing);
    }
    let mut w = game(data(), "....", 0);
    w.set_posture(Posture::Prone).unwrap();
    assert_eq!(reload(&w, "....").posture(), Posture::Prone);
}

/// One BN chain-link fence needs a dexterity-assisted climb and a road
/// barricade permits a vault. The fenced-off square never becomes walkable.
#[test]
fn cross_bn_fence_and_barricade() {
    let data =
        Catalog::load_for_mission(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .unwrap();
    let mut w = game(&data, ".f.B.~.", 0);
    assert_eq!(w.apply(Action::Step(East)), Outcome::Blocked);
    assert!(w.vault(East).is_err());
    w.climb(East).unwrap();
    assert_eq!((w.player(), w.elapsed_moves()), (p(2), 420));
    w.vault(East).unwrap();
    assert_eq!((w.player(), w.elapsed_moves()), (p(4), 720));
    assert_eq!(w.apply(Action::Step(East)), Outcome::Moved);
    assert!(w.swimming());
    assert_eq!(w.map().at(p(1)).unwrap().move_cost(), None);
    assert_eq!(w.oxygen(), None);
}

/// Every failed crossing must leave position, action clock and RNG alone.
#[test]
fn a_climb_requires_a_vacant_landing_and_mobile_survivor() {
    for row in [".f#", ".f", ".#.", "..."] {
        let mut w = game(data(), row, 0);
        let before = save(&w);
        assert!(w.climb(East).is_err());
        assert_eq!(before, save(&w));
    }
    let mut w = game(data(), ".f.", 0);
    w.set_posture(Posture::Prone).unwrap();
    assert!(w.climb(East).is_err());
    w.set_posture(Posture::Standing).unwrap();
    w.spawn_monster(p(2), "watch").unwrap();
    assert!(w.climb(East).is_err());
    assert_eq!(w.elapsed_moves(), 0);
}

/// Skill reduces swim cost. A heavy load makes a novice sink. Saving a
/// fractional second does not reset the oxygen clock or grant a free breath.
#[test]
fn swimming_depends_on_load_and_oxygen_survives_a_save() {
    let mut w = game(data(), ".~.", 0);
    assert_eq!(w.swim_cost(), Some(360));
    assert_eq!(game(data(), ".~.", 2).swim_cost(), Some(260));
    w.give_starting_item(data().item_kind("heavy").unwrap())
        .unwrap();
    assert_eq!(w.swim_cost(), Some(560));
    assert_eq!(w.walking_route(p(1)).unwrap().moves, 560);
    w.apply(Action::Step(East));
    assert_eq!(w.oxygen(), Some(41));
    assert!(w.surface().is_err());
    let mut loaded = reload(&w, ".~.");
    loaded.advance_time(40).unwrap();
    assert_eq!(loaded.oxygen(), Some(40));
    w.apply(Action::Step(East));
    assert_eq!(w.oxygen(), None);
    loaded.advance_time(100_000).unwrap();
    assert_eq!(loaded.hp(), 0);
    assert_eq!(loaded.elapsed_moves(), 6600);
}

/// What: drowning records `EnvironmentalHarm::Drowning` once oxygen runs out.
/// Why: without a cause, the log reports drowning damage as generic `피격` /
/// `You` instead of drowning. How: sink in deep water with `environment`
/// enabled until drowning damage occurs.
#[test]
fn drowning_records_environmental_harm_drowning() {
    let mut w = game(data(), ".~.", 0);
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
        .unwrap();
    w.give_starting_item(data().item_kind("heavy").unwrap())
        .unwrap();
    w.apply(Action::Step(East));
    w.advance_time(5_000).unwrap();
    assert!(w.damage_taken() > 0);
    assert_eq!(
        w.environmental_harm(),
        Some(crt_core::EnvironmentalHarm::Drowning)
    );
}

/// The same physical object moves ahead during a push and onto the vacated
/// square during a pull. A wall or loose contents block before any spending.
#[test]
fn pushing_and_pulling_move_the_player_and_furniture_together() {
    let mut w = game(data(), ".B.#", 0);
    w.push_furniture(East).unwrap();
    assert_eq!(w.player(), p(1));
    assert_eq!(
        w.map().at(p(2)).unwrap().furniture.unwrap().id,
        "f_barricade_road"
    );
    let before = save(&w);
    assert!(w.push_furniture(East).is_err());
    assert_eq!(before, save(&w));
    let mut loaded = reload(&w, ".B.#");
    loaded.pull_furniture(East).unwrap();
    assert_eq!(loaded.player(), p(0));
    assert!(loaded.map().at(p(2)).unwrap().furniture.is_none());
    loaded.place_single_by_id(p(2), "wood").unwrap();
    assert!(loaded.push_furniture(East).is_err());
    assert!(loaded.pull_furniture(East).is_err());
}

/// Completing a saved construction uses the original object once. Changing
/// sites, losing an ingredient or lying about progress cannot finish the job.
#[test]
fn building_resumes_where_it_was_paused() {
    let mut w = game(data(), "....", 0);
    let recipes = RecipeCatalog::default();
    let skills = BTreeMap::new();
    let wood = w
        .give_starting_item(data().item_kind("wood").unwrap())
        .unwrap();
    let partial = w
        .construct_for(p(1), "block", &skills, &recipes, 333)
        .unwrap();
    assert_eq!(partial.moves, 333);
    assert!(!partial.completed && partial.consumed.components.is_empty());
    assert!(w.instance(wood).is_some());
    let mut resumed = reload(&w, "....");
    assert_eq!(
        resumed
            .construction_preview(p(1), "block", &skills, &recipes)
            .unwrap()
            .moves,
        5667
    );
    resumed.apply(Action::Step(East));
    assert!(resumed.construct(p(2), "block", &skills, &recipes).is_err());
    resumed.apply(Action::Step(West));
    let report = resumed.construct(p(1), "block", &skills, &recipes).unwrap();
    assert!(report.completed);
    assert_eq!(report.moves, 5667);
    assert!(resumed.current_build().is_none() && resumed.instance(wood).is_none());
    assert_eq!(resumed.map().at(p(1)).unwrap().terrain.id, "t_wall");
    let mut broken = save(&w);
    broken["mobility"]["job"]["worked"] = json!(5500);
    let mut copy = game(data(), "....", 0);
    assert!(copy
        .restore_snapshot(&serde_json::from_value(broken).unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(w.cancel_build().unwrap().worked, 333);
    assert!(w.instance(wood).is_some());
}

/// Fire interrupts at the first damaging turn. Both a recipe and an ordinary
/// construction hold onto unspent components until the job actually finishes.
#[test]
fn nonfatal_damage_interrupts_work() {
    let recipes = RecipeCatalog::from_json(
        r#"{"type":"recipe","result":"product","time":"1m","components":[[["wood",1]]]}"#,
    )
    .unwrap();
    let mut w = game(data(), "...", 0);
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 2)
        .unwrap();
    let wood = w
        .give_starting_item(data().item_kind("wood").unwrap())
        .unwrap();
    w.add_field(p(0), FieldKind::Fire, 1).unwrap();
    let mut other = w.clone();
    let report = w
        .construct(p(1), "block", &BTreeMap::new(), &recipes)
        .unwrap();
    assert!(!report.completed);
    assert_eq!(w.current_build().unwrap().worked, 100);
    assert!(w.instance(wood).is_some());
    let craft = other.craft(&recipes, "product", 1).unwrap();
    assert!(!craft.completed);
    assert_eq!(other.current_craft().unwrap().worked, 100);
    assert!(other.instance(wood).is_some());
}

/// Resuming a recipe through the ordinary completion command must not
/// charge its earlier work twice or produce a second copy of the product.
#[test]
fn completing_a_craft_only_spends_remaining_moves() {
    let recipes = RecipeCatalog::from_json(
        r#"{"type":"recipe","result":"product","time":"1m","components":[[["wood",1]]]}"#,
    )
    .unwrap();
    let mut w = game(data(), "...", 0);
    w.give_starting_item(data().item_kind("wood").unwrap())
        .unwrap();
    w.craft_for(&recipes, "product", 1, 201).unwrap();
    let mut loaded = reload(&w, "...");
    let report = loaded.craft(&recipes, "product", 1).unwrap();
    assert_eq!(report.moves, 5799);
    assert!(report.completed);
    assert_eq!(report.produced.len(), 1);
    assert_eq!(loaded.elapsed_moves(), 6000);
    assert!(loaded.current_craft().is_none());
}

/// Both activities can be paused against the same piece of wood. Spending
/// it on a wall must block the other job until a new piece really exists.
#[test]
fn competing_projects_cannot_spend_one_component_twice() {
    let recipes = RecipeCatalog::from_json(
        r#"{"type":"recipe","result":"product","time":"1m","components":[[["wood",1]]]}"#,
    )
    .unwrap();
    let skills = BTreeMap::new();
    let mut w = game(data(), "....", 0);
    let wood = data().item_kind("wood").unwrap();
    let original = w.give_starting_item(wood).unwrap();
    assert_eq!(w.apply(Action::Step(East)), Outcome::Moved);
    w.craft_for(&recipes, "product", 1, 777).unwrap();
    w.construct_for(p(2), "block", &skills, &recipes, 137)
        .unwrap();
    let mut w = reload(&w, "....");
    let done = w.construct(p(2), "block", &skills, &recipes).unwrap();
    assert!(done.completed);
    assert_eq!(done.consumed.components.len(), 1);
    assert_eq!(done.consumed.components[0].id, original);
    let mut w = reload(&w, "....");
    let before = save(&w);
    assert!(w.craft(&recipes, "product", 1).is_err());
    assert_eq!(save(&w), before);
    let extra = w.place_single_by_id(p(0), "wood").unwrap();
    assert_ne!(original, extra);
    let done = w.craft(&recipes, "product", 1).unwrap();
    assert_eq!(done.consumption.components.len(), 1);
    assert_eq!(done.consumption.components[0].id, extra);
    assert_eq!(done.produced.len(), 1);
    assert_eq!(done.moves, 5_223);
    assert_eq!(w.elapsed_moves(), 12_100);
    assert!(w.current_craft().is_none());
    assert!(w.current_build().is_none());
}

/// Switching zones at identical coordinates cannot move a construction
/// site. A failed attempt abroad must leave its original progress intact.
#[test]
fn return_to_the_same_zone_before_finishing_a_build() {
    let mut w = game(data(), "...", 0);
    let other = game(data(), "...", 0);
    let skills = BTreeMap::new();
    let recipes = RecipeCatalog::default();
    let wood = w
        .give_starting_item(data().item_kind("wood").unwrap())
        .unwrap();
    w.construct_for(p(1), "block", &skills, &recipes, 200)
        .unwrap();
    w.enter_zone("outside", Some(other)).unwrap();
    let snapshot = w.snapshot().unwrap();
    let mut w = game(data(), "...", 0);
    w.restore_snapshot(&snapshot, |id| {
        assert_eq!(id, "outside");
        Ok(game(data(), "...", 0))
    })
    .unwrap();
    let before = save(&w);
    assert!(w.construct(p(1), "block", &skills, &recipes).is_err());
    assert_eq!(save(&w), before);
    assert!(w.instance(wood).is_some());
    w.enter_zone("valley", None).unwrap();
    let report = w.construct(p(1), "block", &skills, &recipes).unwrap();
    assert!(report.completed);
    assert_eq!(report.moves, 5_800);
    assert_eq!(
        w.zone_map("outside").unwrap().at(p(1)).unwrap().terrain.id,
        "t_dirt"
    );
}

/// A loaded survivor can reach dry ground through a distant door.
/// Block that alternative and the short swim must still be available.
#[test]
fn a_sinking_swimmer_prefers_a_dry_detour_but_can_still_cross() {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":[".~.",".#.",".#.",".#.",".#.",".+."],
        "fill_ter":"t_dirt",
        "terrain":{"~":"t_water_dp","#":"t_wall","+":"door"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), p(0)).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_mobility(0).unwrap();
    w.enable_environment(Calendar::default(), 42).unwrap();
    w.give_starting_item(data().item_kind("heavy").unwrap())
        .unwrap();
    assert_eq!(w.swim_cost(), Some(560));
    // A pre-regional save continues to use its original route.
    assert_eq!(w.walking_route(p(2)).unwrap().steps, [East, East]);
    w.enable_thermoregulation().unwrap();
    let before = save(&w);
    let dry = w.walking_route(p(2)).unwrap();
    assert_eq!(w.walking_route(p(1)).unwrap().steps, [East]);
    let door = Point { x: 1, y: 5 };
    let wet = w.walking_route_avoiding(p(2), Some(door)).unwrap();
    assert_eq!(wet.steps, [East, East]);
    assert_eq!(save(&w), before);
    let mut crossing = w.clone();
    for d in wet.steps {
        crossing.apply(Action::Step(d));
    }
    assert_eq!(crossing.elapsed_moves(), wet.moves);
    assert_eq!(crossing.player(), p(2));
    let mut opened = false;
    for step in dry.steps {
        opened |= w.apply(Action::Step(step)) == Outcome::Opened;
        assert!(!w.swimming());
    }
    assert!(opened);
    assert_eq!(w.player(), p(2));
    assert_eq!(w.elapsed_moves(), dry.moves);
}
