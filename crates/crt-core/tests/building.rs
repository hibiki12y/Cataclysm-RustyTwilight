//! The by-products of a finished construction and the condition flags of BN,
//! with the gate of this package, and the unchanged rules of older games.

use std::{collections::BTreeMap, path::Path, sync::OnceLock};

use crt_core::{
    crafting::RecipeCatalog, Action, Calendar, Catalog, Direction, MapSpec, Point, Survivor, Wave,
    World,
};
use serde_json::{json, Value};

const SITE: Point = p(2, 1);
const PLAYER: Point = p(1, 1);

const fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn small() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let tile = |id: &str, cost: u16, flags: &[&str]| {
            json!({"type":"terrain","id":id,"name":id,"symbol":".","move_cost":cost,"flags":flags})
        };
        let mut dirt = tile("t_dirt", 2, &["TRANSPARENT", "FLAT"]);
        dirt["digging_results"] = json!({"result_ter":"t_pit"});
        let mut crate_o =
            json!({"type":"furniture","id":"f_crate_o","name":"open crate","symbol":"c",
            "move_cost_mod":0,"required_str":-1,"flags":["TRANSPARENT"]});
        let mut crate_c = crate_o.clone();
        crate_c["id"] = json!("f_crate_c");
        crate_c["name"] = json!("crate");
        crate_o["flags"] = json!(["TRANSPARENT", "FLAT"]);
        let mut burnable = crate_c.clone();
        burnable["id"] = json!("f_rag");
        burnable["flags"] = json!(["TRANSPARENT", "FLAMMABLE"]);
        let item = |id: &str, volume: &str, extra: Value| {
            let mut v =
                json!({"type":"GENERIC","id":id,"name":id,"weight":"1 g","volume":volume});
            for (k, x) in extra.as_object().unwrap() {
                v[k] = x.clone();
            }
            v
        };
        let build = |id: &str, extra: Value| {
            let mut v = json!({"type":"construction","id":id,"group":id,"time":"1 m",
                "post_terrain":"t_stone"});
            for (k, x) in extra.as_object().unwrap() {
                v[k] = x.clone();
            }
            v
        };
        let mut small_tile = tile("t_small", 2, &["TRANSPARENT", "FLAT"]);
        small_tile["max_volume"] = json!("30 ml");
        Catalog::from_json(
            &json!([
                dirt,
                tile("t_stone", 2, &["TRANSPARENT", "FLAT"]),
                tile("t_plank_floor", 2, &["TRANSPARENT", "FLAT", "FLAMMABLE_HARD"]),
                tile("t_lake_moss", 2, &["TRANSPARENT", "FLAT", "DIGGABLE"]),
                tile("t_noitem", 2, &["TRANSPARENT", "FLAT", "NOITEM"]),
                tile("t_sealed", 2, &["TRANSPARENT", "FLAT", "SEALED"]),
                tile("t_open_air", 2, &["TRANSPARENT", "NO_FLOOR"]),
                tile("t_basin", 2, &["TRANSPARENT", "FLAT", "LIQUIDCONT"]),
                {"type":"terrain","id":"t_tub","name":"tub","symbol":".","move_cost":2,
                    "max_volume":"100 ml","flags":["TRANSPARENT","FLAT","LIQUIDCONT"]},
                tile("t_wall", 0, &["NOITEM"]),
                {"type":"COMESTIBLE","id":"ooze","name":"ooze","weight":"1 g","volume":"1 ml",
                    "phase":"liquid","comestible_type":"DRINK","charges":1,
                    "flags":["DESTROY_ON_DROP"]},
                build("wall", json!({"post_terrain":"t_wall"})),
                build("unwall", json!({"post_terrain":"t_dirt","dark_craftable":true})),
                build("needs_flag", json!({"pre_flags":"FLAMMABLE_HARD"})),
                build("needs_rag", json!({"pre_flags":["FLAMMABLE"]})),
                build("refuses_hard", json!({"deny_flags":["FLAMMABLE_HARD"]})),
                build("refuses_rag", json!({"deny_flags":["FLAMMABLE"]})),
                build("bare", json!({"pre_furniture":"f_null"})),
                build("clay_bog", json!({"group":"clay","dark_craftable":true})),
                build("clay_stirred", json!({"group":"clay","time":"30 m"})),
                build("long_straw", json!({"time":"30 m","byproducts":[{"item":"plank","count":2}]})),
                small_tile,
                crate_o,
                crate_c,
                burnable,
                item("plank", "20 ml", json!({})),
                item("anvil", "100 ml", json!({})),
                item("shard", "1 ml", json!({"flags":["DESTROY_ON_DROP"]})),
                {"type":"AMMO","id":"pebble","name":"pebble","weight":"1 g","volume":"1 ml",
                    "ammo_type":"pebble","count":10,"range":1,"damage":{"damage_type":"bash","amount":1}},
                {"type":"item_group","id":"wreck","subtype":"collection","entries":[
                    {"item":"plank","count":6},{"item":"pebble","count":[6,10]},{"item":"anvil","count":[0,2]}]},
                build("wreck", json!({"byproducts":"wreck"})),
                build("straw", json!({"byproducts":[{"item":"plank","count":2}]})),
                build("item_name", json!({"byproducts":"plank"})),
                build("no_name", json!({"byproducts":"nope"})),
                build("post", json!({"needs_diggable":true,"post_terrain":"t_stone"})),
                build("fire", json!({"pre_special":"check_empty",
                    "deny_flags":["FLAMMABLE","FLAMMABLE_ASH","FLAMMABLE_HARD"],"dark_craftable":true})),
                build("close", json!({"pre_furniture":"f_crate_o","post_terrain":null,
                    "post_furniture":"f_crate_c","post_flags":["keep_items"]})),
                build("flat", json!({"pre_special":"check_empty"})),
                build("plain", json!({})),
                build("long", json!({"pre_special":"check_empty","time":"30 m","dark_craftable":false})),
                build("night", json!({"pre_special":"check_empty","dark_craftable":true})),
                build("on_dirt", json!({"pre_terrain":"t_dirt"})),
                build("both", json!({"post_terrain":"t_stone","post_furniture":"f_crate_c"})),
                build("unfurnish", json!({"post_furniture":"f_null","post_terrain":null})),
                {"type":"MONSTER","id":"rat","name":"rat","hp":1,"speed":1,"vision_day":10,
                    "vision_night":10,"aggression":100,"morale":100,"melee_skill":0,
                    "melee_dice":0,"melee_dice_sides":0,"material":"flesh","weight":"1 kg"}
            ])
            .to_string(),
        )
        .unwrap()
    })
}

