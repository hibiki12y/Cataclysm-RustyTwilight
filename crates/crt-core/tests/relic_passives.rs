//! The passive numbers of relics: BN sums the active effects of everything
//! that the survivor carries, wears and wields.

use std::path::Path;
use std::sync::OnceLock;

use crt_core::{
    Action::{Drop, Pickup, Step, ToggleInstance},
    Catalog,
    Direction::East,
    MapSpec, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};

fn checkout() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_for_mission(&root).unwrap()
    })
}

fn catalog(records: Value) -> Catalog {
    let mut all = vec![
        json!({"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,
        "flags":"TRANSPARENT"}),
    ];
    all.extend(records.as_array().unwrap().iter().cloned());
    Catalog::from_json(&serde_json::to_string(&all).unwrap()).unwrap()
}

/// A survivor next to one of each of `items`, without having picked them up.
fn beside<'a>(data: &'a Catalog, wave: Option<Wave>, items: &[&str]) -> World<'a> {
    let floor = if data.terrain("t_floor").is_some() {
        "t_floor"
    } else {
        "floor"
    };
    let map: MapSpec = serde_json::from_value(json!({"rows":["....."],"fill_ter":floor,
            "terrain":{".":floor}}))
    .unwrap();
    let map = map.build(data).unwrap();
    let mut w = World::new(map, Point { x: 0, y: 0 }).unwrap();
    w.seed_combat(42);
    w.set_survivor(Survivor::new(data)).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    for id in items {
        let kind = data.item_kind(id).unwrap_or_else(|| panic!("{id}"));
        w.place_item(Point { x: 1, y: 0 }, kind, 1).unwrap();
    }
    w
}

fn id_of(w: &World<'_>, kind: &str) -> u64 {
    let mut all = w.instances();
    all.find(|it| w.item_id(it.kind) == kind).unwrap().id
}

fn take(w: &mut World<'_>) {
    w.apply(Step(East));
    let lying: Vec<_> = w.instances().filter(|it| it.position.is_some()).collect();
    for item in lying {
        w.apply(Pickup(item.id));
    }
    assert!(w.instances().all(|it| it.position.is_none()));
}

/// Checks the BN goggles of data/json: PERCEPTION +5 only once they are worn.
/// Why: a WORN effect of a real item. CRT cannot wear the powered suits yet,
/// which are TOOL_ARMOR. How: perception while carried, worn and taken off.
#[test]
fn a_bn_item_gives_its_number_only_while_worn() {
    let data = checkout();
    let mut w = beside(data, Some(Wave::CURRENT), &["test_enchanted_hawkeye"]);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    take(&mut w);
    let goggles = id_of(&w, "test_enchanted_hawkeye");
    let carried = w.perception();
    let outcome = w.apply(ToggleInstance(goggles));
    assert!(w.instances().any(|it| it.equipped), "{outcome:?}");
    assert_eq!(w.perception(), carried + 5);
    w.apply(ToggleInstance(goggles));
    assert_eq!(w.perception(), carried);
}

/// Checks: ACTIVE holds only for the powered form of a tool, the one with
/// `revert_to`. Why: CRT keeps the state of a tool in its type. How: the
/// same worn clothes in both forms.
#[test]
fn an_active_effect_needs_the_powered_form() {
    let relic = json!({"passive_effects":[{"conditions":["WORN","ACTIVE"],
        "values":[{"value":"SPEED","add":25}]}]});
    let data = catalog(json!([
        {"type":"ARMOR","id":"suit","covers":["torso"],"material_thickness":1,"coverage":100,"relic_data":relic},
        {"type":"ARMOR","id":"suit_on","covers":["torso"],"material_thickness":1,"coverage":100,"revert_to":"suit",
            "relic_data":relic},
    ]));
    for (id, speed) in [("suit", 100), ("suit_on", 125)] {
        let mut w = beside(&data, Some(Wave::CURRENT), &[id]);
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        take(&mut w);
        assert_eq!(w.speed(), 100, "{id} carried");
        let outcome = w.apply(ToggleInstance(id_of(&w, id)));
        assert_eq!(w.speed(), speed, "{id} worn {outcome:?}");
    }
}

