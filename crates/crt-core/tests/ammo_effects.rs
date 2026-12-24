//! Ammunition effects: the fields that rounds lay, fire on creatures and
//! cover, and the heat rules of damage. Each test fires through the public
//! `Shoot` action and reads the world afterwards.

use std::{path::Path, sync::OnceLock};

use crt_core::{
    Action::{Pickup, Reload, Shoot, ToggleInstance},
    Calendar, Catalog, DamageType, FieldKind, Flared, MapSpec, Outcome, Point, Survivor, Wave,
    World,
};
use serde_json::{json, Value};

fn p(x: u16) -> Point {
    Point { x, y: 1 }
}

fn checkout() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    })
}

/// The effects of the base data plus rows that a test adds. A creature and
/// a gun with rounds that carry one effect each.
fn fixture(effects: &[(&str, Value)], extra: Value) -> Catalog {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let read = |name: &str| -> Vec<Value> {
        serde_json::from_str(&std::fs::read_to_string(root.join(name)).unwrap()).unwrap()
    };
    let mut rows = read("ammo_effects.json");
    rows.extend(read("ammo_effects_simple.json"));
    rows.extend(read("field_type.json"));
    let mut tile = |id: &str, flags: Value| {
        rows.push(
            json!({"type":"terrain","id":id,"name":id,"symbol":".","move_cost":2,"flags":flags}),
        );
    };
    tile("floor", json!(["TRANSPARENT", "FLAT"]));
    rows.push(
        json!({"type":"GUN","id":"pistol","weight":"1 kg","volume":"1 L","ammo":"test",
        "clip_size":20,"skill":"pistol","bashing":2,"dispersion":0,"sight_dispersion":0,
        "recoil":0,"range":14,"reload":80}),
    );
    for (id, effect) in effects {
        rows.push(
            json!({"type":"AMMO","id":id,"ammo_type":"test","weight":"10 g",
            "volume":"1 ml","count":20,"range":0,
            "damage":{"damage_type":"bullet","amount":10,"armor_penetration":0},
            "effects":[effect]}),
        );
    }
    for (id, kind, materials, flags) in [
        ("meat", "flesh", ["flesh"], json!([])),
        ("bush", "veggy", ["veggy"], json!([])),
        ("bomb", "flesh", ["flesh"], json!(["VOLATILE"])),
    ] {
        let _ = kind;
        rows.push(
            json!({"type":"MONSTER","id":id,"hp":400,"speed":100,"material":materials,
            "flags":flags.as_array().unwrap().iter().cloned()
                .chain([json!("IMMOBILE")]).collect::<Vec<_>>(),
            "aggression":100,"melee_dice":1,"melee_dice_sides":1}),
        );
    }
    rows.extend(extra.as_array().cloned().unwrap_or_default());
    Catalog::from_json(&Value::Array(rows).to_string()).unwrap()
}

fn bare<'a>(data: &'a Catalog, wave: Option<Wave>) -> World<'a> {
    let spec: MapSpec = serde_json::from_value(json!({
        "fill_ter":"floor","rows":["...............","..............."],
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), p(0)).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_lifecycle(3).unwrap();
    w.enable_environment(Calendar::default(), 7).unwrap();
    w.seed_combat(42);
    w
}

fn world<'a>(data: &'a Catalog, wave: Option<Wave>, ammo: &str) -> World<'a> {
    let mut w = bare(data, wave);
    for name in ["pistol", ammo] {
        let id = w.place_single_by_id(p(1), name).unwrap();
        assert!(matches!(w.apply(Pickup(id)), Outcome::PickedUp(_)));
        if name == "pistol" {
            assert!(matches!(w.apply(ToggleInstance(id)), Outcome::Wielded(_)));
        }
    }
    assert_eq!(w.apply(Reload), Outcome::Reloaded);
    w
}

fn fields(w: &World<'_>) -> Vec<(u16, FieldKind, u8)> {
    (0..15)
        .flat_map(|x| [0, 1].map(|y| Point { x, y }))
        .flat_map(|at| {
            w.fields_at(at)
                .map(move |(kind, level)| (at.x, kind, level))
                .collect::<Vec<_>>()
        })
        .collect()
}