/// A 5 by 3 floor. The survivor stands at (1, 1) and builds at (2, 1).
fn spec(rows: [&str; 3]) -> MapSpec {
    serde_json::from_value(json!({
        "rows": rows, "fill_ter": "t_dirt",
        "terrain": {"s":"t_stone","f":"t_plank_floor","m":"t_lake_moss","n":"t_noitem",
            "q":"t_sealed","a":"t_open_air","b":"t_basin","v":"t_small","u":"t_tub",
            "w":"t_wall"},
        "furniture": {"o":"f_crate_o","c":"f_crate_c","r":"f_rag"},
    }))
    .unwrap()
}

fn game(
    data: &'static Catalog,
    rows: [&str; 3],
    wave: Option<Wave>,
    mobile: bool,
    hour: u8,
) -> World<'static> {
    let mut w = World::new(spec(rows).build(data).unwrap(), PLAYER).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    let calendar = Calendar::new(0, hour, 14).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_senses(calendar).unwrap();
    w.enable_settlement(calendar).unwrap();
    if mobile {
        w.enable_mobility(0).unwrap();
    }
    w
}

const FLOOR: [&str; 3] = [".....", ".....", "....."];

fn new_game(rows: [&str; 3]) -> World<'static> {
    game(small(), rows, Some(Wave::CURRENT), false, 12)
}

fn older() -> Option<Wave> {
    Wave::of_release("0.209.0")
}

fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn reload(w: &World<'_>, mut fresh: World<'static>) -> World<'static> {
    let bytes = serde_json::to_vec(&saved(w)).unwrap();
    fresh
        .restore_snapshot(&serde_json::from_slice(&bytes).unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(saved(&fresh), saved(w));
    fresh
}

/// The dice that `Settlement.rolls` spent between two saves.
fn dice(before: &Value, after: &Value) -> u64 {
    let state = |v: &Value| v["settlement"]["rolls"].as_u64().unwrap();
    // The inverse of the step of the generator.
    let step: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut inverse = step;
    for _ in 0..5 {
        inverse = inverse.wrapping_mul(2_u64.wrapping_sub(step.wrapping_mul(inverse)));
    }
    state(after)
        .wrapping_sub(state(before))
        .wrapping_mul(inverse)
}

fn build(w: &mut World<'static>, id: &str) -> anyhow::Result<crt_core::BuildReport> {
    build_at(w, SITE, id)
}

fn build_at(w: &mut World<'static>, at: Point, id: &str) -> anyhow::Result<crt_core::BuildReport> {
    w.construct(at, id, &BTreeMap::new(), &RecipeCatalog::default())
}

