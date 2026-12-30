//! Flashbangs and gas bombs. The durations, ranges and squares follow from BN's
//! `explosion_funcs::flashbang` and `explosion_iuse`, and were measured in BN.
use crt_core::{
    Action, BombSource, Calendar, Catalog, FieldKind, MapSpec, MonsterCondition, Outcome, Point,
    Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

use MonsterCondition::{Blind, Deaf};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

const HOME: Point = Point { x: 14, y: 14 };

/// A point relative to the survivor.
fn at(dx: i16, dy: i16) -> Point {
    Point {
        x: HOME.x.saturating_add_signed(dx),
        y: HOME.y.saturating_add_signed(dy),
    }
}

/// A lit floor at noon with walls (`#`) on the given offsets.
fn yard(wave: Wave, walls: &[(i16, i16)], seed: u64) -> World<'static> {
    let mut rows = vec![vec!['.'; 29]; 29];
    for &(x, y) in walls {
        let p = at(x, y);
        rows[usize::from(p.y)][usize::from(p.x)] = '#';
    }
    let rows: Vec<String> = rows.into_iter().map(|r| r.into_iter().collect()).collect();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":rows,"fill_ter":"t_floor","terrain":{"#":"t_wall"}}))
            .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HOME).unwrap();
    let noon = Calendar::new(0, 12, 14).unwrap();
    w.seed_combat(seed);
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_needs().unwrap();
    w.enable_disease_progression().unwrap();
    w.enable_parasites().unwrap();
    w.enable_environment(noon, 42).unwrap();
    w.enable_senses(noon).unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w
}

fn open() -> World<'static> {
    yard(Wave::CURRENT, &[], 42)
}

fn older() -> Wave {
    Wave::of_release("0.209.0").unwrap()
}

fn release(w: &mut World<'_>, id: &str, p: Point) {
    assert!(w.release_bomb(id, p, BombSource::Survivor), "{id}");
}

/// Seconds left of a survivor effect.
fn survivor(w: &World<'_>, effect: &str) -> Option<u64> {
    w.native_modifiers()
        .find(|e| e.id == effect)
        .map(|e| e.remaining_moves / 100)
}

/// The stun, blindness and deafness in seconds of the monster on `p`.
fn states(w: &World<'_>, p: Point) -> (u64, u64, u64) {
    let m = w
        .monsters()
        .iter()
        .find(|m| m.position == p)
        .expect("a monster");
    let left = |kind| {
        w.monster_conditions(m)
            .iter()
            .find(|c| c.kind == kind)
            .map_or(0, |c| c.remaining_moves / 100)
    };
    let stun = m.stunned_until().saturating_sub(w.elapsed_moves()) / 100;
    (stun, left(Blind), left(Deaf))
}

/// The squares that hold `kind`, with their intensity.
fn cloud(w: &World<'_>, kind: FieldKind) -> Vec<(Point, u8)> {
    (0..29)
        .flat_map(|y| (0..29).map(move |x| Point { x, y }))
        .filter_map(|p| {
            let n = w.field_at(p, kind);
            (n > 0).then_some((p, n))
        })
        .collect()
}

fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn load(mut start: World<'static>, state: &Value) -> World<'static> {
    start
        .restore_snapshot(
            &serde_json::from_value(state.clone()).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    start
}

/// Put an item of `id` into the survivor's hands.
fn carry(w: &mut World<'_>, id: &str) -> u64 {
    let item = w.place_single_by_id(at(1, 0), id).unwrap();
    assert!(matches!(
        w.apply(Action::Pickup(item)),
        Outcome::PickedUp(_)
    ));
    item
}

fn wear(w: &mut World<'_>, id: &str) {
    let item = carry(w, id);
    let done = w.apply(Action::ToggleInstance(item));
    assert!(
        w.worn_armor_ids().any(|worn| worn == item),
        "{id}: {done:?}"
    );
}

/// The measured scene of BN: a flashbang three squares east of the survivor and
/// monsters at fixed distances from it. Each distance has its own stun, blind
/// and deaf seconds; the survivor is blinded for 10 - 3 seconds.
#[test]
fn a_flashbang_reaches_monsters_and_the_survivor_by_distance() {
    let mut w = yard(Wave::CURRENT, &[(2, -2), (3, -2), (4, -2)], 42);
    let bomb = at(3, 0);
    let near = |dx: i16, dy| at(3 + dx, dy);
    for (id, p) in [
        ("mon_zombie", near(2, 0)),
        ("mon_zombie", near(4, 0)),
        ("mon_zombie", near(5, 0)),
        ("mon_zombie", near(8, 0)),
        ("mon_zombie", near(9, 0)),
        ("mon_zombie", near(0, -4)),
        ("mon_eyebot", near(0, 2)),
        ("mon_blob", near(1, 2)),
        ("mon_skitterbot", near(-1, 2)),
    ] {
        w.spawn_monster(p, id).unwrap();
    }
    let hp = w.hp();
    release(&mut w, "flashbang_act", bomb);
    assert_eq!(survivor(&w, "blind"), Some(7));
    assert_eq!(states(&w, near(2, 0)), (8, 16, 52));
    assert_eq!(states(&w, near(4, 0)), (6, 14, 44));
    assert_eq!(states(&w, near(5, 0)), (0, 13, 40));
    assert_eq!(states(&w, near(8, 0)), (0, 10, 28));
    assert_eq!(states(&w, near(9, 0)), (0, 0, 0));
    // Behind the wall: stunned and deaf, but not blind.
    assert_eq!(states(&w, near(0, -4)), (6, 0, 44));
    // A flying robot is no ROBOT and cannot hear; a blob cannot see.
    assert_eq!(states(&w, near(0, 2)), (8, 16, 0));
    assert_eq!(states(&w, near(1, 2)), (8, 0, 52));
    assert_eq!(states(&w, near(-1, 2)), (0, 0, 0));
    assert_eq!(w.hp(), hp);
}

/// A wall or thick smoke between the survivor and the flash keeps their eyes,
/// while the flash still makes its noise of 180 dB.
#[test]
fn sight_decides_who_is_blinded() {
    let mut w = yard(Wave::CURRENT, &[(1, -1), (1, 0), (1, 1)], 42);
    release(&mut w, "flashbang_act", at(3, 0));
    assert_eq!(survivor(&w, "blind"), None);
    assert_eq!(w.sound_at(at(3, 0)), 180);
    let mut w = open();
    w.add_field(at(1, 0), FieldKind::Smoke, 2).unwrap();
    release(&mut w, "flashbang_act", at(3, 0));
    assert_eq!(survivor(&w, "blind"), None);
    let mut w = open();
    release(&mut w, "flashbang_act", at(8, 0));
    assert_eq!(survivor(&w, "blind"), Some(2));
    let mut w = open();
    release(&mut w, "flashbang_act", at(9, 0));
    assert_eq!(survivor(&w, "blind"), None);
}

/// Flash gear lowers the strength by 3 before halving and does not stop it
/// entirely; goggles add their environmental protection to the dice. A
/// blindfold still lets a flash through up close, and a mutation with a higher value fails further in.
#[test]
fn flash_protection_lowers_the_strength() {
    let blinded = |gear: &str, distance, seed| {
        let mut w = yard(Wave::CURRENT, &[], seed);
        if !gear.is_empty() {
            wear(&mut w, gear);
        }
        release(&mut w, "flashbang_act", at(distance, 0));
        survivor(&w, "blind").is_some()
    };
    for seed in 0..12 {
        // Goggles: strength 0 at 8 and 1 at 7 against six dice.
        assert!(!blinded("goggles_welding", 8, seed));
        assert!(!blinded("goggles_welding", 7, seed));
        // A blindfold has one die: strength 4 at the flash, 0 at 8.
        assert!(blinded("blindfold", 0, seed));
        assert!(!blinded("blindfold", 8, seed));
        assert!(blinded("", 8, seed));
    }
    for seed in 0..12 {
        let mut w = yard(Wave::CURRENT, &[], seed);
        w.enable_mutations(&["PER_SLIME_OK"]).unwrap();
        release(&mut w, "flashbang_act", at(3, 0));
        assert_eq!(survivor(&w, "blind"), None);
        release(&mut w, "flashbang_act", at(2, 0));
        assert_eq!(survivor(&w, "blind"), Some(8));
    }
}

/// Count the squares of BN's measured clouds, in the open and beside a wall
/// corner, with the range of intensity of each bomb.
#[test]
fn gas_bombs_fill_the_measured_squares() {
    for (id, kind, squares, low, high, reach) in [
        ("tear_gas_payload_act", FieldKind::TearGas, 37, 1, 3, 3),
        ("gasbomb_makeshift_act", FieldKind::ToxicGas, 137, 1, 3, 6),
        ("tool_rocket_candy_act", FieldKind::Smoke, 21, 2, 3, 2),
    ] {
        let mut w = open();
        release(&mut w, id, at(6, 0));
        let cells = cloud(&w, kind);
        assert_eq!(cells.len(), squares, "{id}");
        assert!(
            cells.iter().all(|&(_, n)| (low..=high).contains(&n)),
            "{id}"
        );
        assert!(cells
            .iter()
            .all(|&(p, _)| p.x.abs_diff(at(6, 0).x) <= reach && p.y.abs_diff(HOME.y) <= reach));
    }
    let mut w = yard(Wave::CURRENT, &[(7, -1), (7, 0), (6, -1)], 42);
    release(&mut w, "tear_gas_payload_act", at(6, 0));
    let cells = cloud(&w, FieldKind::TearGas);
    assert_eq!(cells.len(), 21);
    assert!(cells.iter().all(|&(p, _)| p != at(7, 0)));
    let mut w = open();
    w.add_field(at(7, 0), FieldKind::Smoke, 1).unwrap();
    release(&mut w, "tool_rocket_candy_act", at(6, 0));
    assert_eq!(w.field_at(at(7, 0), FieldKind::Smoke), 3);
}

/// The pressure of a bomb keeps its own radius when the cloud or the flash
/// reaches further, and the catalog knows every bomb of the base game.
#[test]
fn a_payload_keeps_the_pressure_radius() {
    let tool = |id: &str| data().payload_tool(data().item_kind(id).unwrap()).unwrap();
    for (id, fuse, cloud_radius, pressure_radius) in [
        ("mininuke", 20, 24, Some(20)),
        ("unstable_grub_bomb", 5, 2, Some(1)),
        ("tool_rocket_candy", 2, 2, Some(0)),
        ("tear_gas_payload", 5, 3, None),
        ("gasbomb_makeshift", 10, 6, None),
    ] {
        let bomb = tool(id);
        assert_eq!(bomb.fuse, fuse, "{id}");
        assert_eq!(bomb.payload.cloud.unwrap().radius, cloud_radius, "{id}");
        assert_eq!(bomb.pressure.map(|p| p.radius), pressure_radius, "{id}");
    }
    let flash = tool("flashbang");
    assert!(flash.payload.flash.is_some() && flash.fuse == 5 && flash.pressure.is_none());
    assert_eq!(data().unknown_clouds().count(), 0);
    let w = open();
    let nuke = data().item_kind("mininuke").unwrap();
    assert_eq!(w.explosion_stats(nuke).unwrap().radius, 24);
}

/// A monster's built-in bomb has the effects of the item: flash, cloud or
/// pressure. An id that is no bomb releases nothing.
#[test]
fn a_monster_can_release_a_bomb() {
    let mut w = open();
    w.spawn_monster(at(9, 0), "mon_zombie").unwrap();
    // The first monster of a world has spawn slot 0.
    let source = BombSource::Monster { slot: 0 };
    assert!(w.release_bomb("flashbang", at(5, 0), source));
    assert!(w.release_bomb("tear_gas_payload_act", at(-5, 0), source));
    assert!(!w.release_bomb("rock", at(5, 0), source));
    assert_eq!(states(&w, at(9, 0)).0, 6);
    assert!(!cloud(&w, FieldKind::TearGas).is_empty());
    let hp = w.hp();
    assert!(w.release_bomb("grenade_act", at(1, 0), source));
    assert!(w.hp() < hp);
}

/// BN adds the seconds of a second flash to the first. A stun cannot pass the
/// limit that a save holds.
#[test]
fn a_second_flash_adds_its_time() {
    let mut w = open();
    w.spawn_monster(at(9, 0), "mon_zombie").unwrap();
    release(&mut w, "flashbang_act", at(5, 0));
    release(&mut w, "flashbang_act", at(5, 0));
    assert_eq!(states(&w, at(9, 0)), (12, 28, 88));
    for _ in 0..50 {
        release(&mut w, "flashbang_act", at(5, 0));
    }
    assert_eq!(states(&w, at(9, 0)).0, 255);
    let mut start = open();
    start.spawn_monster(at(9, 0), "mon_zombie").unwrap();
    let copy = load(start, &saved(&w));
    assert_eq!(saved(&copy), saved(&w));
}

/// Throw a flash bomb and a gas bomb, save while their fuses burn and after
/// they went off. The reloaded game continues as the first one.
#[test]
fn a_bomb_survives_a_reload_before_and_after_it_goes_off() {
    let mut w = open();
    let gas = carry(&mut w, "gasbomb_makeshift");
    let flash = carry(&mut w, "flashbang");
    // An unlit bomb would only lie there, as in BN.
    for id in [gas, flash] {
        let slot = w.item_uses().iter().find(|it| it.item == id).unwrap().slot;
        w.use_item(id, slot).unwrap();
    }
    assert_eq!(
        w.apply(Action::Throw {
            id: flash,
            target: at(3, 0)
        }),
        Outcome::Thrown
    );
    assert_eq!(
        w.apply(Action::Throw {
            id: gas,
            target: at(5, 0)
        }),
        Outcome::Thrown
    );
    assert_eq!(w.active_explosives().len(), 2);
    w.advance_time(50).unwrap();
    let mut copy = load(open(), &saved(&w));
    for world in [&mut w, &mut copy] {
        world.advance_time(1_000).unwrap();
        assert!(world.active_explosives().is_empty());
    }
    assert_eq!(saved(&w), saved(&copy));
    assert!(!cloud(&w, FieldKind::ToxicGas).is_empty());
    let copy = load(open(), &saved(&w));
    assert_eq!(saved(&copy), saved(&w));
}

/// A campaign of an earlier release has no flash and no cloud: the bombs lie
/// where they are thrown and a monster's bomb releases nothing.
#[test]
fn an_earlier_campaign_keeps_the_old_bombs() {
    let mut w = yard(older(), &[], 42);
    for id in ["flashbang", "tear_gas_payload", "gasbomb_makeshift"] {
        let item = data().item_kind(id).unwrap();
        assert_eq!(w.explosion_stats(item), None, "{id}");
        assert_eq!(w.payload(item), None, "{id}");
        assert!(!w.release_bomb(id, at(3, 0), BombSource::Survivor), "{id}");
    }
    let grub = data().item_kind("unstable_grub_bomb").unwrap();
    assert_eq!(w.explosion_stats(grub).unwrap().radius, 1);
    let flash = carry(&mut w, "flashbang");
    w.apply(Action::Throw {
        id: flash,
        target: at(3, 0),
    });
    w.advance_time(1_000).unwrap();
    assert!(w.active_explosives().is_empty());
    assert!(w.instance(flash).is_some());
    assert_eq!(survivor(&w, "blind"), None);
}