/// Checks: copies stack, the held, worn and wielded conditions each need
/// their place, and dropping the item ends the bonus. Why: BN sums every
/// active effect of every carried item. How: speed with three charms.
#[test]
fn held_worn_and_wielded_effects_need_their_place() {
    let speed = |value: i32| json!({"values":[{"value":"SPEED","add":value}]});
    let relic = |id: &str, kind: &str, has: &str, value| {
        let mut effect = speed(value);
        effect["has"] = json!(has);
        json!({"type":kind,"id":id,"covers":["torso"],"material_thickness":1,"coverage":100,"bashing":5,"weight":"1 kg","volume":"250 ml",
            "relic_data":{"passive_effects":[effect]}})
    };
    let data = catalog(json!([
        relic("stone", "GENERIC", "HELD", 1),
        relic("cloak", "ARMOR", "WORN", 10),
        relic("rod", "GENERIC", "WIELD", 100),
    ]));
    let mut w = beside(
        &data,
        Some(Wave::CURRENT),
        &["stone", "stone", "cloak", "rod"],
    );
    assert_eq!(w.speed(), 100);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    take(&mut w);
    let stones = 2;
    let held = w.speed();
    // A rod picked up into free hands is already wielded.
    let wielded = |w: &World<'_>| w.weapon_instance() == Some(id_of(w, "rod"));
    assert_eq!(held, 100 + stones + if wielded(&w) { 100 } else { 0 });
    if !wielded(&w) {
        w.apply(ToggleInstance(id_of(&w, "rod")));
    }
    assert_eq!(w.speed(), 202);
    let outcome = w.apply(ToggleInstance(id_of(&w, "cloak")));
    assert_eq!(w.speed(), 212, "{outcome:?}");
    let cloak = id_of(&w, "cloak");
    w.apply(ToggleInstance(cloak));
    assert_eq!(w.speed(), 202);
    let outcome = w.apply(Drop {
        id: id_of(&w, "stone"),
        count: 1,
        position: Point { x: 1, y: 0 },
    });
    assert_eq!(w.speed(), 201, "{outcome:?}");
}

/// Checks: a game of the release before and a game without wave rules keep
/// their speed and report nothing. Why: released games replay unchanged.
/// How: the same charm under three sets of rules.
#[test]
fn an_earlier_game_does_not_change() {
    let data = catalog(
        json!([{"type":"GENERIC","id":"charm","relic_data":{"passive_effects":[
        {"values":[{"value":"SPEED","add":30},{"value":"NOISE","add":-1}]}]}}]),
    );
    let earlier = Wave::of_release("0.209.0");
    assert!(earlier.is_some());
    for (wave, expected, note) in [
        (None, 100, vec![]),
        (earlier, 100, vec![]),
        (Some(Wave::CURRENT), 130, vec!["NOISE"]),
    ] {
        let mut w = beside(&data, wave, &["charm"]);
        take(&mut w);
        assert_eq!(w.speed(), expected);
        assert_eq!(w.unsupported_relic_values(id_of(&w, "charm")), note);
    }
}

/// Checks: a saved game with a relic in hand resumes with the same bonus and
/// saves the same state. Why: the sums are not stored and must come back from
/// the items. How: save, restore into a new world, wait in both.
#[test]
fn a_restored_game_has_the_same_bonus() {
    let data = catalog(
        json!([{"type":"GENERIC","id":"charm","relic_data":{"passive_effects":[
        {"values":[{"value":"SPEED","multiply":0.5}]}]}}]),
    );
    let mut w = beside(&data, Some(Wave::CURRENT), &["charm"]);
    take(&mut w);
    let state = w.snapshot().unwrap();
    let mut resumed = beside(&data, Some(Wave::CURRENT), &[]);
    resumed
        .restore_snapshot(&state, |_| unreachable!())
        .unwrap();
    assert_eq!((w.speed(), resumed.speed()), (150, 150));
    for game in [&mut w, &mut resumed] {
        game.apply(crt_core::Action::Wait);
    }
    let saved = |w: &World<'_>| serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert_eq!(saved(&w), saved(&resumed));
}

/// A monster that does not move, whose hit is 5 bash damage.
fn brute() -> Value {
    json!({"type":"MONSTER","id":"brute","hp":500,"speed":100,"melee_dice":5,
        "melee_dice_sides":1,"melee_skill":20,"aggression":100,"morale":100,
        "vision_day":50,"vision_night":50})
}

/// Checks: ARMOR and ARMOR_BASH of a carried charm change the damage before
/// the clothes, so a 5 bash hit does 2. Why: armor_enchantment_adjust adds
/// both to the hit. How: the first hit of a monster with fixed dice.
#[test]
fn armor_values_change_the_damage_taken() {
    let data = catalog(
        json!([brute(), {"type":"GENERIC","id":"charm","relic_data":{
        "passive_effects":[{"values":[{"value":"ARMOR","add":-1},
            {"value":"ARMOR_BASH","add":-2},{"value":"ARMOR_CUT","add":50}]}]}}]),
    );
    for (wave, taken) in [(None, 5), (Some(Wave::CURRENT), 2)] {
        let mut w = beside(&data, wave, &["charm"]);
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        take(&mut w);
        w.spawn_monster(Point { x: 2, y: 0 }, "brute").unwrap();
        let hit = (0..30).find_map(|_| {
            w.apply(crt_core::Action::Wait);
            (w.damage_taken() > 0).then(|| w.damage_taken())
        });
        assert_eq!(hit, Some(taken));
    }
}