fn shoot(w: &mut World<'_>, at: u16) {
    for _ in 0..70 {
        if w.shot_preview(p(at)).unwrap().aim_cost == 0 {
            break;
        }
        assert_eq!(w.apply(crt_core::Action::Aim(p(at))), Outcome::Aimed);
    }
    assert_eq!(w.apply(Shoot(p(at))), Outcome::Fired);
}

/// A later `ammo_effect` with the same id replaces the earlier record as
/// a whole: the second has only a trail, so the explosion and the flash of
/// the first are gone from the round and from the list of unplayed entries.
#[test]
fn a_later_record_replaces_the_earlier_one_as_a_whole() {
    let first = json!({"type":"ammo_effect","id":"TWICE","do_emp_blast":true,
        "explosion":{"damage":30,"radius":2}});
    let second = json!({"type":"ammo_effect","id":"TWICE",
        "trail":{"field_type":"fd_smoke","intensity_min":1,"intensity_max":1}});
    let round = |id: &str| {
        json!({"type":"AMMO","id":id,"ammo_type":"test","weight":"10 g",
        "volume":"1 ml","count":20,"damage":{"damage_type":"bullet","amount":10},
        "effects":["TWICE"]})
    };
    let gun = json!({"type":"GUN","id":"pistol","weight":"1 kg","volume":"1 L","ammo":"test",
        "clip_size":20,"skill":"pistol","range":14,"reload":80});
    let load = |rows: Vec<Value>| Catalog::from_json(&Value::Array(rows).to_string()).unwrap();
    let both = load(vec![first.clone(), second, round("r"), gun.clone()]);
    let once = load(vec![first, round("r"), gun]);
    let shot = |data: &Catalog| {
        let item = |id| data.item_kind(id).unwrap();
        data.shot_stats(item("pistol"), item("r"), 8)
            .unwrap()
            .explosion
    };
    assert!(shot(&once).is_some());
    assert!(shot(&both).is_none());
    assert!(once
        .unplayed_ammo_effects()
        .contains(&("TWICE".into(), "do_emp_blast")));
    assert!(both.unplayed_ammo_effects().is_empty());
}

/// The checkout names what it reads and does not play: the EMP blast and
/// the flash of a round, and the three shells that have a cone shape.
#[test]
fn the_checkout_lists_what_is_not_played() {
    let data = checkout();
    let unplayed = data.unplayed_ammo_effects();
    for entry in [("EMP", "do_emp_blast"), ("FLASHBANG", "do_flashbang")] {
        assert!(
            unplayed.contains(&(entry.0.to_owned(), entry.1)),
            "{entry:?}"
        );
    }
    let mut shaped = data.shaped_ammo();
    shaped.sort_unstable();
    assert_eq!(
        shaped,
        ["bp_shot_dragon", "shot_dragon", "shot_paper_dragon"]
    );
}

/// FLAME lays fire on the nine squares around the landing. A round with
/// no effect lays nothing, and neither does JET, whose record has no field.
#[test]
fn a_flame_round_lights_the_square_around_where_it_lands() {
    let data = fixture(
        &[
            ("flame", json!("FLAME")),
            ("plain", json!("NOGIB")),
            ("jet", json!("JET")),
        ],
        json!([]),
    );
    let mut w = world(&data, Some(Wave::CURRENT), "flame");
    shoot(&mut w, 6);
    let burning = fields(&w);
    assert!(burning.iter().all(|f| f.1 == FieldKind::Fire));
    let landed = w.ranged_report().unwrap().impact;
    let xs: Vec<u16> = (landed.x - 1..=landed.x + 1).collect();
    let cells = |y| {
        xs.iter()
            .filter(|&&x| w.field_at(Point { x, y }, FieldKind::Fire) > 0)
            .count()
    };
    assert_eq!(
        cells(landed.y.saturating_sub(1)) + cells(landed.y) + cells(landed.y + 1),
        burning.len()
    );
    assert!(burning.len() >= 3, "{burning:?}");
    for ammo in ["plain", "jet"] {
        let mut w = world(&data, Some(Wave::CURRENT), ammo);
        shoot(&mut w, 6);
        assert!(fields(&w).is_empty(), "{ammo}");
    }
    let mut old = world(&data, Wave::of_release("0.209.0"), "flame");
    shoot(&mut old, 6);
    assert!(fields(&old).is_empty());
}

