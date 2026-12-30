//! Switched-on tools: their power, their automatic switch-off, the weather and
//! their light. The numbers are those of the BN files.

use crt_core::{
    Action, Calendar, Catalog, MapSpec, NestDenial, Outcome, Point, Survivor, ToolEffect, ToolStop,
    UseDenial, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

const HERE: Point = Point { x: 1, y: 0 };
const BESIDE: Point = Point { x: 2, y: 0 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    })
}

/// A corridor at night, with `floor` under every square.
fn game(data: &'static Catalog, wave: Wave, floor: &str) -> World<'static> {
    world_at(data, wave, floor, 0)
}

/// The same corridor at `hour`.
fn world_at(data: &'static Catalog, wave: Wave, floor: &str, hour: u8) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["............"],"fill_ter":floor})).unwrap();
    let mut w = World::new(spec.build(data).unwrap(), HERE).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_senses(Calendar::new(0, hour, 30).unwrap())
        .unwrap();
    w
}

fn indoors() -> World<'static> {
    game(data(), Wave::CURRENT, "t_floor")
}

fn give(w: &mut World<'_>, id: &str) -> u64 {
    let item = w.place_single_by_id(BESIDE, id).unwrap();
    let outcome = w.apply(Action::Pickup(item));
    assert!(
        matches!(
            outcome,
            Outcome::PickedUp(_) | Outcome::Wielded(_) | Outcome::Worn(_)
        ),
        "{id}: {outcome:?}"
    );
    item
}

fn name<'a>(w: &'a World<'_>, id: u64) -> &'a str {
    w.item_id(w.instance(id).unwrap().kind)
}

fn action(w: &World<'_>, item: u64, key: &str) -> (usize, Option<UseDenial>) {
    let found = w.item_uses().into_iter().find(|it| {
        let def = w.item_definition(it.kind).unwrap();
        it.item == item && def.uses.keys().nth(it.slot).map(String::as_str) == Some(key)
    });
    let found = found.unwrap_or_else(|| panic!("{key} is not offered"));
    (found.slot, found.denial)
}

fn use_it(w: &mut World<'_>, item: u64, key: &str) {
    let (slot, _) = action(w, item, key);
    w.use_item(item, slot).unwrap();
}

fn wait(w: &mut World<'_>, seconds: u32) {
    w.advance_time(seconds * 100).unwrap();
}

/// Save, load into a fresh game of the same start and save again.
fn reload(w: &World<'static>, mut fresh: World<'static>) -> World<'static> {
    let saved = w.snapshot().unwrap();
    fresh
        .restore_snapshot(&saved, |_| unreachable!("one zone"))
        .unwrap();
    let text = |s| serde_json::to_string(s).unwrap();
    assert_eq!(text(&fresh.snapshot().unwrap()), text(&saved));
    fresh
}

/// A flashlight with `charges` in its cell, both carried.
fn flashlight(w: &mut World<'_>, charges: u32) -> (u64, u64) {
    let cell = w.place_single_by_id(BESIDE, "light_battery_cell").unwrap();
    w.set_initial_charge(cell, charges).unwrap();
    assert!(matches!(
        w.apply(Action::Pickup(cell)),
        Outcome::PickedUp(_)
    ));
    (give(w, "flashlight"), cell)
}

/// flashlight_on: LIGHT_300, 10 W, one charge paid. With three charges two are
/// left, so it goes out after 200 s. The cell is inside while it runs, and the
/// lamp lights from the floor as from the pack. A reload in the middle keeps
/// the time left.
#[test]
fn a_lamp_holds_its_cell_and_goes_out_with_it() {
    let fresh = indoors();
    let mut w = fresh.clone();
    let (lamp, cell) = flashlight(&mut w, 3);
    let far = Point { x: 6, y: 0 };
    let dark = w.light_at(far);
    assert!(dark < 10, "{dark}");
    let start = w.elapsed_moves() / 100;
    use_it(&mut w, lamp, "transform");
    assert_eq!(name(&w, lamp), "flashlight_on");
    assert!(w.tool_running(lamp));
    assert!(w.instance(cell).is_none(), "the cell is inside the lamp");
    assert_eq!(w.tool_seconds(lamp), Some(200));
    // BN `light_calc`: 300 / (5 e^0.19).
    assert_eq!(w.light_at(far), 49);

    wait(&mut w, 50);
    let mut w = reload(&w, fresh.clone());
    assert_eq!(w.tool_seconds(lamp), Some(150));
    wait(&mut w, 149);
    assert_eq!(name(&w, lamp), "flashlight_on");
    assert!(w.stopped_tools().is_empty());
    wait(&mut w, 1);
    assert_eq!(name(&w, lamp), "flashlight");
    assert!(!w.tool_running(lamp));
    assert_eq!(w.light_at(far), dark);
    assert_eq!(w.battery(cell).unwrap().charges, 0);
    let news = &w.stopped_tools()[0];
    assert_eq!(
        (news.item.as_str(), news.cause, news.turn),
        ("flashlight_on", ToolStop::Empty, start + 200)
    );
    reload(&w, fresh);
}