/// Checks: MELEE_DAMAGE_BASH of a carried charm adds to a bare fist. Why:
/// BN adds it before the critical multiplier. How: the same seeded swing
/// with and without the charm.
#[test]
fn melee_values_add_to_a_swing() {
    let data = catalog(
        json!([brute(), {"type":"GENERIC","id":"charm","relic_data":{
        "passive_effects":[{"values":[{"value":"MELEE_DAMAGE_BASH","add":50}]}]}}]),
    );
    let dealt = |wave: Option<Wave>| {
        let mut w = beside(&data, wave, &["charm"]);
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        take(&mut w);
        w.spawn_monster(Point { x: 2, y: 0 }, "brute").unwrap();
        for _ in 0..20 {
            w.apply(Step(East));
            let hp = w.monsters()[0].hp;
            if hp < 500 {
                return 500 - hp;
            }
        }
        panic!("no hit");
    };
    let (with, without) = (dealt(Some(Wave::CURRENT)), dealt(None));
    // The unarmed bash factor without skill is 0.8.
    assert_eq!(with, without + 40);
}

/// Checks: a speed factor counts from the speed that is left after the load,
/// and the added value joins it before BN truncates once. Why: the order of
/// `recalc_speed_bonus`. How: a charm that is too heavy to carry freely.
#[test]
fn a_speed_factor_counts_after_the_load_penalty() {
    let data = catalog(json!([{"type":"GENERIC","id":"anchor","weight":"60 kg",
        "relic_data":{"passive_effects":[{"values":[
            {"value":"SPEED","add":3,"multiply":0.5}]}]}}]));
    let mut w = beside(&data, Some(Wave::CURRENT), &["anchor"]);
    take(&mut w);
    let loaded = w.load().speed();
    assert!(loaded < 100, "{loaded}");
    let bonus = (3.0 + f64::from(loaded) * 0.5) as u32;
    assert_eq!(w.speed(), loaded + bonus);
}

/// A game next to a `brute`, after the survivor took and put on `items`.
fn facing_a_brute<'a>(data: &'a Catalog, items: &[&str]) -> World<'a> {
    let mut w = beside(data, Some(Wave::CURRENT), items);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    take(&mut w);
    for item in items {
        w.apply(ToggleInstance(id_of(&w, item)));
    }
    w.spawn_monster(Point { x: 2, y: 0 }, "brute").unwrap();
    w
}

/// Wait for the first hit and return what it took and what was blocked.
fn first_hit(w: &mut World<'_>) -> (u16, u16) {
    for _ in 0..30 {
        w.apply(crt_core::Action::Wait);
        if w.damage_taken() > 0 {
            return (w.damage_taken(), w.blocked_damage());
        }
    }
    panic!("no hit");
}

/// Checks: a positive ARMOR value raises a hit, nothing counts as blocked and
/// the game saves and loads. Why: BN's armor_enchantment_adjust only clamps at
/// zero, and the saved combat record must stay valid. How: a charm with
/// ARMOR_BASH +10 and a 5 bash hit.
#[test]
fn a_positive_armor_value_raises_the_damage() {
    let data = catalog(
        json!([brute(), {"type":"GENERIC","id":"charm","relic_data":{
        "passive_effects":[{"values":[{"value":"ARMOR_BASH","add":10}]}]}}]),
    );
    let mut w = beside(&data, Some(Wave::CURRENT), &["charm"]);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    take(&mut w);
    w.spawn_monster(Point { x: 2, y: 0 }, "brute").unwrap();
    assert_eq!(first_hit(&mut w), (15, 0));
    let state = w.snapshot().unwrap();
    let mut resumed = beside(&data, Some(Wave::CURRENT), &[]);
    resumed.enable_injuries().unwrap();
    resumed.enable_combat().unwrap();
    resumed
        .spawn_monster(Point { x: 2, y: 0 }, "brute")
        .unwrap();
    resumed
        .restore_snapshot(&state, |_| unreachable!())
        .unwrap();
    assert_eq!(resumed.combat_report(), w.combat_report());
}

