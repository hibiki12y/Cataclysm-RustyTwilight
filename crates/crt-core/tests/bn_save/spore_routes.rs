//! Check births that do not coincide with map generation. In this small
//! ruleset a spore can follow the player, evolve and drop a physical item.
use crt_core::{Action, BnSave, Catalog, Direction, MapSpec, Outcome, Point, World};
use serde_json::{json, Value};
use std::sync::OnceLock;

const EAST: &str = "frontier/1/0";

fn data() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| Catalog::from_json(&json!([
        {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".","flags":["TRANSPARENT","FLAT"],"roof":"t_roof"},
        {"type":"effect_type","id":"spores","max_intensity":3,"max_duration":"60 m"},
        {"type":"COMESTIBLE","id":"fungicide","name":"powder","use_action":"FUNGICIDE","comestible_type":"MED","volume":"125 ml","weight":"1 g","charges":400,"stack_size":200},
        {"type":"GENERIC","id":"token","weight":"1 g","volume":"1 ml"},
        {"type":"item_group","id":"pocket","subtype":"collection","entries":[{"item":"token"}]},
        {"type":"MONSTER","id":"mon_spore","hp":2,"speed":100,"aggression":100,"morale":100,"vision_day":10,"vision_night":10,"species":["FUNGUS"],"flags":["SEES"],"death_drops":"pocket","upgrades":{"age_grow":1,"into":"bloom"}},
        {"type":"MONSTER","id":"host","hp":4,"speed":0,"material":"flesh","flags":["IMMOBILE"],"fungalize_into":"bloom"},
        {"type":"MONSTER","id":"bloom","hp":4,"speed":0,"species":["FUNGUS"],"flags":["IMMOBILE"]}
    ]).to_string()).unwrap())
}
fn p(x: u16) -> Point {
    Point { x, y: 0 }
}
fn floor(x: u16) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
    World::new(spec.build(data()).unwrap(), p(x)).unwrap()
}
fn start() -> World<'static> {
    patient(false)
}
fn patient(infected: bool) -> World<'static> {
    let mut raw = json!({"turn":43200,"player":{"name":"Patient","str_max":8,"dex_max":8,
        "int_max":8,"per_max":8,"stamina":8000,"speed":400,
        "inv":[{"typeid":"fungicide","charges":400}],"effects":{"spores":{"0":{"bp":"torso","eff_type":"spores","duration":540,"intensity":2}}}}});
    if infected {
        raw["player"]["effects"]["fungus"]["12"] = json!({
            "eff_type":"fungus","bp":"num_bp","duration":120,"intensity":1
        });
    }
    let save = BnSave::parse(&format!("# version 30\n{raw}"), data()).unwrap();
    let mut w = floor(1);
    w.set_manual_pickup(true);
    w.import_bn_save(&save).unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    save.apply_combat_conditions(&mut w).unwrap();
    w.enable_lifecycle(81).unwrap();
    w.enable_environment(save.calendar(), 29).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_fungal_monsters().unwrap();
    w.enable_fungal_infections().unwrap();
    w
}
fn dose(w: &mut World<'_>, at: u32) {
    if at > 0 {
        w.advance_time(at).unwrap();
    }
    let id = w
        .instances()
        .find(|it| w.item_id(it.kind) == "fungicide")
        .unwrap()
        .id;
    assert!(matches!(w.apply(Action::Consume(id)), Outcome::Consumed(_)));
}
fn release(at: u32) -> World<'static> {
    let mut w = start();
    dose(&mut w, at);
    assert!(!w.native_modifier_active("spores"));
    w
}
fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn reopen(w: &World<'_>) -> World<'static> {
    let mut copy = start();
    copy.restore_snapshot(&serde_json::from_value(saved(w)).unwrap(), |_| Ok(floor(0)))
        .unwrap();
    assert_eq!(saved(&copy), saved(w));
    copy
}

fn reject(value: Value) {
    let mut w = start();
    let before = saved(&w);
    let result = w.restore_snapshot(&serde_json::from_value(value).unwrap(), |_| Ok(floor(0)));
    assert!(result.is_err(), "accepted invalid spore history");
    assert_eq!(saved(&w), before);
}

/// A successful dose can leave no viable spores. The release must
/// still precede departure even while a different map continues to run.
#[test]
fn fungal_empty_release_cannot_postdate_the_parked_zone() {
    let mut w = release(5);
    assert!(w.monsters().is_empty());
    let left = w.elapsed_moves();
    assert!(left < 99);
    w.enter_zone("rest", Some(floor(0))).unwrap();
    w.advance_time(100).unwrap();
    let snapshot = saved(&reopen(&w));
    let birth = &snapshot["lifecycle"]["zones"]["valley"]["spores"];
    assert_eq!(
        (birth["at"].as_u64(), birth["directions"].as_u64()),
        (Some(5), Some(0))
    );
    let mut duplicate = snapshot.clone();
    duplicate["lifecycle"]["zones"]["rest"]["spores"] = birth.clone();
    duplicate["lifecycle"]["zones"]["rest"]["spores"]["at"] = json!(left);
    reject(duplicate);
    let mut missing = snapshot.clone();
    missing["environment"]["hazards"]["fungus"]
        .as_object_mut()
        .unwrap()
        .remove("cleared_spores")
        .unwrap();
    reject(missing);
    for at in [left, left + 1] {
        let mut invalid = snapshot.clone();
        invalid["lifecycle"]["zones"]["valley"]["spores"]["at"] = json!(at);
        reject(invalid);
    }
}

/// Follow a late-born spore through two parked maps. Its origin must still
/// own one direction, one death and one loot drop after a second reload.
#[test]
fn fungal_spore_keeps_its_origin_and_loot_while_migrating() {
    let mut w = release(8);
    let origin = w.monster_origin(&w.monsters()[0]).1;
    for _ in 0..2 {
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
    }
    w.enter_zone_at(EAST, Some(floor(0)), p(0)).unwrap();
    assert_eq!(w.approaching_monsters(), 1);
    assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
    w.enter_zone("rest", Some(floor(0))).unwrap();
    let mut w = reopen(&w);
    w.advance_time(500).unwrap();
    let mut w = reopen(&w);
    w.enter_zone(EAST, None).unwrap();
    assert_eq!(w.monsters().len(), 1);
    assert_eq!(w.monster_origin(&w.monsters()[0]), ("valley", origin));
    let state = saved(&w);
    for (field, value) in [("born", json!(0)), ("slot", json!(origin + 1))] {
        let mut invalid = state.clone();
        let visitors = invalid["lifecycle"]["zones"][EAST]["visitors"]
            .as_object_mut()
            .unwrap();
        visitors.values_mut().next().unwrap()[field] = value;
        reject(invalid);
    }
    // Removing the westward birth would orphan the visitor. Adding an
    // eastward birth would hide an actor with no death or migration.
    for directions in [0, (1 << 6) | (1 << 2)] {
        let mut invalid = state.clone();
        invalid["lifecycle"]["zones"]["valley"]["spores"]["directions"] = json!(directions);
        reject(invalid);
    }
    let at = w.monsters()[0].position;
    w.add_field(at, crt_core::FieldKind::FungicidalGas, 3)
        .unwrap();
    w.advance_time(100).unwrap();
    let w = reopen(&w);
    assert!(w.monsters().is_empty());
    assert_eq!(w.kills(), 1);
    assert_eq!(w.items_at(at), &[(data().item_kind("token").unwrap(), 1)]);
}

/// The first birthday is eight moves after the zone's first day. Resume
/// one move before that point to catch a check tied to the wrong clock.
#[test]
fn fungal_local_spore_grows_on_its_own_day_boundary() {
    let mut w = release(8);
    w.enter_zone("rest", Some(floor(0))).unwrap();
    let birthday = 8 + 24 * 60 * 60 * 100;
    w.advance_time(birthday - 1 - w.elapsed_moves() as u32)
        .unwrap();
    assert_eq!(w.elapsed_moves(), u64::from(birthday - 1));
    w.enter_zone("valley", None).unwrap();
    assert_eq!(w.monsters()[0].kind.id(), "mon_spore");
    let mut w = reopen(&w);
    w.advance_time(1).unwrap();
    assert_eq!(w.monsters()[0].kind.id(), "bloom");
    assert_eq!(reopen(&w).monsters()[0].kind.id(), "bloom");
}

/// At move zero the first eligible direction (east) misses. At move
/// five both directions miss, even with the same whole-second clock.
#[test]
fn fungal_release_checks_rolls_when_birth_and_actor_are_rewritten_together() {
    let w = release(0);
    let mut east = saved(&w);
    let slot = w.monster_origin(&w.monsters()[0]).1;
    assert_eq!(east["zones"][0]["monsters"][0]["slot"], slot);
    let mut later = east.clone();
    later["lifecycle"]["zones"]["valley"]["spores"]["at"] = json!(5);
    reject(later);
    east["lifecycle"]["zones"]["valley"]["spores"]["directions"] = json!(1 << 2);
    east["zones"][0]["monsters"][0]["slot"] = json!(slot - 6 + 2);
    reject(east);
}

/// Infection consumes an extra roll, even if the same dose cures it.
/// Exercise every possible first-second offset on both paths.
#[test]
fn fungal_release_restores_every_subsecond_dose() {
    for infected in [false, true] {
        let initial = patient(infected);
        for at in 0..100 {
            let mut w = initial.clone();
            dose(&mut w, at);
            let mut copy = initial.clone();
            copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
                .unwrap_or_else(|e| panic!("dose at {at}, infected={infected}: {e:#}"));
            assert_eq!(saved(&copy), saved(&w));
        }
    }
}

/// A successful roll against a host converts it in place. The empty
/// birth mask must still restore the converted monster's original slot.
#[test]
fn fungal_powder_can_spend_its_only_hit_on_conversion() {
    let mut initial = start();
    initial.spawn_monster(p(0), "host").unwrap();
    let mut w = initial.clone();
    dose(&mut w, 0);
    assert_eq!(w.monsters()[0].kind.id(), "bloom");
    assert_eq!(
        saved(&w)["lifecycle"]["zones"]["valley"]["spores"]["directions"],
        0
    );
    initial
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(saved(&initial), saved(&w));
}