fn refusal(w: &World<'static>, id: &str) -> String {
    let mut copy = w.clone();
    let before = saved(&copy);
    let error = build(&mut copy, id).unwrap_err().to_string();
    assert_eq!(saved(&copy), before, "a refusal must change nothing");
    error
}

fn count(w: &World<'_>, at: Point, id: &str) -> u32 {
    w.instances()
        .filter(|it| it.position == Some(at) && w.item_id(it.kind) == id)
        .map(|it| u32::from(w.pack_charges(it.id).unwrap_or(1)))
        .sum()
}

/// The items on the site move as one pile to one neighbour, the survivor's
/// square included. BN `complete_construction`: one `random_entry` of the
/// squares without NOITEM or SEALED. Many seeds reach more than one square.
#[test]
fn a_finished_site_moves_its_pile_to_one_neighbour() {
    let mut reached = std::collections::BTreeSet::new();
    let base = new_game(FLOOR);
    for seed in 0..80_u64 {
        let mut state = saved(&base);
        state["settlement"]["rolls"] = json!(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut w = new_game(FLOOR);
        w.restore_snapshot(&serde_json::from_value(state).unwrap(), |_| unreachable!())
            .unwrap();
        w.place_item_by_id(SITE, "plank", 2).unwrap();
        w.place_item_by_id(SITE, "anvil", 1).unwrap();
        let before = saved(&w);
        assert!(build(&mut w, "plain").unwrap().completed);
        assert_eq!(dice(&before, &saved(&w)), 1);
        let mut to: Vec<_> = w.instances().filter_map(|it| it.position).collect();
        to.sort_by_key(|at| (at.y, at.x));
        to.dedup();
        assert_eq!(to.len(), 1, "one pile");
        assert_ne!(to[0], SITE);
        assert_eq!(
            (count(&w, to[0], "plank"), count(&w, to[0], "anvil")),
            (2, 1)
        );
        reached.insert((to[0].x, to[0].y));
        reload(&w, new_game(FLOOR));
    }
    assert!(reached.len() >= 6, "{reached:?}");
    assert!(reached.contains(&(PLAYER.x, PLAYER.y)));
}

/// NOITEM and SEALED squares take no pile: with only the survivor's square
/// open the pile goes there. With none it stays and no die is spent. A die is
/// spent also for a site without items.
#[test]
fn the_dump_spot_skips_noitem_and_sealed_squares() {
    let mut w = new_game([".nqn.", "...n.", ".nnn."]);
    // Only the survivor's square (1, 1) is open around (2, 1).
    w.place_item_by_id(SITE, "anvil", 1).unwrap();
    assert!(build(&mut w, "plain").unwrap().completed);
    assert_eq!(count(&w, PLAYER, "anvil"), 1);
    let closed = [".nqn.", ".n.n.", ".nnn."];
    let mut w = game(small(), closed, Some(Wave::CURRENT), false, 12);
    w.place_item_by_id(SITE, "anvil", 1).unwrap();
    // The survivor stands on a NOITEM square.
    let before = saved(&w);
    assert!(build(&mut w, "plain").unwrap().completed);
    assert_eq!(count(&w, SITE, "anvil"), 1);
    assert_eq!(dice(&before, &saved(&w)), 0);
    let mut w = new_game(FLOOR);
    let before = saved(&w);
    build(&mut w, "plain").unwrap();
    assert_eq!(dice(&before, &saved(&w)), 1);
}

/// BN `keep_items`: the things stay on the site and no spot is drawn.
#[test]
fn keep_items_leaves_the_pile_and_draws_no_die() {
    let mut w = new_game([".....", "..o..", "....."]);
    w.place_item_by_id(SITE, "anvil", 2).unwrap();
    let before = saved(&w);
    assert!(build(&mut w, "close").unwrap().completed);
    assert_eq!(count(&w, SITE, "anvil"), 2);
    assert_eq!(dice(&before, &saved(&w)), 0);
    reload(&w, new_game([".....", "..o..", "....."]));
}

/// BN `item::on_drop`: a `DESTROY_ON_DROP` item is gone once it moves.
#[test]
fn a_moved_item_that_breaks_on_drop_is_gone() {
    let mut w = new_game(FLOOR);
    w.place_item_by_id(SITE, "shard", 3).unwrap();
    w.place_item_by_id(SITE, "anvil", 1).unwrap();
    build(&mut w, "plain").unwrap();
    assert_eq!(
        w.instances()
            .filter(|it| w.item_id(it.kind) == "shard")
            .count(),
        0
    );
    assert_eq!(
        w.instances()
            .filter(|it| w.item_id(it.kind) == "anvil")
            .count(),
        1
    );
}

/// The by-products fall on the survivor's square, not on the site. The group
/// is 6 planks, 6 to 10 packs of 10 pebbles and 0 to 2 anvils. A save of this
/// game, without ranged combat, holds the merged pebbles (up to 100 in one
/// stack), which a game of 0.209.0 would refuse. BN spends one die for the
/// spot, one per ranged count and one ammunition chance per modified copy.
#[test]
fn byproducts_fall_on_the_survivor_with_merged_stacks_that_reload() {
    for seed in 0..20_u64 {
        let mut state = saved(&new_game(FLOOR));
        state["settlement"]["rolls"] = json!(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut w = new_game(FLOOR);
        w.restore_snapshot(&serde_json::from_value(state).unwrap(), |_| unreachable!())
            .unwrap();
        let before = saved(&w);
        let report = build(&mut w, "wreck").unwrap();
        let pebbles = count(&w, PLAYER, "pebble");
        let anvils = count(&w, PLAYER, "anvil");
        assert!((60..=100).contains(&pebbles) && pebbles % 10 == 0);
        assert!(anvils <= 2);
        assert_eq!(count(&w, PLAYER, "plank"), 6);
        assert_eq!(count(&w, SITE, "plank") + count(&w, SITE, "pebble"), 0);
        assert_eq!(report.leftovers, 6 + pebbles + anvils);
        // Spot, the pebble and anvil counts, and one chance per modified copy:
        // 6 planks, the pebble packs and the anvils.
        let packs = u64::from(pebbles / 10);
        assert_eq!(
            dice(&before, &saved(&w)),
            1 + 2 + 6 + packs + u64::from(anvils)
        );
        assert_eq!(
            w.instances()
                .filter(|it| w.item_id(it.kind) == "pebble")
                .count(),
            1,
            "one stack"
        );
        reload(&w, new_game(FLOOR));
    }
}

/// A string is a group id and nothing else in BN, also if an item has that
/// name: the construction completes and nothing drops.
#[test]
fn a_string_that_names_no_group_drops_nothing() {
    for id in ["item_name", "no_name"] {
        let mut w = new_game(FLOOR);
        let report = build(&mut w, id).unwrap();
        assert!(report.completed && report.leftovers == 0, "{id}");
        assert_eq!(w.instances().count(), 0);
    }
    let mut w = new_game(FLOOR);
    assert_eq!(build(&mut w, "straw").unwrap().leftovers, 2);
    assert_eq!(count(&w, PLAYER, "plank"), 2);
}

/// A full survivor square: the rest overflows to nearby squares and nothing
/// vanishes. The terrain under the survivor holds 30 ml, one plank is 20 ml.
#[test]
fn byproducts_overflow_from_a_full_square() {
    let mut w = new_game([".....", ".v...", "....."]);
    build(&mut w, "straw").unwrap();
    let all: u32 = w.instances().count() as u32;
    assert_eq!((all, count(&w, PLAYER, "plank")), (2, 1));
    reload(&w, new_game([".....", ".v...", "....."]));
}

/// Each refusal of BN `can_construct` and `check_empty` has its own text, and
/// none changes anything. Furniture flags replace terrain flags.
#[test]
fn every_condition_refuses_with_its_reason() {
    let w = new_game(FLOOR);
    let with = |rows| new_game(rows);
    assert_eq!(
        refusal(&with([".....", "..s..", "....."]), "post"),
        "construction requires diggable ground"
    );
    assert_eq!(
        refusal(&with([".....", "..m..", "....."]), "post"),
        "construction requires diggable ground"
    );
    assert_eq!(
        refusal(&with([".....", "..f..", "....."]), "fire"),
        "flammable construction site"
    );
    assert_eq!(
        refusal(&with([".....", "..r..", "....."]), "fire"),
        "construction requires a flat surface"
    );
    assert_eq!(refusal(&w, "on_dirt_missing"), "unsupported construction");
    assert_eq!(
        refusal(&with([".....", "..s..", "....."]), "on_dirt"),
        "wrong construction starting tile"
    );
    // Only one equal layer refuses, even if the other would change.
    assert_eq!(
        refusal(&with([".....", "..s..", "....."]), "both"),
        "already built"
    );
    assert_eq!(
        refusal(&with([".....", "..c..", "....."]), "both"),
        "already built"
    );
    assert_eq!(refusal(&w, "unfurnish"), "already built");
    let mut w = with(FLOOR);
    w.place_item_by_id(SITE, "anvil", 1).unwrap();
    assert_eq!(refusal(&w, "flat"), "site occupied");
    // Without check_empty an item is no obstacle.
    assert!(w
        .clone()
        .construct(SITE, "plain", &BTreeMap::new(), &RecipeCatalog::default())
        .is_ok());
}

/// The light test of BN `player_can_see_to_build`: moonless midnight is too
/// dark unless the construction is dark-craftable, and a refusal spends
/// nothing.
#[test]
fn darkness_refuses_all_but_dark_craftable_work() {
    for mobile in [false, true] {
        let w = game(small(), FLOOR, Some(Wave::CURRENT), mobile, 0);
        assert_eq!(refusal(&w, "plain"), "too dark for construction");
        let mut w = w.clone();
        assert!(build(&mut w, "night").unwrap().completed);
        let noon = game(small(), FLOOR, Some(Wave::CURRENT), mobile, 12);
        assert!(build(&mut noon.clone(), "plain").unwrap().completed);
    }
}

/// A resume asks only for the light, not for the tile conditions: an item and
/// a new start on a `check_empty` site differ. The job is saved and loaded in
/// the middle, goes on with an item on the site and moves it at the end.
#[test]
fn a_resume_ignores_what_arrived_on_the_site_and_survives_a_save() {
    let mobile = |()| game(small(), FLOOR, Some(Wave::CURRENT), true, 12);
    let mut w = mobile(());
    let skills = BTreeMap::new();
    let recipes = RecipeCatalog::default();
    let turn = 600 * 100;
    let report = w
        .construct_for(SITE, "long", &skills, &recipes, turn)
        .unwrap();
    assert!(!report.completed);
    w.place_item_by_id(SITE, "anvil", 1).unwrap();
    let mut w = reload(&w, mobile(()));
    let report = w
        .construct_for(SITE, "long", &skills, &recipes, turn)
        .unwrap();
    assert!(!report.completed);
    let report = w
        .construct_for(SITE, "long", &skills, &recipes, turn)
        .unwrap();
    assert!(report.completed);
    assert_eq!(count(&w, SITE, "anvil"), 0);
    assert_eq!(
        w.instances()
            .filter(|it| w.item_id(it.kind) == "anvil")
            .count(),
        1
    );
    reload(&w, mobile(()));
    let mut fresh = mobile(());
    fresh.place_item_by_id(SITE, "anvil", 1).unwrap();
    assert_eq!(refusal(&fresh, "long"), "site occupied");
}

/// A resume looks only at the construction's own `dark_craftable`: a job
/// started by day is refused after dark, and nothing changes.
#[test]
fn a_resume_after_dusk_asks_for_light() {
    let mut w = game(small(), FLOOR, Some(Wave::CURRENT), true, 12);
    let skills = BTreeMap::new();
    let recipes = RecipeCatalog::default();
    let turn = 600 * 100;
    w.construct_for(SITE, "long", &skills, &recipes, turn)
        .unwrap();
    for _ in 0..86_400 {
        if !w.can_see_fine_details() {
            break;
        }
        w.apply(Action::Wait);
    }
    assert!(!w.can_see_fine_details());
    let before = saved(&w);
    let error = w
        .construct_for(SITE, "long", &skills, &recipes, turn)
        .unwrap_err();
    assert_eq!(error.to_string(), "too dark for construction");
    assert_eq!(saved(&w), before);
}

/// The same script in older releases: items refuse the site, nothing drops,
/// no die is spent, and diggable or dark flags are ignored.
#[test]
fn older_games_keep_the_old_rules() {
    for wave in [
        older(),
        Wave::of_release("0.208.0"),
        Wave::of_release("0.207.0"),
        None,
    ] {
        let mut w = game(small(), FLOOR, wave, false, 12);
        w.place_item_by_id(SITE, "anvil", 1).unwrap();
        assert_eq!(refusal(&w, "plain"), "site occupied");
        // Neither darkness nor the ground to dig is asked.
        let mut w = game(small(), [".....", "..f..", "....."], wave, false, 0);
        assert!(build(&mut w, "post").unwrap().completed);
        let mut w = game(small(), FLOOR, wave, false, 12);
        let before = saved(&w);
        let report = build(&mut w, "wreck").unwrap();
        assert!(report.completed && report.leftovers == 0);
        assert_eq!(w.instances().count(), 0);
        assert_eq!(dice(&before, &saved(&w)), 0);
        reload(&w, game(small(), FLOOR, wave, false, 12));
    }
}

/// A body of a creature that died on the site moves with the things there,
/// keeps its slot and death time, and reloads. A `check_empty` site with a
/// body is occupied.
#[test]
fn a_body_moves_with_the_pile() {
    let start = || {
        let mut w = World::new(spec(FLOOR).build(small()).unwrap(), PLAYER).unwrap();
        w.spawn_monster(SITE, "rat").unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(small())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_senses(Calendar::new(0, 12, 14).unwrap()).unwrap();
        w.enable_settlement(Calendar::new(0, 12, 14).unwrap())
            .unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_lifecycle(5).unwrap();
        w
    };
    let mut w = start();
    for _ in 0..200 {
        if w.corpses().next().is_some() {
            break;
        }
        w.apply(Action::Step(Direction::East));
    }
    let body = w.corpses().next().expect("a dead rat").clone();
    assert_eq!(body.position, SITE);
    assert_eq!(refusal(&w, "flat"), "site occupied");
    assert!(build(&mut w, "plain").unwrap().completed);
    let moved = w.corpses().next().unwrap();
    assert_ne!(moved.position, SITE);
    assert_eq!((moved.slot, moved.died_at), (body.slot, body.died_at));
    reload(&w, start());
}

fn real() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_with_maps(&path).unwrap().0
    })
}

