//! Flaming weapons: `fireweapon_off` ignition, `fireweapon_on` extinguishing
//! and ticking, save/restore persistence, and `FLAMING` melee heat damage.

use crt_core::{
    Action, Calendar, Catalog, DamageType, Direction, HitResult, MapSpec, Outcome, Point, Survivor,
    ToolStop, UseDenial, Wave, World,
};
use serde_json::json;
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

fn game(data: &'static Catalog, wave: Wave) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["............"],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(data).unwrap(), HERE).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_senses(Calendar::new(0, 12, 30).unwrap()).unwrap();
    w
}

fn give(w: &mut World<'_>, id: &str, charges: u32) -> u64 {
    let item = w.place_single_by_id(BESIDE, id).unwrap();
    if charges > 0 {
        w.set_initial_charge(item, charges).unwrap();
    }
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

fn find_action(w: &World<'_>, item: u64, key: &str) -> Option<(usize, Option<UseDenial>)> {
    w.item_uses()
        .into_iter()
        .find(|it| {
            let def = w.item_definition(it.kind).unwrap();
            it.item == item && def.uses.keys().nth(it.slot).map(String::as_str) == Some(key)
        })
        .map(|it| (it.slot, it.denial))
}

fn reload(w: &World<'static>, mut fresh: World<'static>) -> World<'static> {
    let saved = w.snapshot().unwrap();
    fresh
        .restore_snapshot(&saved, |_| unreachable!("one zone"))
        .unwrap();
    let text = |s| serde_json::to_string(s).unwrap();
    assert_eq!(text(&fresh.snapshot().unwrap()), text(&saved));
    fresh
}

/// Checks: `fireweapon_off` denies without fuel and spends `moves` and
/// `charges_per_use` when lighting. Why: BN `fireweapon_off_actor::can_use` and
/// `use` require fuel and consume one charge over `moves` (10 for firekatana).
/// How: try lighting an empty `firekatana_off` and `shishkebab_off`, then light
/// a `firekatana_off` with 1 charge and check state, charges and elapsed moves.
#[test]
fn ignition_requires_fuel_and_spends_moves_and_charges() {
    let mut w = game(data(), Wave::CURRENT);
    let empty_katana = w.place_single_by_id(BESIDE, "firekatana_off").unwrap();
    let empty_shish = w.place_single_by_id(BESIDE, "shishkebab_off").unwrap();
    let katana = w.place_single_by_id(BESIDE, "firekatana_off").unwrap();
    w.set_initial_charge(katana, 1).unwrap();
    for item in [empty_katana, empty_shish, katana] {
        let outcome = w.apply(Action::Pickup(item));
        assert!(
            matches!(
                outcome,
                Outcome::PickedUp(_) | Outcome::Wielded(_) | Outcome::Worn(_)
            ),
            "{outcome:?}"
        );
    }
    assert_eq!(
        find_action(&w, empty_katana, "fireweapon_off").unwrap().1,
        Some(UseDenial::Empty)
    );
    assert_eq!(
        find_action(&w, empty_shish, "fireweapon_off").unwrap().1,
        Some(UseDenial::Empty)
    );

    let before = w.elapsed_moves();
    let (slot, denial) = find_action(&w, katana, "fireweapon_off").unwrap();
    assert_eq!(denial, None);
    let report = w.use_item(katana, slot).unwrap();
    assert_eq!(report.moves, 10);
    assert_eq!(w.elapsed_moves() - before, 10);
    assert_eq!(name(&w, katana), "firekatana_on");
    assert!(w.tool_running(katana));
    assert_eq!(w.running_charges(katana), Some(0));
}

/// Checks: `shishkebab_off` uses `rng(0, 10) - damage_level(4) > 4` and still
/// spends fuel and moves on failure. Why: BN charges fuel and moves before
/// rolling ignition. How: sample 40 distinct elapsed times for an undamaged
/// shishkebab and assert both successes and failures occur, always spending
/// 1 charge and 10 moves.
#[test]
fn shishkebab_ignition_respects_success_chance_and_spends_on_failure() {
    let mut successes = 0;
    let mut failures = 0;
    for step in 0..40_u32 {
        let mut w = game(data(), Wave::CURRENT);
        let blade = give(&mut w, "shishkebab_off", 5);
        w.advance_time(step * 100).unwrap();
        let (slot, denial) = find_action(&w, blade, "fireweapon_off").unwrap();
        assert_eq!(denial, None);
        let before = w.elapsed_moves();
        let report = w.use_item(blade, slot).unwrap();
        assert_eq!(report.moves, 10);
        assert_eq!(w.elapsed_moves() - before, 10);
        assert_eq!(w.running_charges(blade), Some(4));
        if name(&w, blade) == "shishkebab_on" {
            assert!(w.tool_running(blade));
            successes += 1;
        } else {
            assert!(!w.tool_running(blade));
            failures += 1;
        }
    }
    assert!(successes > 0, "expected at least one ignition success");
    assert!(failures > 0, "expected at least one ignition failure");
}