/// A lamp on the floor burns its own cell, shines there and leaves the cell
/// on the same square. Nobody is told.
#[test]
fn a_lamp_on_the_floor_keeps_burning() {
    let fresh = indoors();
    let mut w = fresh.clone();
    let (lamp, cell) = flashlight(&mut w, 2);
    use_it(&mut w, lamp, "transform");
    let drop = Action::Drop {
        id: lamp,
        count: 1,
        position: BESIDE,
    };
    assert!(matches!(w.apply(drop), Outcome::Dropped(_)));
    // The light is at the lamp, four squares from x = 6: 300 / (4 e^0.15).
    assert_eq!(w.light_at(Point { x: 6, y: 0 }), 64);
    let mut w = reload(&w, fresh.clone());
    // The one charge left lasts 100 s from the switch.
    let left = u32::try_from(w.tool_seconds(lamp).unwrap()).unwrap();
    assert!((90..=100).contains(&left), "{left}");
    wait(&mut w, left - 1);
    assert_eq!(name(&w, lamp), "flashlight_on");
    wait(&mut w, 1);
    assert_eq!(name(&w, lamp), "flashlight");
    assert_eq!(w.instance(cell).unwrap().position, Some(BESIDE));
    assert_eq!(w.battery(cell).unwrap().charges, 0);
    assert!(w.stopped_tools().is_empty());
    reload(&w, fresh);
}

/// A disposable cell fits the flashlight's 100 ml well. Turning the lamp on
/// must keep its full weight without taking another pocket's worth of space.
#[test]
fn a_loaded_flashlight_stays_the_same_size_when_switched_on() {
    let fresh = indoors();
    let mut w = fresh.clone();
    let lamp = give(&mut w, "flashlight");
    let cell = give(&mut w, "light_disposable_cell");
    w.load_tool_cell(lamp, cell).unwrap();
    let size = |w: &World| w.dimensions(w.instance(lamp).unwrap());
    assert_eq!(w.nested_dimensions(cell), Some((150_000, 100)));
    assert_eq!(size(&w), (350_000, 100));
    let before = w.load();
    use_it(&mut w, lamp, "transform");
    assert_eq!(w.running_charges(lamp), Some(299));
    assert!(w.nested_dimensions(cell).is_none());
    assert_eq!(size(&w), (350_000, 100));
    assert_eq!(w.load(), before);
    let mut w = reload(&w, fresh);
    assert_eq!(size(&w), (350_000, 100));
    assert_eq!(w.load(), before);
    use_it(&mut w, lamp, "transform");
    assert_eq!(w.load(), before);
    assert_eq!(w.removable_tool_cell(lamp).unwrap().0, cell);
    assert_eq!(w.nested_dimensions(cell), Some((150_000, 100)));
}

/// Fill a blazer's 500 ml pockets exactly. A loaded lamp still turns on,
/// while a borrowed battery reserves the room it needs on return.
#[test]
fn switching_a_light_in_full_pockets_keeps_the_load() {
    let mut fresh = indoors();
    fresh.set_manual_pickup(true);
    for loaded in [false, true] {
        let mut w = fresh.clone();
        wear(&mut w, "blazer");
        let lamp = give(&mut w, "flashlight");
        let cell = give(&mut w, "light_disposable_cell");
        if loaded {
            w.load_tool_cell(lamp, cell).unwrap();
        }
        let spares = if loaded { 4 } else { 3 };
        for _ in 0..spares {
            give(&mut w, "light_disposable_cell");
        }
        let full = w.load();
        assert_eq!((full.volume_ml, full.storage_ml), (500, 500));
        use_it(&mut w, lamp, "transform");
        let mut w = reload(&w, fresh.clone());
        assert_eq!(w.load(), full);
        assert!(!w.load().can_store(0, 1, false));
        use_it(&mut w, lamp, "transform");
        assert_eq!(w.load(), full);
        assert_eq!(w.instance(cell).is_none(), loaded);
        assert_eq!(w.battery(cell).unwrap().charges, 299);
    }
}

/// Reload a flashlight by hand, save while it shines, then switch it off.
/// Only an explicit unload should return the same 299-charge cell to the bag.
#[test]
fn switching_off_keeps_the_loaded_cell_until_unload() {
    let fresh = indoors();
    let mut w = fresh.clone();
    let lamp = give(&mut w, "flashlight");
    let cell = give(&mut w, "light_disposable_cell");
    w.update_item_state(cell, |state| {
        state.vars.insert("item_label".into(), "my cell".into());
    })
    .unwrap();
    w.load_tool_cell(lamp, cell).unwrap();
    assert_eq!(w.removable_tool_cell(lamp).unwrap().0, cell);
    assert_eq!(w.battery(cell).unwrap().charges, 300);
    use_it(&mut w, lamp, "transform");
    assert_eq!(w.running_charges(lamp), Some(299));
    assert!(w
        .update_item_state(lamp, |s| s.loaded_cell = false)
        .is_err());
    let mut w = reload(&w, fresh.clone());
    use_it(&mut w, lamp, "transform");
    assert_eq!(name(&w, lamp), "flashlight");
    assert!(
        w.instance(cell).is_none(),
        "switching off unloaded the cell"
    );
    let mut w = reload(&w, fresh.clone());
    assert_eq!(w.removable_tool_cell(lamp).unwrap().0, cell);
    assert_eq!(w.battery(cell).unwrap().charges, 299);
    w.unload_tool_cell(lamp).unwrap();
    let w = reload(&w, fresh);
    assert_eq!(w.instance(cell).unwrap().position, None);
    assert_eq!(w.battery(cell).unwrap().charges, 299);
    assert_eq!(w.item_state(cell).unwrap().label(), Some("my cell"));
    assert!(w.removable_tool_cell(lamp).is_none());
}