/// The exact ranges of BN for four by-product lists, from their records and
/// `deconstruction.json`. `count` of ammunition multiplies the default pack.
/// The list of 549 constructions and their order, which recorded commands
/// use, stays as before.
#[test]
fn the_ranges_and_the_construction_list_match_bn() {
    let data = real();
    let ranges = |id: &str| data.byproduct_ranges(data.construction(id).unwrap());
    let row = |id: &str, lo, hi| (id.to_owned(), lo, hi);
    assert_eq!(
        ranges("constr_remove_wall"),
        [
            row("rock", 0, 4),
            row("wood_panel", 1, 1),
            row("nail", 30, 30),
            row("2x4", 6, 6)
        ]
    );
    assert_eq!(
        ranges("constr_remove_pavement"),
        [
            row("rock", 10, 30),
            row("pebble", 500, 2000),
            row("material_sand", 50, 400)
        ]
    );
    assert_eq!(ranges("constr_remove_gravel"), [row("pebble", 60, 100)]);
    assert_eq!(
        ranges("constr_dig_peanut_bush"),
        [row("peanut_bush", 1, 1), row("material_soil", 4, 4)]
    );
    assert_eq!(ranges("constr_clean_broken_window")[0].1, 0);
    assert_eq!(
        data.constructions()
            .filter(|c| !data.byproduct_ranges(c).is_empty())
            .count(),
        93
    );
    assert!(data
        .construction("constr_remove_t_potential_trans")
        .is_none());
    let ids: Vec<_> = data.constructions().map(|c| c.id.as_str()).collect();
    assert_eq!(ids.len(), 549);
    assert_eq!(
        (ids[0], ids[548]),
        ("constr_add_grass", "quarry_rock_floor")
    );
    assert_eq!(
        (ids[165], ids[359]),
        ("constr_firering", "constr_remove_grass_long")
    );
}