/// Checks: ITEM_ARMOR changes the hit at its own layer, also after the layers
/// outside stopped everything. Why: absorb_hit adjusts every covering garment.
/// How: a thick coat stops the 5 points and the shirt below adds 10, of which
/// its cloth stops 1.
#[test]
fn an_item_armor_value_counts_at_its_layer() {
    let parts = ["torso", "head", "arms", "legs"];
    let data = catalog(json!([brute(),
        {"type":"ARMOR","id":"coat","covers":parts,"coverage":100,"material_thickness":6,
            "flags":["OUTER"]},
        {"type":"ARMOR","id":"shirt","covers":parts,"coverage":100,"material_thickness":1,
            "flags":["SKINTIGHT"],"relic_data":{"passive_effects":[{"conditions":["WORN"],
                "values":[{"value":"ITEM_ARMOR_BASH","add":10}]}]}}]));
    let mut w = facing_a_brute(&data, &["shirt", "coat"]);
    assert_eq!(first_hit(&mut w), (9, 6));
}

/// Checks: a penetration value of a weapon counts only without a condition
/// about the character and with its exact id. Why: melee.cpp asks the weapon
/// alone. How: the same swing with a club against bash armor.
#[test]
fn a_weapon_penetration_value_needs_no_character() {
    let dealt = |effect: Value| {
        let mut monster = brute();
        monster["armor_bash"] = json!(20);
        let data = catalog(json!([monster, {"type":"GENERIC","id":"club","bashing":30,
            "weight":"1 kg","volume":"1 L","relic_data":{"passive_effects":[effect]}}]));
        let mut w = facing_a_brute(&data, &["club"]);
        if w.weapon_instance().is_none() {
            w.apply(ToggleInstance(id_of(&w, "club")));
        }
        assert_eq!(w.weapon_instance(), Some(id_of(&w, "club")));
        for _ in 0..40 {
            w.apply(Step(East));
            let hp = w.monsters()[0].hp;
            if hp < 500 {
                return 500 - hp;
            }
        }
        panic!("no hit");
    };
    let value = |id: &str| json!([{"value":id,"add":20}]);
    let plain = dealt(json!({"values":[]}));
    for id in [
        "ITEM_ARMOR_PENETRATION_BASH",
        "MELEE_ARMOR_PENETRATION_BASH",
    ] {
        assert!(dealt(json!({"values":value(id)})) > plain, "{id}");
        let wielded = json!({"conditions":["WIELD"],"values":value(id)});
        assert_eq!(dealt(wielded), plain, "{id} under WIELD");
    }
    let family = json!({"values":value("ITEM_ARMOR_PENETRATION")});
    assert_eq!(dealt(family), plain);
}

/// Checks: a save of a game with the rule is refused when a carried relic got
/// another number, inline or in a named enchantment, and an earlier game still
/// loads. Why: the save must replay with the rules that wrote it. How: save
/// with one catalog and restore with a changed one.
#[test]
fn changed_relic_numbers_refuse_the_save() {
    let data = |inline: i32, named: i32| {
        catalog(json!([
            {"type":"enchantment","id":"QUICK","values":[{"value":"SPEED","add":named}]},
            {"type":"GENERIC","id":"charm","relic_data":{"passive_effects":[
                {"values":[{"value":"STRENGTH","add":inline}]}]}},
            {"type":"GENERIC","id":"band","relic_data":{"passive_effects":[{"id":"QUICK"}]}}
        ]))
    };
    let same = data(1, 30);
    let changed = [data(2, 30), data(1, 60)];
    let earlier = Wave::of_release("0.209.0");
    for (wave, refused) in [(Some(Wave::CURRENT), true), (earlier, false)] {
        let mut w = beside(&same, wave, &["charm", "band"]);
        take(&mut w);
        let state = w.snapshot().unwrap();
        beside(&same, wave, &[])
            .restore_snapshot(&state, |_| unreachable!())
            .unwrap();
        for other in &changed {
            let restored = beside(other, wave, &[]).restore_snapshot(&state, |_| unreachable!());
            match restored {
                Err(error) => {
                    let error = format!("{error:#}");
                    assert!(refused && error.contains("item rules changed"), "{error}");
                }
                Ok(_) => assert!(!refused, "{wave:?}"),
            }
        }
    }
}

/// Checks: the added speed joins the speed before the quarter floor. Why: BN
/// applies that floor only in `get_speed`. How: a load penalty of 80 leaves
/// 20 points, so SPEED +10 gives 30 and not 10 above the floor of 25.
#[test]
fn an_added_speed_counts_before_the_quarter_floor() {
    let data = catalog(json!([
        {"type":"GENERIC","id":"anchor","weight":"172200 g"},
        {"type":"GENERIC","id":"charm","relic_data":{"passive_effects":[{"values":[
            {"value":"STRENGTH","add":-1},{"value":"SPEED","add":10}]}]}}
    ]));
    let mut w = beside(&data, Some(Wave::CURRENT), &["anchor", "charm"]);
    take(&mut w);
    let load = w.load();
    let penalty = (load.weight_mg - load.capacity_mg) * 25 / load.capacity_mg;
    assert_eq!(penalty, 80, "{load:?}");
    assert_eq!(w.speed(), 30);
}