/// Let a loaded flashlight run dry on the floor. The exhausted battery
/// should remain in the lamp across a save, even with a spare in the bag.
#[test]
fn a_loaded_cell_runs_dry_inside_the_dropped_lamp() {
    let fresh = indoors();
    let mut w = fresh.clone();
    let (lamp, cell) = flashlight(&mut w, 2);
    w.load_tool_cell(lamp, cell).unwrap();
    let spare = give(&mut w, "light_disposable_cell");
    use_it(&mut w, lamp, "transform");
    assert_eq!(w.running_charges(lamp), Some(1));
    w.apply(Action::Drop {
        id: lamp,
        count: 1,
        position: BESIDE,
    });
    let mut w = reload(&w, fresh.clone());
    wait(&mut w, 100);
    let w = reload(&w, fresh);
    assert_eq!(w.instance(lamp).unwrap().position, Some(BESIDE));
    assert_eq!(name(&w, lamp), "flashlight");
    assert_eq!(w.removable_tool_cell(lamp).unwrap().0, cell);
    assert!(w.instance(cell).is_none());
    assert_eq!(w.battery(cell).unwrap().charges, 0);
    assert_eq!(w.battery(spare).unwrap().charges, 300);
}

/// An empty installed cell stays put. Only the loose spare that actually
/// powered the lamp should return to the bag, even after reloading.
#[test]
fn a_borrowed_cell_does_not_replace_an_empty_loaded_one() {
    let fresh = indoors();
    let mut w = fresh.clone();
    let (lamp, cell) = flashlight(&mut w, 0);
    w.load_tool_cell(lamp, cell).unwrap();
    let spare = give(&mut w, "light_disposable_cell");
    let before = w.load();
    use_it(&mut w, lamp, "transform");
    assert_eq!(w.running_charges(lamp), Some(299));
    // The empty cell occupies the well. Only the borrowed spare adds bulk.
    assert_eq!(w.dimensions(w.instance(lamp).unwrap()), (500_000, 200));
    assert_eq!(w.load(), before);
    let mut w = reload(&w, fresh.clone());
    use_it(&mut w, lamp, "transform");
    let w = reload(&w, fresh);
    assert_eq!(w.removable_tool_cell(lamp).unwrap().0, cell);
    assert_eq!(w.nested(lamp).count(), 1);
    assert_eq!(w.battery(cell).unwrap().charges, 0);
    assert_eq!(w.instance(spare).unwrap().position, None);
    assert_eq!(w.battery(spare).unwrap().charges, 299);
}

/// Switching off returns a borrowed cell. A long wait and many short ones end alike.
#[test]
fn a_switch_returns_the_cell_and_waits_add_up() {
    let fresh = indoors();
    let mut w = fresh.clone();
    let (lamp, cell) = flashlight(&mut w, 100);
    use_it(&mut w, lamp, "transform");
    let mut parts = w.clone();
    wait(&mut w, 250);
    for _ in 0..50 {
        wait(&mut parts, 5);
    }
    // One charge paid, two drawn in 250 s at 10 W.
    for w in [&mut w, &mut parts] {
        use_it(w, lamp, "transform");
        assert_eq!(name(w, lamp), "flashlight");
        assert!(w.removable_tool_cell(lamp).is_none());
        assert_eq!(w.instance(cell).unwrap().position, None);
        let left = w.battery(cell).unwrap().charges;
        assert!(left == 97 || left == 96, "{left}");
    }
    let text = |w: &World<'_>| serde_json::to_string(&w.snapshot().unwrap()).unwrap();
    assert_eq!(text(&w), text(&parts));
}

/// handflare_lit: 300 charges, one every 6 s, LIGHT_240 with CHARGEDIM. With
/// ten charges left it shines 240 * 10 * 5 / 300 = 40 and dies on second 61.
#[test]
fn a_flare_dims_and_becomes_scrap() {
    let fresh = indoors();
    let mut w = fresh.clone();
    let flare = w.place_single_by_id(BESIDE, "handflare").unwrap();
    w.set_initial_charge(flare, 10).unwrap();
    assert!(matches!(
        w.apply(Action::Pickup(flare)),
        Outcome::PickedUp(_)
    ));
    use_it(&mut w, flare, "transform");
    let far = Point { x: 3, y: 0 };
    // 40 / (2 e^0.08).
    assert_eq!(w.light_at(far), 18);
    wait(&mut w, 30);
    let mut w = reload(&w, fresh.clone());
    assert_eq!(w.tool_seconds(flare), Some(31));
    wait(&mut w, 31);
    assert_eq!(name(&w, flare), "handflare_dead");
    assert!(w.item_state(flare).is_none());
    reload(&w, fresh);
}