/// A trail with a chance of 100 leaves its field on each square of the
/// flight before the landing square, and the landing field only where it fell.
#[test]
fn a_trail_covers_the_flight_and_a_landing_field_only_the_end() {
    let trail = json!({"type":"ammo_effect","id":"SOOT","trail":{"field_type":"fd_smoke",
        "intensity_min":1,"intensity_max":1,"chance":100}});
    let drop = json!({"type":"ammo_effect","id":"ACID_POOL","aoe":{"field_type":"fd_acid",
        "intensity_min":1,"intensity_max":1,"radius":0}});
    let data = fixture(
        &[("soot", json!("SOOT")), ("pool", json!("ACID_POOL"))],
        json!([trail, drop]),
    );
    let mut w = world(&data, Some(Wave::CURRENT), "soot");
    shoot(&mut w, 6);
    let landing = w.ranged_report().unwrap().path.last().copied().unwrap();
    let smoke: Vec<u16> = fields(&w)
        .iter()
        .filter(|f| f.1 == FieldKind::Smoke)
        .map(|f| f.0)
        .collect();
    assert!(smoke.len() >= 2 && !smoke.contains(&landing.x), "{smoke:?}");
    let mut w = world(&data, Some(Wave::CURRENT), "pool");
    shoot(&mut w, 6);
    assert_eq!(
        fields(&w).iter().filter(|f| f.1 == FieldKind::Acid).count(),
        1
    );
}

/// INCENDIARY lights a creature of kindling and IGNITE any creature of
/// flesh; both feed a fire that only the hit starts, so a game from before
/// this rule sees neither and a saved burning creature loads again.
#[test]
fn an_igniting_round_sets_the_creature_alight_and_the_save_loads() {
    let data = fixture(
        &[("fire", json!("INCENDIARY")), ("spark", json!("IGNITE"))],
        json!([]),
    );
    for (round, monster) in [("fire", "bush"), ("spark", "meat")] {
        let mut w = world(&data, Some(Wave::CURRENT), round);
        w.spawn_monster(p(4), monster).unwrap();
        shoot(&mut w, 4);
        assert!(w.monsters()[0].burning_until() > 0, "{round}");
        let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let mut fresh = bare(&data, Some(Wave::CURRENT));
        fresh.spawn_monster(p(4), monster).unwrap();
        let saved = serde_json::from_value(saved).unwrap();
        fresh.restore_snapshot(&saved, |_| unreachable!()).unwrap();
        assert_eq!(
            fresh.monsters()[0].burning_until(),
            w.monsters()[0].burning_until()
        );
        let mut old = world(&data, Wave::of_release("0.209.0"), round);
        old.spawn_monster(p(4), monster).unwrap();
        shoot(&mut old, 4);
        assert_eq!(old.monsters()[0].burning_until(), 0);
    }
}

/// Heat damage that a volatile creature takes always sets it alight, and
/// the row of the report says so. A plain bullet does not mark the row.
#[test]
fn heat_always_lights_a_volatile_creature() {
    let heat = json!({"type":"AMMO","id":"hot","ammo_type":"test","weight":"10 g","volume":"1 ml",
        "count":20,"damage":{"damage_type":"heat","amount":30}});
    let data = fixture(&[("plain", json!("NOGIB"))], json!([heat]));
    let mut w = world(&data, Some(Wave::CURRENT), "hot");
    w.spawn_monster(p(4), "bomb").unwrap();
    shoot(&mut w, 4);
    let report = w.combat_report().unwrap();
    let rows: Vec<_> = report.attacks.iter().flat_map(|a| &a.damage).collect();
    assert!(
        rows.iter()
            .any(|r| r.kind == DamageType::Heat && r.flared != Flared::None),
        "{rows:?}"
    );
    assert!(w.monsters()[0].burning_until() > 0);
    let mut w = world(&data, Some(Wave::CURRENT), "plain");
    w.spawn_monster(p(4), "bomb").unwrap();
    shoot(&mut w, 4);
    let report = w.combat_report().unwrap();
    assert!(report
        .attacks
        .iter()
        .flat_map(|a| &a.damage)
        .all(|r| r.flared == Flared::None));
}