/// Checks: `fireweapon_on` shuts off manually at zero move cost keeping fuel,
/// and reverts automatically when fuel runs out. Why: BN `fireweapon_on_actor`
/// reverts immediately when used manually and `process_tool` reverts on empty.
/// How: ignite `firekatana_off` with 2 fuel, shut it off manually (1 fuel
/// left), re-ignite (0 fuel left), and wait 21 seconds for `ToolStop::Empty`.
#[test]
fn extinguish_manually_and_on_empty() {
    let mut w = game(data(), Wave::CURRENT);
    let katana = give(&mut w, "firekatana_off", 2);
    let (slot, _) = find_action(&w, katana, "fireweapon_off").unwrap();
    w.use_item(katana, slot).unwrap();
    assert_eq!(name(&w, katana), "firekatana_on");
    assert_eq!(w.running_charges(katana), Some(1));

    let before = w.elapsed_moves();
    let (off_slot, off_denial) = find_action(&w, katana, "fireweapon_on").unwrap();
    assert_eq!(off_denial, None);
    let report = w.use_item(katana, off_slot).unwrap();
    assert_eq!(report.moves, 0);
    assert_eq!(w.elapsed_moves(), before);
    assert_eq!(name(&w, katana), "firekatana_off");
    assert!(!w.tool_running(katana));
    assert_eq!(w.running_charges(katana), Some(1));

    let (slot, _) = find_action(&w, katana, "fireweapon_off").unwrap();
    w.use_item(katana, slot).unwrap();
    assert_eq!(name(&w, katana), "firekatana_on");
    assert_eq!(w.running_charges(katana), Some(0));

    w.advance_time(21 * 100).unwrap();
    assert_eq!(name(&w, katana), "firekatana_off");
    assert!(!w.tool_running(katana));
    assert_eq!(w.stopped_tools().last().unwrap().cause, ToolStop::Empty);
}

/// Checks: a lit flaming weapon keeps its running state and remaining fuel
/// across save and restore, and reverts via `ToolStop::Auto` when
/// `auto_extinguish_chance` hits. Why: lit state must persist and auto-out
/// must match BN `one_in(auto_extinguish_chance)`. How: snapshot and reload a
/// lit `firekatana_on` with 10 charges, then test a custom item with
/// `auto_extinguish_chance: 1`.
#[test]
fn lit_state_persists_and_auto_extinguishes() {
    let mut w = game(data(), Wave::CURRENT);
    let katana = give(&mut w, "firekatana_off", 10);
    let (slot, _) = find_action(&w, katana, "fireweapon_off").unwrap();
    w.use_item(katana, slot).unwrap();
    assert_eq!(name(&w, katana), "firekatana_on");
    assert!(w.tool_running(katana));
    assert_eq!(w.running_charges(katana), Some(9));

    let mut reloaded = reload(&w, game(data(), Wave::CURRENT));
    assert_eq!(name(&reloaded, katana), "firekatana_on");
    assert!(reloaded.tool_running(katana));
    assert_eq!(reloaded.running_charges(katana), Some(9));
    // Advancing 181 seconds drains the remaining 9 charges (20 s each) plus
    // the final empty tick (or reverts after 10 * 20 + 1).
    reloaded.advance_time(201 * 100).unwrap();
    assert_eq!(name(&reloaded, katana), "firekatana_off");
    assert!(!reloaded.tool_running(katana));

    let custom = Catalog::from_json(
        &json!([
            {"type": "terrain", "id": "t_floor", "name": "floor", "move_cost": 2,
             "symbol": ".", "flags": "TRANSPARENT"},
            {"type": "AMMO", "id": "test_fuel", "name": "test fuel", "weight": "1 g",
             "volume": "1 ml", "symbol": "=", "ammo_type": "gasoline"},
            {"type": "TOOL", "id": "blade_off", "name": "blade (off)", "weight": "1 kg",
             "volume": "1 L", "symbol": "/", "bashing": 5, "cutting": 10,
             "ammo": ["gasoline"], "charges_per_use": 1, "max_charges": 20,
             "use_action": {"type": "fireweapon_off", "target_id": "blade_on", "moves": 5}},
            {"type": "TOOL", "id": "blade_on", "copy-from": "blade_off", "name": "blade (on)",
             "turns_per_charge": 20, "revert_to": "blade_off",
             "use_action": {"type": "fireweapon_on", "auto_extinguish_chance": 1}}
        ])
        .to_string(),
    )
    .unwrap();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["............"],"fill_ter":"t_floor"})).unwrap();
    let mut cw = World::new(spec.build(&custom).unwrap(), HERE).unwrap();
    cw.enable_wave(Wave::CURRENT).unwrap();
    cw.set_survivor(Survivor::new(&custom)).unwrap();
    cw.enable_injuries().unwrap();
    cw.enable_combat().unwrap();
    cw.enable_senses(Calendar::new(0, 12, 30).unwrap()).unwrap();
    let blade = give(&mut cw, "blade_off", 5);
    let (slot, _) = find_action(&cw, blade, "fireweapon_off").unwrap();
    cw.use_item(blade, slot).unwrap();
    assert_eq!(name(&cw, blade), "blade_on");
    cw.advance_time(100).unwrap();
    assert_eq!(name(&cw, blade), "blade_off");
    assert!(!cw.tool_running(blade));
    assert_eq!(cw.stopped_tools().last().unwrap().cause, ToolStop::Auto);
}