/// What runs with an effect that CRT does not have is listed with its reason
/// and changes nothing.
#[test]
fn missing_effects_are_refused_with_their_reason() {
    let mut w = indoors();
    for (id, key, effect) in [
        ("smart_phone", "music_player", ToolEffect::Music),
        ("chainsaw_off", "transform", ToolEffect::Saw),
    ] {
        let item = give(&mut w, id);
        let (slot, denial) = action(&w, item, key);
        assert_eq!(denial, Some(UseDenial::Unsupported(effect)), "{id}");
        let before = serde_json::to_string(&w.snapshot().unwrap()).unwrap();
        assert!(w.use_item(item, slot).is_err());
        let after = serde_json::to_string(&w.snapshot().unwrap()).unwrap();
        assert_eq!(before, after);
        let drop = Action::Drop {
            id: item,
            count: 1,
            position: BESIDE,
        };
        w.apply(drop);
    }
}

/// A campaign of an earlier wave still refuses a transformation that leaves
/// the tool running, and keeps its save.
#[test]
fn an_earlier_campaign_does_not_switch_lamps_on() {
    let wave = Wave::of_release("0.209.0").unwrap();
    let fresh = game(data(), wave, "t_floor");
    let mut w = fresh.clone();
    let (lamp, _) = flashlight(&mut w, 3);
    assert!(w.item_uses().iter().all(|it| it.item != lamp));
    wait(&mut w, 300);
    assert!(w.stopped_tools().is_empty());
    reload(&w, fresh);
}

fn weather_seed(floor: &str, wanted: fn(u8, u16) -> bool) -> (u64, World<'static>) {
    let calendar = Calendar::new(0, 12, 30).unwrap();
    let seed = (0..20_000)
        .find(|&seed| {
            (0..400).step_by(50).all(|second| {
                let weather = data().weather_at(calendar, seed, second * 100);
                wanted(weather.precipitation, weather.wind_kmh)
            })
        })
        .expect("such weather");
    let mut w = world_at(data(), Wave::CURRENT, floor, 12);
    w.enable_environment(calendar, seed).unwrap();
    (seed, w)
}

/// Something that burns in the pack. It is no running tool.
fn fire(w: &mut World<'_>) {
    give(w, "torch_lit");
}

fn candle(w: &mut World<'_>) -> u64 {
    fire(w);
    let candle = give(w, "candle");
    use_it(w, candle, "transform");
    assert_eq!(name(w, candle), "candle_lit");
    candle
}

/// Wind above 8 km/h blows a carried candle out in the open. It becomes a
/// candle again with its charges, one of which paid for the light. Under a
/// roof it stays lit.
#[test]
fn wind_blows_a_candle_out_only_in_the_open() {
    for (floor, lit) in [("t_dirt", false), ("t_floor", true)] {
        let (_, fresh) = weather_seed(floor, |rain, wind| rain == 0 && wind > 8);
        let mut w = fresh.clone();
        let candle = candle(&mut w);
        wait(&mut w, 1);
        assert_eq!(name(&w, candle) == "candle_lit", lit, "{floor}");
        if !lit {
            assert_eq!(w.tool_charges(candle), Some(99));
            assert_eq!(w.stopped_tools()[0].cause, ToolStop::Wind);
        }
        reload(&w, fresh);
    }
}

/// Heavy rain puts a torch out on one of its seconds, and a rained-on torch is
/// spent. The same long and short waits end it on the same second.
#[test]
fn rain_spends_a_torch() {
    let (_, fresh) = weather_seed("t_dirt", |rain, _| rain >= 3);
    let mut w = fresh.clone();
    fire(&mut w);
    let torch = give(&mut w, "torch");
    use_it(&mut w, torch, "transform");
    let mut parts = w.clone();
    wait(&mut w, 390);
    for _ in 0..39 {
        wait(&mut parts, 10);
    }
    assert_eq!(name(&w, torch), "torch_done");
    let news = &w.stopped_tools()[0];
    assert_eq!(news.cause, ToolStop::Rain);
    assert_eq!(w.stopped_tools(), parts.stopped_tools());
    reload(&w, fresh);
}

/// A made-up set, because the pieces of BN need a UPS. The suit burns one
/// charge every 5 s, the lamp part follows it.
fn set() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let piece = |id: &str, flags: Value, more: Value| {
            let mut row = json!({"type": "TOOL_ARMOR", "id": id, "name": id, "weight": "100 g",
                "volume": "100 ml", "symbol": "[", "covers": ["torso"], "coverage": 50,
                "material_thickness": 1, "material": "steel", "flags": flags});
            row.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            row
        };
        let main = |target: &str, off: bool| {
            json!({"type": "set_transform", "target": target, "flag": "PART",
                "turn_off": off, "active": !off})
        };
        let part = |target: &str, off: bool| {
            json!({"type": "set_transformed", "target": target, "active": !off,
                "dependencies": "MAIN"})
        };
        let rows = json!([
            {"type": "terrain", "id": "t_floor", "name": "floor", "move_cost": 2,
             "symbol": ".", "flags": ["TRANSPARENT", "INDOORS"]},
            piece("suit", json!(["RAD_PROOF", "MAIN"]),
                json!({"max_charges": 3, "initial_charges": 3,
                    "use_action": main("suit_on", false)})),
            piece("suit_on", json!(["RAD_PROOF", "MAIN"]),
                json!({"max_charges": 3, "turns_per_charge": 5, "revert_to": "suit",
                    "use_action": main("suit", true)})),
            piece("mask", json!(["RAD_PROOF", "SKINTIGHT", "PART"]),
                json!({"use_action": part("mask_on", false)})),
            piece("mask_on", json!(["RAD_PROOF", "SKINTIGHT", "PART"]),
                json!({"use_action": part("mask", true)})),
            // A part with its own power, and a garment that takes the place of
            // the mask.
            piece("hood", json!(["RAD_PROOF", "OUTER", "PART"]),
                json!({"max_charges": 50, "initial_charges": 50,
                    "use_action": part("hood_on", false)})),
            piece("hood_on", json!(["RAD_PROOF", "OUTER", "PART"]),
                json!({"max_charges": 50, "turns_per_charge": 1,
                    "revert_to": "hood", "use_action": part("hood", true)})),
            piece("scarf", json!(["RAD_PROOF", "SKINTIGHT"]), json!({})),
        ]);
        Catalog::from_json(&rows.to_string()).unwrap()
    })
}

