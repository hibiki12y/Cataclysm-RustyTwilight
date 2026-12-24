//! Pocket, hood and collar bonus warmth, `RAINPROOF` rain blocking, and
//! non-Lua mutation climate traits (`wet_protection` and `bodytemp_modifiers`).

use crt_core::{
    Action, Calendar, Catalog, MapSpec, Outcome, Point, Survivor,
    ThermalPart::{self, *},
    Wave, World,
};
use serde_json::json;
use std::path::Path;

const MIN: u32 = 6000;

fn catalog(temp: i16, rain: bool) -> Catalog {
    let weather = if rain { "downpour" } else { "clear" };
    Catalog::from_json(
        &json!([
            {"type":"terrain","id":"t_dirt","name":"soil","move_cost":2,"symbol":".","flags":["TRANSPARENT"]},
            {"type":"terrain","id":"t_water_dp","copy-from":"t_dirt","flags":["TRANSPARENT","SWIMMABLE","DEEP_WATER"]},
            {"type":"base_weather","id":"default","spring_temp":temp,"summer_temp":temp,"autumn_temp":temp,"winter_temp":temp,
             "base_wind":"0 km/h","base_wind_season_variation":100,"temperature_noise_amplitude":0,"temperature_daily_amplitude":0,
             "weather_types":[weather]},
            {"type":"weather_type","id":"downpour","precip":"heavy","rains":true},
            {"type":"weather_type","id":"clear","precip":"none"},
            {"type":"material","id":"cloth","chip_resist":2,"wind_resist":50,"warmth_when_wet":0.5},
            {"type":"ARMOR","id":"parka","name":"parka","weight":"500 g","volume":"2 L","material_thickness":3,
             "covers":["torso"],"material":"cloth","coverage":100,"warmth":30,"flags":["POCKETS","HOOD","COLLAR"]},
            {"type":"ARMOR","id":"light_hoodie","name":"hoodie","weight":"300 g","volume":"1 L","material_thickness":2,
             "covers":["arms"],"material":"cloth","coverage":100,"warmth":15,"flags":["POCKETS","HOOD"]},
            {"type":"ARMOR","id":"heavy_helm","name":"helm","weight":"400 g","volume":"1 L","material_thickness":3,
             "covers":["head"],"material":"cloth","coverage":100,"warmth":5,"encumbrance":10},
            {"type":"ARMOR","id":"heavy_mask","name":"mask","weight":"100 g","volume":"200 ml","material_thickness":2,
             "covers":["mouth"],"material":"cloth","coverage":100,"warmth":5,"encumbrance":10},
            {"type":"ARMOR","id":"poncho","name":"poncho","weight":"200 g","volume":"500 ml","material_thickness":1,
             "covers":["torso"],"material":"cloth","coverage":100,"warmth":5,"flags":["RAINPROOF"]},
            {"type":"GENERIC","id":"pebble","name":"pebble","weight":"10 g","volume":"100 ml","bashing":1},
            {"type":"GENERIC","id":"brick","name":"brick","weight":"500 g","volume":"600 ml","bashing":5}
        ])
        .to_string(),
    )
    .unwrap()
}

fn world<'a>(data: &'a Catalog, row: &str, wave: Option<Wave>) -> World<'a> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":[row],
        "fill_ter":"t_dirt",
        "terrain":{"d":"t_water_dp"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.seed_combat(42);
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
        .unwrap();
    w.enable_thermoregulation().unwrap();
    w
}

fn dress(w: &mut World<'_>, gear: &[&str]) {
    let items: Vec<_> = gear
        .iter()
        .map(|name| {
            let kind = w.map().catalog().item_kind(name).unwrap();
            (kind, w.give_starting_item(kind).unwrap())
        })
        .collect();
    for (kind, id) in items {
        assert_eq!(w.apply(Action::ToggleInstance(id)), Outcome::Worn(kind));
    }
}