/// A burning round that crosses a square with a web burns the web away and
/// leaves fire, and one that crosses spilled fuel lights it. A plain round
/// leaves both untouched.
#[test]
fn a_burning_round_burns_webs_and_fuel_on_its_way() {
    let data = fixture(
        &[("fire", json!("INCENDIARY")), ("plain", json!("NOGIB"))],
        json!([]),
    );
    for (ammo, burns) in [("fire", true), ("plain", false)] {
        let mut w = world(&data, Some(Wave::CURRENT), ammo);
        w.place_field(p(3), "fd_web", 1).unwrap();
        w.place_field(p(5), "fd_fuel", 1).unwrap();
        shoot(&mut w, 8);
        assert_eq!(w.field_at(p(3), FieldKind::Web) == 0, burns, "{ammo}");
        assert_eq!(w.field_at(p(3), FieldKind::Fire) > 0, burns, "{ammo}");
        assert_eq!(w.field_at(p(5), FieldKind::Fuel) == 0, burns, "{ammo}");
        assert_eq!(w.field_at(p(5), FieldKind::Fire) > 0, burns, "{ammo}");
    }
}

/// An `aoe` record without `radius` or `size` (such as `SMOKE`) uses BN's
/// default radius of 1, laying its field across the 3x3 area around landing.
#[test]
fn an_aoe_without_radius_or_size_defaults_to_a_3x3_area() {
    let data = fixture(&[("smoke", json!("SMOKE"))], json!([]));
    let mut w = world(&data, Some(Wave::CURRENT), "smoke");
    shoot(&mut w, 6);
    let landed = w.ranged_report().unwrap().impact;
    let smoke: Vec<_> = fields(&w)
        .into_iter()
        .filter(|f| f.1 == FieldKind::Smoke)
        .collect();
    // Row y=0 and y=1 of the 3x3 centered on landed (map has 2 rows: y=0, y=1).
    let expected = (landed.x.saturating_sub(1)..=landed.x + 1)
        .flat_map(|x| [0, 1].map(|y| Point { x, y }))
        .count();
    assert_eq!(smoke.len(), expected, "{smoke:?}");
}

/// An earlier-wave save cannot contain `flared: "lit"` or `flared: "tenfold"`
/// on a damage report row.
#[test]
fn earlier_wave_restore_rejects_flared_damage_rows() {
    let heat = json!({"type":"AMMO","id":"hot","ammo_type":"test","weight":"10 g","volume":"1 ml",
        "count":20,"damage":{"damage_type":"heat","amount":30}});
    let data = fixture(&[], json!([heat]));
    let old_wave = Wave::of_release("0.209.0");
    let mut w = world(&data, old_wave, "hot");
    w.spawn_monster(p(4), "bomb").unwrap();
    shoot(&mut w, 4);
    let base = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    for flared in ["lit", "tenfold"] {
        let mut tampered = base.clone();
        let row = &mut tampered["combat"]["report"]["attacks"][0]["damage"][0];
        row["flared"] = json!(flared);
        let mut fresh = bare(&data, old_wave);
        fresh.spawn_monster(p(4), "bomb").unwrap();
        let saved = serde_json::from_value(tampered).unwrap();
        assert!(
            fresh.restore_snapshot(&saved, |_| unreachable!()).is_err(),
            "expected earlier-wave restore to reject flared={flared}"
        );
    }
}