/// BN `ter_set` drops the cached transparency. A new wall hides what is
/// behind it at once, a removed one opens it, and a reload sees the same.
#[test]
fn a_finished_construction_changes_what_is_seen() {
    let beyond = p(3, 1);
    let mut w = new_game(FLOOR);
    assert!(w.can_see(beyond));
    assert!(build(&mut w, "wall").unwrap().completed);
    assert!(!w.can_see(beyond));
    assert!(!reload(&w, new_game(FLOOR)).can_see(beyond));
    assert!(build(&mut w, "unwall").unwrap().completed);
    assert!(w.can_see(beyond));
    assert!(reload(&w, new_game(FLOOR)).can_see(beyond));
}

/// BN `can_construct` reads `pre_flags` and `deny_flags` from the furniture
/// if there is some, else from the terrain, never from both. A crate on a
/// burnable plank floor hides the floor's flags.
#[test]
fn flags_come_from_the_furniture_where_there_is_some() {
    let plank = [".....", "..f..", "....."];
    let rag = [".....", "..r..", "....."];
    let crated = || {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [".....", "..x..", "....."], "fill_ter": "t_dirt",
            "terrain": {"x":"t_plank_floor"}, "furniture": {"x":"f_crate_c"},
        }))
        .unwrap();
        let mut w = World::new(spec.build(small()).unwrap(), PLAYER).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(small())).unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w
    };
    assert_eq!(
        refusal(&crated(), "needs_flag"),
        "terrain flags do not match"
    );
    assert!(build(&mut crated(), "refuses_hard").unwrap().completed);
    assert!(build(&mut new_game(plank), "needs_flag").unwrap().completed);
    assert_eq!(
        refusal(&new_game(plank), "refuses_hard"),
        "flammable construction site"
    );
    assert_eq!(
        refusal(&new_game(FLOOR), "needs_flag"),
        "terrain flags do not match"
    );
    assert!(build(&mut new_game(rag), "needs_rag").unwrap().completed);
    assert_eq!(
        refusal(&new_game(rag), "refuses_rag"),
        "flammable construction site"
    );
}