fn wear(w: &mut World<'_>, id: &str) -> u64 {
    let item = give(w, id);
    if !w.instance(item).unwrap().equipped {
        let outcome = w.apply(Action::ToggleInstance(item));
        assert!(matches!(outcome, Outcome::Worn(_)), "{id}: {outcome:?}");
    }
    item
}

/// set_transform switches the worn parts with the main piece, both ways. A
/// restricted part cannot be switched by itself. The last charge of the suit
/// takes the part with it, and taking the suit off switches the part off.
#[test]
fn a_set_switches_together() {
    let mut fresh = game(set(), Wave::CURRENT, "t_floor");
    fresh
        .enable_environment(Calendar::new(0, 0, 30).unwrap(), 42)
        .unwrap();
    fresh.enable_radiation(0).unwrap();
    let mut w = fresh.clone();
    let suit = wear(&mut w, "suit");
    let mask = wear(&mut w, "mask");
    let (_, denial) = action(&w, mask, "set_transformed");
    assert_eq!(denial, Some(UseDenial::MainPiece));
    use_it(&mut w, suit, "set_transform");
    assert_eq!((name(&w, suit), name(&w, mask)), ("suit_on", "mask_on"));
    assert!(w.tool_running(suit) && w.tool_running(mask));
    let mut off = w.clone();
    use_it(&mut off, suit, "set_transform");
    assert_eq!((name(&off, suit), name(&off, mask)), ("suit", "mask"));

    wait(&mut w, 10);
    let mut w = reload(&w, fresh.clone());
    // Three charges, one each 5 s: the last one goes on second 16.
    wait(&mut w, 5);
    assert_eq!(name(&w, mask), "mask_on");
    wait(&mut w, 1);
    assert_eq!((name(&w, suit), name(&w, mask)), ("suit", "mask"));

    let mut w = fresh.clone();
    let suit = wear(&mut w, "suit");
    let mask = wear(&mut w, "mask");
    use_it(&mut w, suit, "set_transform");
    w.apply(Action::ToggleInstance(suit));
    wait(&mut w, 1);
    assert_eq!(name(&w, mask), "mask");
    reload(&w, fresh);
}