fn give(w: &mut World<'_>, items: &[&str]) -> Vec<(crt_core::Item, u64)> {
    items
        .iter()
        .map(|name| {
            let kind = w.map().catalog().item_kind(name).unwrap();
            (kind, w.give_starting_item(kind).unwrap())
        })
        .collect()
}

fn warmth(w: &World<'_>, part: ThermalPart) -> i32 {
    w.thermal_clothing().unwrap()[part as usize].warmth
}

/// What: pockets warm hands when empty or holding `<500 ml`, hood warms head
/// when head encumbrance `<10`, collar warms mouth when mouth encumbrance
/// `<10`, and multiple garments use max warmth rather than sum. Why: BN's
/// `set_bonus_clothing_map` and `warmth::bonus_from_clothing` rules, and the
/// clothing screen reads the same `thermal_clothing()` values. How: dress a
/// parka + hoodie, then toggle held items and head/mouth gear.
#[test]
fn pockets_hood_and_collar_warm_only_when_free_and_match_max() {
    let data = catalog(0, false);
    let mut w = world(&data, "..", Some(Wave::CURRENT));
    let items = give(
        &mut w,
        &[
            "parka",
            "light_hoodie",
            "pebble",
            "brick",
            "heavy_helm",
            "heavy_mask",
        ],
    );
    let [(parka_k, parka), (hoodie_k, hoodie), (pebble_k, pebble), (brick_k, brick), (helm_k, helm), (mask_k, mask)] =
        items.as_slice()
    else {
        unreachable!();
    };
    assert_eq!(
        w.apply(Action::ToggleInstance(*parka)),
        Outcome::Worn(*parka_k)
    );
    assert_eq!(
        w.apply(Action::ToggleInstance(*hoodie)),
        Outcome::Worn(*hoodie_k)
    );
    // Max of 30 (parka) and 15 (hoodie) is 30, not 45.
    assert_eq!(warmth(&w, Head), 30);
    assert_eq!(warmth(&w, Mouth), 30);
    assert_eq!(warmth(&w, HandL), 30);
    assert_eq!(warmth(&w, HandR), 30);

    // Small item (< 500 ml) keeps pocket warmth.
    assert_eq!(
        w.apply(Action::ToggleInstance(*pebble)),
        Outcome::Wielded(*pebble_k)
    );
    assert_eq!(warmth(&w, HandL), 30);
    assert_eq!(warmth(&w, HandR), 30);

    // Large item (>= 500 ml) disables pocket warmth without affecting hood/collar.
    assert_eq!(
        w.apply(Action::ToggleInstance(*brick)),
        Outcome::Wielded(*brick_k)
    );
    assert_eq!(warmth(&w, HandL), 0);
    assert_eq!(warmth(&w, HandR), 0);
    assert_eq!(warmth(&w, Head), 30);
    assert_eq!(warmth(&w, Mouth), 30);

    // Encumbering head (>= 10) removes hood bonus; helm itself contributes 5.
    assert_eq!(
        w.apply(Action::ToggleInstance(*helm)),
        Outcome::Worn(*helm_k)
    );
    assert_eq!(warmth(&w, Head), 5);
    assert_eq!(warmth(&w, Mouth), 30);

    // Encumbering mouth (>= 10) removes collar bonus; mask itself contributes 5.
    assert_eq!(
        w.apply(Action::ToggleInstance(*mask)),
        Outcome::Worn(*mask_k)
    );
    assert_eq!(warmth(&w, Mouth), 5);

    // Earlier wave ignores pocket/hood/collar bonuses.
    let mut old = world(&data, "..", None);
    dress(&mut old, &["parka"]);
    assert_eq!(warmth(&old, Head), 0);
    assert_eq!(warmth(&old, Mouth), 0);
    assert_eq!(warmth(&old, HandL), 0);
    assert_eq!(warmth(&old, HandR), 0);
}