/// BN compares `pre_furniture` with the furniture id, and a bare tile has
/// `f_null`.
#[test]
fn a_bare_tile_is_the_null_furniture() {
    assert!(build(&mut new_game(FLOOR), "bare").unwrap().completed);
    assert_eq!(
        refusal(&new_game([".....", "..r..", "....."]), "bare"),
        "wrong construction starting tile"
    );
}

/// BN `player_can_see_to_build` asks the whole group at the start, and a
/// resume asks only the record. In a mixed group the other record starts in
/// the dark and cannot go on there.
#[test]
fn a_mixed_group_starts_in_the_dark_but_does_not_resume_there() {
    let mut w = game(small(), FLOOR, Some(Wave::CURRENT), true, 0);
    let skills = BTreeMap::new();
    let recipes = RecipeCatalog::default();
    let turn = 600 * 100;
    let first = w
        .construct_for(SITE, "clay_stirred", &skills, &recipes, turn)
        .unwrap();
    assert!(!first.completed);
    let before = saved(&w);
    let error = w
        .construct_for(SITE, "clay_stirred", &skills, &recipes, turn)
        .unwrap_err();
    assert_eq!(error.to_string(), "too dark for construction");
    assert_eq!(saved(&w), before);
}

/// A job with by-products that is saved in the middle goes on after a load
/// and drops them.
#[test]
fn a_saved_job_with_byproducts_finishes_after_a_load() {
    let mobile = || game(small(), FLOOR, Some(Wave::CURRENT), true, 12);
    let skills = BTreeMap::new();
    let recipes = RecipeCatalog::default();
    let mut w = mobile();
    w.construct_for(SITE, "long_straw", &skills, &recipes, 600 * 100)
        .unwrap();
    let mut w = reload(&w, mobile());
    let report = w
        .construct_for(SITE, "long_straw", &skills, &recipes, u32::MAX)
        .unwrap();
    assert!(report.completed);
    assert_eq!((report.leftovers, count(&w, PLAYER, "plank")), (2, 2));
}