/// Checks: a wielded `FLAMING` weapon adds `rng(1, 8)` heat damage in melee
/// only when `COMBAT_FLAMING_WEAPONS` is open. Why: BN `melee_special_effects`
/// adds `DT_HEAT` `rng(1, 8)` for `flag_FLAMING`. How: strike a target with a
/// custom `FLAMING` blade under `Wave::CURRENT` and under `0.209.0`, and verify
/// heat damage appears only in the current wave.
#[test]
fn flaming_weapon_adds_heat_damage_in_melee() {
    let custom = Catalog::from_json(
        &json!([
            {"type": "terrain", "id": "t_floor", "name": "floor", "move_cost": 2,
             "symbol": ".", "flags": "TRANSPARENT"},
            {"type": "MONSTER", "id": "dummy", "name": "dummy", "hp": 100, "speed": 100,
             "melee_dice": 1, "melee_dice_sides": 1, "melee_skill": 0, "dodge": 0,
             "symbol": "Z", "color": "green"},
            {"type": "GENERIC", "id": "torch_sword", "name": "torch sword", "weight": "1 kg",
             "volume": "1 L", "symbol": "/", "bashing": 6, "cutting": 8, "to_hit": 5,
             "flags": ["FLAMING"]}
        ])
        .to_string(),
    )
    .unwrap();
    let run = |wave| {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["............"],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(&custom).unwrap(), HERE).unwrap();
        w.enable_wave(wave).unwrap();
        let mut survivor = Survivor::new(&custom);
        survivor.melee = 8;
        survivor.dexterity = 14;
        w.set_survivor(survivor).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_senses(Calendar::new(0, 12, 30).unwrap()).unwrap();
        let sword = w
            .give_starting_item(custom.item_kind("torch_sword").unwrap())
            .unwrap();
        w.wield_starting_item(sword).unwrap();
        assert_eq!(w.weapon_instance(), Some(sword));
        w.spawn_monster(BESIDE, "dummy").unwrap();
        for _ in 0..10 {
            w.apply(Action::Step(Direction::East));
            if let Some(report) = w.combat_report() {
                if let Some(attack) = report.attacks.last() {
                    let heat = attack
                        .damage
                        .iter()
                        .find(|d| d.kind == DamageType::Heat)
                        .map(|d| d.raw);
                    if attack.result != HitResult::Miss {
                        return heat;
                    }
                }
            }
        }
        panic!("expected a melee hit");
    };
    let heat = run(Wave::CURRENT).expect("FLAMING blade must deal heat damage");
    assert!((1..=8).contains(&heat), "expected 1..=8 heat, got {heat}");
    assert_eq!(run(Wave::of_release("0.209.0").unwrap()), None);
}

/// Checks: released wave `0.209.0` leaves `fireweapon_off` unavailable. Why:
/// new rules must stay behind `gates::COMBAT_FLAMING_WEAPONS`. How: create a
/// `0.209.0` world with `firekatana_off` and assert no `fireweapon_off` use is
/// listed.
#[test]
fn released_wave_hides_fireweapon_actions() {
    let mut w = game(data(), Wave::of_release("0.209.0").unwrap());
    let katana = give(&mut w, "firekatana_off", 10);
    assert!(find_action(&w, katana, "fireweapon_off").is_none());
}