/// A restored game refuses a running state that play cannot make.
#[test]
fn a_changed_running_state_does_not_load() {
    let fresh = indoors();
    let mut w = fresh.clone();
    let (lamp, _) = flashlight(&mut w, 3);
    // A spare cell keeps the kinds of the save the same without the inner one.
    let spare = w.place_single_by_id(BESIDE, "light_battery_cell").unwrap();
    w.apply(Action::Pickup(spare));
    use_it(&mut w, lamp, "transform");
    let good = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let refused = |saved: Value| {
        let parsed = serde_json::from_value(saved).expect("still a snapshot");
        fresh
            .clone()
            .restore_snapshot(&parsed, |_| unreachable!("one zone"))
            .is_err()
    };
    let text = good.to_string();
    assert!(text.contains(r#""running":0"#));
    let changed = text.replace(r#""running":0"#, r#""running":1000000"#);
    assert!(refused(serde_json::from_str(&changed).unwrap()));

    let mut lost = good.clone();
    assert_eq!(remove_key(&mut lost, "magazine"), 1);
    assert!(refused(lost));

    let flare = give(&mut w, "handflare");
    use_it(&mut w, flare, "transform");
    let mut forged = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert!(!refused(forged.clone()));
    let carried = forged["inventory"]["carried"].as_array_mut().unwrap();
    let row = carried
        .iter_mut()
        .find(|r| r["object"]["id"] == flare)
        .unwrap();
    row["object"]["native"]["loaded_cell"] = json!(true);
    assert!(refused(forged));
}

/// Earlier running saves do not record where the battery came from. Remove
/// that information and check that stopping still returns the original cell.
#[test]
fn a_running_save_without_cell_origin_keeps_its_old_behavior() {
    let fresh = indoors();
    let mut w = fresh.clone();
    let (lamp, cell) = flashlight(&mut w, 3);
    w.load_tool_cell(lamp, cell).unwrap();
    use_it(&mut w, lamp, "transform");
    let mut old = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert_eq!(remove_key(&mut old, "loaded_cell"), 1);
    let mut w = fresh;
    w.restore_snapshot(
        &serde_json::from_value(old.clone()).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!(serde_json::to_value(w.snapshot().unwrap()).unwrap(), old);
    // The old save reserves room for the loose cell that will return.
    assert_eq!(w.dimensions(w.instance(lamp).unwrap()), (350_000, 200));
    use_it(&mut w, lamp, "transform");
    assert_eq!(w.instance(cell).unwrap().position, None);
    assert_eq!(w.battery(cell).unwrap().charges, 2);
    assert!(w.removable_tool_cell(lamp).is_none());
}

/// Removes every member `key` and says how many there were.
fn remove_key(value: &mut Value, key: &str) -> usize {
    match value {
        Value::Object(map) => {
            let here = usize::from(map.remove(key).is_some());
            here + map.values_mut().map(|v| remove_key(v, key)).sum::<usize>()
        }
        Value::Array(list) => list.iter_mut().map(|v| remove_key(v, key)).sum(),
        _ => 0,
    }
}

/// News of a tool that went out must be news that play can make. The lamp runs
/// out and leaves one line, then the line is changed and the save is refused.
#[test]
fn impossible_tool_news_does_not_load() {
    let fresh = indoors();
    let mut w = fresh.clone();
    let (lamp, _) = flashlight(&mut w, 2);
    use_it(&mut w, lamp, "transform");
    wait(&mut w, 200);
    assert_eq!(w.stopped_tools().len(), 1);
    let text = serde_json::to_string(&w.snapshot().unwrap()).unwrap();
    reload(&w, fresh.clone());
    let turn = w.stopped_tools()[0].turn;
    let line = format!(r#""turn":{turn},"item":"flashlight_on","cause":"Empty""#);
    assert!(text.contains(&line), "{line}");
    for wrong in [
        line.replace("flashlight_on", "flashlight"),
        line.replace("flashlight_on", "chainsaw_on"),
        line.replace(r#""Empty""#, r#""Wind""#),
        line.replace(&format!(r#""turn":{turn}"#), r#""turn":0"#),
    ] {
        let changed = serde_json::from_str(&text.replace(&line, &wrong)).unwrap();
        let loaded = fresh
            .clone()
            .restore_snapshot(&changed, |_| unreachable!("one zone"));
        assert!(loaded.is_err(), "{wrong}");
    }
}

fn a_set() -> World<'static> {
    let mut w = game(set(), Wave::CURRENT, "t_floor");
    w.enable_environment(Calendar::new(0, 0, 30).unwrap(), 42)
        .unwrap();
    w.enable_radiation(0).unwrap();
    w
}

/// A running part that is dropped or taken off goes off while the survivor
/// still has it, as BN item::on_takeoff does. Another garment on its layer
/// goes over it and leaves it running.
#[test]
fn a_part_that_leaves_the_body_goes_off() {
    let fresh = a_set();
    let mut w = fresh.clone();
    let suit = wear(&mut w, "suit");
    let mask = wear(&mut w, "mask");
    use_it(&mut w, suit, "set_transform");
    let mut replaced = w.clone();
    let drop = Action::Drop {
        id: mask,
        count: 1,
        position: BESIDE,
    };
    let outcome = w.apply(drop);
    assert!(matches!(outcome, Outcome::Dropped(_)), "{outcome:?}");
    assert_eq!(name(&w, mask), "mask");
    assert!(!w.tool_running(mask));
    assert_eq!(w.instance(mask).unwrap().position, Some(BESIDE));
    let mut w = reload(&w, fresh.clone());
    assert!(matches!(
        w.apply(Action::Pickup(mask)),
        Outcome::PickedUp(_)
    ));
    reload(&w, fresh.clone());

    let scarf = give(&mut replaced, "scarf");
    if !replaced.instance(scarf).unwrap().equipped {
        let outcome = replaced.apply(Action::ToggleInstance(scarf));
        assert!(matches!(outcome, Outcome::Worn(_)), "{outcome:?}");
    }
    assert!(replaced.instance(mask).unwrap().equipped && replaced.tool_running(mask));
    let outcome = replaced.apply(Action::ToggleInstance(mask));
    assert!(matches!(outcome, Outcome::Removed(_)), "{outcome:?}");
    assert!(!replaced.instance(mask).unwrap().equipped);
    assert_eq!(name(&replaced, mask), "mask");
    assert!(!replaced.tool_running(mask));
    reload(&replaced, fresh);
}

/// A part with its own power pays for the same seconds in one long wait as in
/// many short ones, also in the second in which the main piece runs out.
#[test]
fn a_set_part_pays_alike_in_long_and_short_waits() {
    let fresh = a_set();
    let mut w = fresh.clone();
    let suit = wear(&mut w, "suit");
    let hood = wear(&mut w, "hood");
    use_it(&mut w, suit, "set_transform");
    assert!(w.tool_running(hood));
    let mut short = w.clone();
    wait(&mut w, 30);
    for _ in 0..30 {
        wait(&mut short, 1);
    }
    assert_eq!(name(&w, hood), "hood");
    let text = |w: &World<'_>| serde_json::to_string(&w.snapshot().unwrap()).unwrap();
    assert_eq!(text(&w), text(&short));
    reload(&w, fresh);
}

/// A main piece that runs out on the ground has no carrier, so BN leaves the
/// worn parts alone. They follow the main piece that the survivor wears.
#[test]
fn a_main_piece_on_the_floor_leaves_the_parts_alone() {
    let fresh = a_set();
    let mut w = fresh.clone();
    let first = wear(&mut w, "suit");
    let mask = wear(&mut w, "mask");
    use_it(&mut w, first, "set_transform");
    let drop = Action::Drop {
        id: first,
        count: 1,
        position: BESIDE,
    };
    assert!(matches!(w.apply(drop), Outcome::Dropped(_)));
    wait(&mut w, 10);
    let second = wear(&mut w, "suit");
    use_it(&mut w, second, "set_transform");
    let left = u32::try_from(w.tool_seconds(first).unwrap()).unwrap();
    wait(&mut w, left);
    assert!(!w.tool_running(first));
    assert!(w.tool_running(second));
    assert_eq!(name(&w, mask), "mask_on");
    reload(&w, fresh);
}

/// A candle that lies in shallow water is out at once. Water reaches no
/// candle that lies on dry ground.
#[test]
fn water_puts_out_a_candle_on_the_floor() {
    static MAP: OnceLock<MapSpec> = OnceLock::new();
    let spec = MAP.get_or_init(|| {
        serde_json::from_value(json!({"rows":["..~."],"fill_ter":"t_floor",
            "terrain":{"~":"t_water_sh"}}))
        .unwrap()
    });
    let mut fresh = World::new(spec.build(data()).unwrap(), HERE).unwrap();
    fresh.enable_wave(Wave::CURRENT).unwrap();
    fresh.set_survivor(Survivor::new(data())).unwrap();
    fresh.enable_injuries().unwrap();
    fresh.enable_combat().unwrap();
    for (position, lit) in [(BESIDE, false), (Point { x: 0, y: 0 }, true)] {
        let mut w = fresh.clone();
        let candle = candle(&mut w);
        let drop = Action::Drop {
            id: candle,
            count: 1,
            position,
        };
        assert!(matches!(w.apply(drop), Outcome::Dropped(_)));
        wait(&mut w, 2);
        assert_eq!(name(&w, candle) == "candle_lit", lit, "{position:?}");
        reload(&w, fresh.clone());
    }
}

/// A lamp in a vehicle burns there and leaves its cell in the same hold, and
/// the game loads again while it burns and after it.
#[test]
fn a_lamp_in_a_vehicle_keeps_its_cell_in_the_hold() {
    let spec = || -> MapSpec {
        serde_json::from_value(json!({"rows":vec![".".repeat(30);30],"fill_ter":"t_pavement"}))
            .unwrap()
    };
    let calendar = Calendar::new(45, 0, 30).unwrap();
    let start = || {
        let map = spec().build(data()).unwrap();
        let mut w = World::new(map, Point { x: 9, y: 9 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_environment(calendar, 42).unwrap();
        w.enable_vehicles(data().vehicle_catalog().unwrap(), calendar)
            .unwrap();
        w
    };
    let mut fresh = start();
    fresh
        .spawn_vehicle(
            "ice_cream_cart",
            Point { x: 10, y: 10 },
            crt_core::Direction::East,
            0,
        )
        .unwrap();
    let mut w = fresh.clone();
    let cell = w
        .give_starting_item(data().item_kind("light_battery_cell").unwrap())
        .unwrap();
    w.set_initial_charge(cell, 2).unwrap();
    let lamp = w
        .give_starting_item(data().item_kind("flashlight").unwrap())
        .unwrap();
    use_it(&mut w, lamp, "transform");
    w.vehicle_action(1, crt_core::vehicles::VehicleAction::Store(lamp))
        .unwrap();
    let load = |w: &World<'static>| {
        let saved = w.snapshot().unwrap();
        let mut copy = start();
        copy.restore_snapshot(&saved, |_| Ok(start())).unwrap();
        assert_eq!(
            serde_json::to_string(&copy.snapshot().unwrap()).unwrap(),
            serde_json::to_string(&saved).unwrap()
        );
    };
    assert!(w.tool_running(lamp));
    load(&w);
    wait(&mut w, 100);
    assert!(!w.tool_running(lamp));
    let hold = &w.vehicle(1).unwrap().cargo;
    assert!(hold.contains(&lamp) && hold.contains(&cell), "{hold:?}");
    assert_eq!(
        w.item_id(w.cargo_item(cell).unwrap().kind),
        "light_battery_cell"
    );
    load(&w);
}

/// BN switches a restricted part on in item::on_wear only. Picked up into the
/// pack it stays off while the main piece runs; putting it on switches it on and
/// taking it off switches it off.
#[test]
fn a_part_follows_its_set_only_when_worn() {
    let mut fresh = game(set(), Wave::CURRENT, "t_floor");
    fresh
        .enable_environment(Calendar::new(0, 0, 30).unwrap(), 42)
        .unwrap();
    fresh.enable_radiation(0).unwrap();
    let mut w = fresh.clone();
    let suit = wear(&mut w, "suit");
    use_it(&mut w, suit, "set_transform");
    let mask = w.place_single_by_id(BESIDE, "mask").unwrap();
    let outcome = w.apply(Action::Pickup(mask));
    assert!(matches!(outcome, Outcome::PickedUp(_)), "{outcome:?}");
    assert_eq!(name(&w, mask), "mask");
    assert!(!w.tool_running(mask));
    let outcome = w.apply(Action::ToggleInstance(mask));
    assert!(matches!(outcome, Outcome::Worn(_)), "{outcome:?}");
    assert_eq!(name(&w, mask), "mask_on");
    assert!(w.tool_running(mask));
    let outcome = w.apply(Action::ToggleInstance(mask));
    assert!(matches!(outcome, Outcome::Removed(_)), "{outcome:?}");
    assert_eq!(name(&w, mask), "mask");
    assert!(!w.tool_running(mask));
}

/// The oil lamp is put out by water and not by wind. It is the lamp of the
/// flame rule: in shallow water on the floor it is off within a second, on dry
/// ground it burns on.
#[test]
fn water_puts_out_an_oil_lamp() {
    static MAP: OnceLock<MapSpec> = OnceLock::new();
    let spec = MAP.get_or_init(|| {
        serde_json::from_value(json!({"rows":["..~."],"fill_ter":"t_floor",
            "terrain":{"~":"t_water_sh"}}))
        .unwrap()
    });
    let mut fresh = World::new(spec.build(data()).unwrap(), HERE).unwrap();
    fresh.enable_wave(Wave::CURRENT).unwrap();
    fresh.set_survivor(Survivor::new(data())).unwrap();
    fresh.enable_injuries().unwrap();
    fresh.enable_combat().unwrap();
    for (position, lit) in [(BESIDE, false), (Point { x: 0, y: 0 }, true)] {
        let mut w = fresh.clone();
        let lamp = w.place_single_by_id(BESIDE, "oil_lamp").unwrap();
        w.set_initial_charge(lamp, 10).unwrap();
        fire(&mut w);
        w.apply(Action::Pickup(lamp));
        use_it(&mut w, lamp, "transform");
        assert_eq!(name(&w, lamp), "oil_lamp_on");
        let drop = Action::Drop {
            id: lamp,
            count: 1,
            position,
        };
        assert!(matches!(w.apply(drop), Outcome::Dropped(_)));
        wait(&mut w, 2);
        assert_eq!(name(&w, lamp) == "oil_lamp_on", lit, "{position:?}");
        reload(&w, fresh.clone());
    }
}

/// A lamp without a power rule shines from an open cargo part as it does from
/// the floor. BN lights every item of a part without COVERED.
#[test]
fn a_fixed_lamp_shines_from_open_cargo() {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":vec![".".repeat(30);30],"fill_ter":"t_pavement"}))
            .unwrap();
    let calendar = Calendar::new(45, 0, 30).unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), Point { x: 9, y: 9 }).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_senses(calendar).unwrap();
    w.enable_environment(calendar, 42).unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), calendar)
        .unwrap();
    w.spawn_vehicle(
        "shopping_cart",
        Point { x: 10, y: 10 },
        crt_core::Direction::East,
        0,
    )
    .unwrap();
    let far = Point { x: 16, y: 10 };
    let dark = w.light_at(far);
    let lamp = w
        .give_starting_item(data().item_kind("wearable_atomic_light").unwrap())
        .unwrap();
    let held = w.light_at(far);
    assert!(held > dark, "{held} {dark}");
    w.vehicle_action(1, crt_core::vehicles::VehicleAction::Store(lamp))
        .unwrap();
    assert!(w.light_at(far) > dark, "{} {dark}", w.light_at(far));
}

/// A lamp that shone inside a container would neither burn its cell nor give
/// light, so a player switches it off first, and no save holds one there. Put
/// a running lamp into a sack, then the same lamp when it is off, and move
/// the record of the running lamp into the sack by hand.
#[test]
fn a_running_lamp_stays_out_of_a_container() {
    let fresh = indoors();
    let mut w = fresh.clone();
    let (lamp, _) = flashlight(&mut w, 100);
    let sack = give(&mut w, "bag_canvas");
    use_it(&mut w, lamp, "transform");
    assert_eq!(w.put_in_preview(lamp, sack), Err(NestDenial::Running));
    assert!(w.put_in(lamp, sack).is_err());

    let mut forged = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let inner = take_record(&mut forged, lamp).expect("lamp");
    find_record(&mut forged, sack).expect("sack")["contents"] = json!([inner]);
    let error = fresh
        .clone()
        .restore_snapshot(&serde_json::from_value(forged).unwrap(), |_| unreachable!())
        .unwrap_err();
    let text = format!("{error:#}");
    assert!(text.contains("running tool cannot be inside"), "{text}");

    use_it(&mut w, lamp, "transform");
    w.put_in(lamp, sack).unwrap();
    let w = reload(&w, fresh);
    assert_eq!(w.nested(sack).map(|it| it.id).collect::<Vec<_>>(), [lamp]);
}

/// The record of the item `id` anywhere in a save.
fn find_record(value: &mut Value, id: u64) -> Option<&mut Value> {
    if value["object"]["id"] == json!(id) {
        return Some(value);
    }
    match value {
        Value::Array(list) => list.iter_mut().find_map(|v| find_record(v, id)),
        Value::Object(map) => map.values_mut().find_map(|v| find_record(v, id)),
        _ => None,
    }
}

/// Take the record of the item `id` out of its list.
fn take_record(value: &mut Value, id: u64) -> Option<Value> {
    match value {
        Value::Array(list) => {
            let at = list.iter().position(|v| v["object"]["id"] == json!(id));
            match at {
                Some(at) => Some(list.remove(at)),
                None => list.iter_mut().find_map(|v| take_record(v, id)),
            }
        }
        Value::Object(map) => map.values_mut().find_map(|v| take_record(v, id)),
        _ => None,
    }
}