/// BN asks `on_drop` on the first square only if the item fits there, and on
/// an overflow square before its limits. A liquid that breaks on the ground
/// keeps in a basin, so from a full basin it breaks on the next square.
#[test]
fn a_drop_effect_is_asked_where_the_item_arrives() {
    // A basin is the only spot.
    let rows = [".nnn.", ".n.u.", ".nnn."];
    let basin = p(3, 1);
    let mut w = new_game(rows);
    w.place_item_by_id(SITE, "ooze", 1).unwrap();
    assert!(build(&mut w, "plain").unwrap().completed);
    assert_eq!(count(&w, basin, "ooze"), 1);
    // Full, with plain squares further out: it breaks on the first of them.
    let mut w = new_game(rows);
    w.place_item_by_id(basin, "anvil", 1).unwrap();
    w.place_item_by_id(SITE, "ooze", 1).unwrap();
    assert!(build(&mut w, "plain").unwrap().completed);
    assert_eq!(w.instances().count(), 1);
}

/// A game of a small catalog of its own, without the special squares of
/// [`spec`].
fn open_game(data: &'static Catalog, wave: Option<Wave>, mobile: bool) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": FLOOR, "fill_ter": "t_dirt"})).unwrap();
    let mut w = World::new(spec.build(data).unwrap(), PLAYER).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    let calendar = Calendar::new(0, 12, 14).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_senses(calendar).unwrap();
    w.enable_settlement(calendar).unwrap();
    if mobile {
        w.enable_mobility(0).unwrap();
    }
    w
}

/// Older games never read `post_flags` and `deny_flags`. A record with
/// malformed ones still loads and works there, and new games refuse it.
#[test]
fn malformed_flags_stop_only_new_games() {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    let data = DATA.get_or_init(|| {
        Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_dirt","name":"d","symbol":".","move_cost":2,
                    "flags":["FLAT","TRANSPARENT"]},
                {"type":"terrain","id":"t_stone","name":"s","symbol":".","move_cost":2,
                    "flags":["FLAT","TRANSPARENT"]},
                {"type":"construction","id":"odd","group":"odd","time":"1 m",
                    "post_terrain":"t_stone","post_flags":null,"deny_flags":7}
            ])
            .to_string(),
        )
        .unwrap()
    });
    let mut old = open_game(data, older(), false);
    assert!(build(&mut old, "odd").unwrap().completed);
    let w = open_game(data, Some(Wave::CURRENT), false);
    assert_eq!(refusal(&w, "odd"), "unsupported construction");
}