/// What: `RAINPROOF` clothing blocks rain with BN's 49/50 chance, does not
/// block submersion in deep water, and earlier waves do not use `RAINPROOF`.
/// Why: BN `wet_player` checks `!one_in(50)` for `RAINPROOF`, whereas
/// `drench` / water immersion only honors `WATERPROOF`. How: run minutes of
/// downpour with and without `RAINPROOF`, then step into deep water.
#[test]
fn rainproof_blocks_rain_usually_but_never_submersion() {
    let data = catalog(10, true);
    let mut bare = world(&data, ".d", Some(Wave::CURRENT));
    let mut clad = world(&data, ".d", Some(Wave::CURRENT));
    dress(&mut clad, &["poncho"]);

    bare.advance_time(5 * MIN).unwrap();
    clad.advance_time(5 * MIN).unwrap();

    let bare_wet = bare.exposure().unwrap().parts.unwrap()[Torso as usize].wetness;
    let clad_wet = clad.exposure().unwrap().parts.unwrap()[Torso as usize].wetness;
    assert!(bare_wet > 0, "bare survivor should get wet in rain");
    assert!(
        clad_wet < bare_wet,
        "rainproof should keep survivor drier: clad={clad_wet}, bare={bare_wet}"
    );

    // Submersion in deep water soaks through RAINPROOF completely.
    assert_eq!(
        clad.apply(Action::Step(crt_core::Direction::East)),
        Outcome::Moved
    );
    clad.advance_time(MIN).unwrap();
    assert_eq!(
        clad.exposure().unwrap().parts.unwrap()[Torso as usize].wetness,
        100
    );
}

/// What: the shipped BN mutation JSON exposes all 42 `wet_protection` entries
/// and all 28 `bodytemp_modifiers` entries without Lua. Why: acceptance item 3
/// of `sm-climate-gear`. How: load `data/json` and count mutations with each
/// field populated.
#[test]
fn shipped_catalog_loads_all_wet_protection_and_bodytemp_modifiers() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let data = Catalog::load(&path).unwrap();
    let wet = data
        .mutations()
        .filter(|m| !m.traits.wet_protection.is_empty())
        .count();
    let bt = data
        .mutations()
        .filter(|m| m.traits.bodytemp_modifiers != [0, 0])
        .count();
    assert_eq!(wet, 42);
    assert_eq!(bt, 28);
}

/// What: the warmth used by `body_climate_tick` matches `thermal_clothing()`
/// (the value displayed by the clothing screen). Why: acceptance item 4 of
/// `sm-climate-gear`. How: compare a survivor with pocket warmth against one
/// holding a brick (same torso coat, different hand warmth) in cold air.
#[test]
fn pocket_warmth_actually_warms_hands_in_climate_tick() {
    let data = catalog(-10, false);
    let mut free = world(&data, "..", Some(Wave::CURRENT));
    let mut busy = world(&data, "..", Some(Wave::CURRENT));
    dress(&mut free, &["parka"]);
    let items = give(&mut busy, &["parka", "brick"]);
    assert_eq!(
        busy.apply(Action::ToggleInstance(items[0].1)),
        Outcome::Worn(items[0].0)
    );
    assert_eq!(
        busy.apply(Action::ToggleInstance(items[1].1)),
        Outcome::Wielded(items[1].0)
    );

    assert_eq!(warmth(&free, HandL), 30);
    assert_eq!(warmth(&busy, HandL), 0);

    free.advance_time(5 * MIN).unwrap();
    busy.advance_time(5 * MIN).unwrap();

    let free_hand = free.exposure().unwrap().parts.unwrap()[HandL as usize].centi_c;
    let busy_hand = busy.exposure().unwrap().parts.unwrap()[HandL as usize].centi_c;
    assert!(
        free_hand > busy_hand,
        "hands in pockets ({free_hand}) must stay warmer than hands holding a brick ({busy_hand})"
    );
}