/// A by-product group in the three states a catalog can give it.
fn grouped(entry: Option<Value>) -> &'static Catalog {
    let mut rows = json!([
        {"type":"terrain","id":"t_dirt","name":"d","symbol":".","move_cost":2,
            "flags":["FLAT","TRANSPARENT"]},
        {"type":"terrain","id":"t_stone","name":"s","symbol":".","move_cost":2,
            "flags":["FLAT","TRANSPARENT"]},
        {"type":"GENERIC","id":"plank","name":"plank","weight":"1 g","volume":"1 ml"},
        {"type":"item_group","id":"other","subtype":"collection","entries":[{"item":"plank"}]},
        {"type":"construction","id":"job","group":"job","time":"30 m",
            "post_terrain":"t_stone","byproducts":"scraps"}
    ]);
    if let Some(entry) = entry {
        rows.as_array_mut().unwrap().push(json!(
            {"type":"item_group","id":"scraps","subtype":"collection","entries":[entry]}
        ));
    }
    Box::leak(Box::new(Catalog::from_json(&rows.to_string()).unwrap()))
}

/// A job saved while its group is missing does not load with a catalog that
/// defines the group, whether CRT can make it or not: the job could else
/// never end. A list with absurd amounts is refused before the work.
#[test]
fn a_save_tells_a_missing_group_from_a_refused_one() {
    let mobile = |data| open_game(data, Some(Wave::CURRENT), true);
    let mut w = mobile(grouped(None));
    w.construct_for(
        SITE,
        "job",
        &BTreeMap::new(),
        &RecipeCatalog::default(),
        600 * 100,
    )
    .unwrap();
    let state = serde_json::from_value(saved(&w)).unwrap();
    let packaged = json!({"item":"plank","contents-item":"plank"});
    for entry in [json!({"item":"plank"}), packaged.clone()] {
        let mut other = mobile(grouped(Some(entry)));
        assert!(other.restore_snapshot(&state, |_| unreachable!()).is_err());
    }
    for entry in [packaged, json!({"item":"plank","count":2000000000})] {
        let w = open_game(grouped(Some(entry)), Some(Wave::CURRENT), false);
        assert_eq!(refusal(&w, "job"), "unsupported construction");
    }
}

/// FNV-1a, to pin long values.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The accepted constructions and their order, which recorded commands use,
/// are those of the release before this package.
#[test]
fn the_construction_list_is_the_released_one() {
    let ids: Vec<_> = real().constructions().map(|c| c.id.as_str()).collect();
    assert_eq!(fnv(ids.join("\n").as_bytes()), LIST);
}

/// A build in a game of 0.209.0 saves the same bytes as the code before this
/// package did. The value was recorded with that code.
#[test]
fn an_older_build_saves_what_it_saved_before() {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    let data = DATA.get_or_init(|| {
        Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_dirt","name":"d","symbol":".","move_cost":2,
                    "flags":["FLAT","TRANSPARENT"]},
                {"type":"terrain","id":"t_stone","name":"s","symbol":".","move_cost":2,
                    "flags":["FLAT","TRANSPARENT"]},
                {"type":"GENERIC","id":"plank","name":"plank","weight":"1 g","volume":"1 ml"},
                {"type":"construction","id":"job","group":"job","time":"30 m",
                    "post_terrain":"t_stone","byproducts":[{"item":"plank","count":2}],
                    "deny_flags":["FLAT"],"needs_diggable":true}
            ])
            .to_string(),
        )
        .unwrap()
    });
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": FLOOR, "fill_ter": "t_dirt"})).unwrap();
    let mut w = World::new(spec.build(data).unwrap(), PLAYER).unwrap();
    w.enable_wave(older().unwrap()).unwrap();
    let calendar = Calendar::new(0, 0, 14).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_senses(calendar).unwrap();
    w.enable_settlement(calendar).unwrap();
    w.place_item_by_id(p(3, 1), "plank", 1).unwrap();
    assert!(build(&mut w, "job").unwrap().completed);
    assert_eq!(fnv(&serde_json::to_vec(&saved(&w)).unwrap()), OLDER);
}

const LIST: u64 = 0x4c75198a038a0d22;
const OLDER: u64 = 0x76fcb427f501f5b;
