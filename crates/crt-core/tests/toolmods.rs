//! Tool modifications: fitting, removal, what a mod changes and saves. The
//! numbers are those of the BN files and of a BN capture of the same items.

use crt_core::{
    character::{CharacterOptions, FittedToolMod},
    crafting::{ItemWork, RecipeCatalog},
    Action, Calendar, Catalog, MapSpec, Outcome, Point, Survivor, ToolModDenial, ToolModJob,
    ToolModOffer, Wave, World,
};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};

const HERE: Point = Point { x: 1, y: 0 };
const BESIDE: Point = Point { x: 2, y: 0 };
const MEDIUM_MOD: &str = "magazine_battery_medium_mod";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| Catalog::load(&root()).unwrap())
}

fn recipes() -> &'static RecipeCatalog {
    data().recipe_catalog().unwrap()
}

fn game_of(wave: Wave) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["............"],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HERE).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_senses(Calendar::new(0, 12, 30).unwrap()).unwrap();
    w.set_manual_pickup(true);
    w
}

fn game() -> World<'static> {
    game_of(Wave::CURRENT)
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

/// A survivor with a backpack on, so that several things fit.
fn packed() -> World<'static> {
    packed_of(Wave::CURRENT)
}

fn packed_of(wave: Wave) -> World<'static> {
    let mut w = game_of(wave);
    let pack = give(&mut w, "backpack");
    if !w.instance(pack).unwrap().equipped {
        w.apply(Action::ToggleInstance(pack));
    }
    w
}

/// As `charged`, but the items stay on the floor for a later pickup.
fn charged_later<const N: usize>(items: [(&str, u32); N]) -> (World<'static>, [u64; N]) {
    let mut w = game();
    let pack = w.place_single_by_id(BESIDE, "backpack").unwrap();
    let placed = items.map(|(id, charges)| {
        let item = w.place_single_by_id(BESIDE, id).unwrap();
        w.set_initial_charge(item, charges).unwrap();
        item
    });
    w.apply(Action::Pickup(pack));
    if !w.instance(pack).unwrap().equipped {
        w.apply(Action::ToggleInstance(pack));
    }
    (w, placed)
}

fn text(w: &World<'_>) -> String {
    serde_json::to_string(&w.snapshot().unwrap()).unwrap()
}

/// Save, load into a fresh game and save again.
fn reload(w: &World<'_>) -> World<'static> {
    let saved = w.snapshot().unwrap();
    let mut copy = game();
    copy.restore_snapshot(&saved, |_| unreachable!("one zone"))
        .unwrap();
    assert_eq!(text(&copy), text(w));
    copy
}

fn all(w: &World<'_>, id: &str) -> Vec<u64> {
    w.instances()
        .filter(|it| w.item_id(it.kind) == id)
        .map(|it| it.id)
        .collect()
}

fn offer(w: &World<'_>, tool: u64) -> Option<ToolModOffer> {
    let found = w.toolmod_offers(recipes());
    found.into_iter().find(|it| it.tool == tool)
}

fn drop_it(w: &mut World<'_>, id: u64) {
    let position = w.player();
    w.apply(Action::Drop {
        id,
        count: 1,
        position,
    });
    assert!(w.instance(id).unwrap().position.is_some());
}

fn fit(w: &mut World<'_>, tool: u64, part: u64) {
    w.work_on_toolmod(recipes(), tool, ToolModJob::Fit { part })
        .unwrap();
}

fn cells<'a>(w: &World<'a>, tool: u64) -> Vec<&'a str> {
    let cells = w.tool_cells(tool).unwrap();
    cells.iter().map(String::as_str).collect()
}

fn mods<'a>(w: &'a World<'_>, tool: u64) -> Vec<(&'a str, bool)> {
    let parts = w.toolmods(tool).iter();
    parts.map(|p| (p.id.as_str(), p.fixed)).collect()
}

/// A survivor with a backpack on who then picks up items with `charges` of
/// their own. Charges must be set before any time passes.
fn charged<const N: usize>(items: [(&str, u32); N]) -> (World<'static>, [u64; N]) {
    let (mut w, placed) = charged_later(items);
    for item in placed {
        w.apply(Action::Pickup(item));
        assert!(w.instance(item).unwrap().position.is_none());
    }
    (w, placed)
}

/// Acceptance 1: BN lists only tools that the mod suits. A hammer is no tool
/// and a flashlight takes one mod only. The fit costs the 99 moves of
/// ACT_TOOLMOD_ADD and consumes the mod.
#[test]
fn a_mod_goes_into_a_compatible_tool_only() {
    let mut w = packed();
    let lamp = give(&mut w, "flashlight");
    let hammer = give(&mut w, "hammer");
    let part = give(&mut w, MEDIUM_MOD);
    assert!(offer(&w, hammer).is_none());
    let found = offer(&w, lamp).unwrap();
    assert_eq!(
        (found.denial, found.moves, found.lost_charge),
        (None, 99, 0)
    );
    let before = w.elapsed_moves();
    fit(&mut w, lamp, part);
    assert_eq!(w.elapsed_moves() - before, 99);
    assert!(w.instance(part).is_none(), "the mod is inside the tool");
    assert_eq!(mods(&w, lamp), [(MEDIUM_MOD, true)]);
    let spare = give(&mut w, "magazine_battery_heavy_mod");
    assert!(offer(&w, lamp).is_none(), "one mod to a tool");
    let job = ToolModJob::Fit { part: spare };
    assert!(w.work_on_toolmod(recipes(), lamp, job).is_err());
    reload(&w);
}

/// Acceptance 1: BN refuses a tool with a cell inside. CRT holds a cell inside
/// a tool while it runs, so a lit flashlight takes no mod and stays as it was.
#[test]
fn a_tool_with_a_cell_inside_takes_no_mod() {
    let (mut w, _) = charged([("light_battery_cell", 30)]);
    let lamp = give(&mut w, "flashlight");
    let found = w.item_uses().into_iter().find(|it| it.item == lamp);
    w.use_item(lamp, found.unwrap().slot).unwrap();
    assert!(w.tool_running(lamp));
    let part = give(&mut w, MEDIUM_MOD);
    assert_eq!(
        offer(&w, lamp).unwrap().denial,
        Some(ToolModDenial::Running)
    );
    let before = text(&w);
    let job = ToolModJob::Fit { part };
    assert!(w.work_on_toolmod(recipes(), lamp, job).is_err());
    assert_eq!(text(&w), before);
}

/// Acceptance 1 and 2: elec_shears hold 100 charges of their own. BN unloads
/// them first, at half the reload cost of 104 moves, and the charge is gone.
/// The tool then takes the four medium cells instead. A smart_phone has
/// NO_RELOAD, so BN does not list it for a mod that changes cells, and with
/// NO_UNLOAD its charge stops the removal of a mod.
#[test]
fn a_built_in_charge_is_unloaded_first() {
    let (mut w, [shears, phone]) = charged([("elec_shears", 100), ("smart_phone", 5)]);
    let part = give(&mut w, MEDIUM_MOD);
    assert_eq!(
        (w.tool_charges(shears), w.tool_capacity(shears)),
        (Some(100), 100)
    );
    let weight = w.dimensions(w.instance(shears).unwrap());
    assert_eq!(weight, (1_200_000, 1200));
    let found = offer(&w, shears).unwrap();
    assert_eq!((found.lost_charge, found.moves), (100, 99 + 52));
    fit(&mut w, shears, part);
    assert_eq!((w.tool_charges(shears), w.tool_capacity(shears)), (None, 0));
    assert_eq!(cells(&w, shears).len(), 4);
    assert!(cells(&w, shears).contains(&"medium_battery_cell"));
    assert_eq!(w.dimensions(w.instance(shears).unwrap()), (1_342_000, 1200));
    assert!(all(&w, "battery").is_empty());
    reload(&w);

    give(&mut w, "magazine_battery_light_mod");
    assert!(offer(&w, phone).is_none(), "NO_RELOAD");
    w.update_item_state(phone, |s| {
        s.toolmods.push(FittedToolMod {
            id: "battery_ups".into(),
            ..Default::default()
        });
    })
    .unwrap();
    give(&mut w, "screwdriver");
    let refused = ToolModDenial::Charged { rechargeable: true };
    assert_eq!(offer(&w, phone).unwrap().denial, Some(refused));
    assert!(w
        .work_on_toolmod(recipes(), phone, ToolModJob::Remove)
        .is_err());
}

/// A 500 ml cell sticks 400 ml out of the flashlight's original 100 ml well.
/// Fit a real adapter and check that switching on keeps the overhang and mass.
#[test]
fn an_oversize_cell_only_partly_fits_the_running_lamp() {
    let (mut w, [cell]) = charged([("medium_battery_cell", 40)]);
    let lamp = give(&mut w, "flashlight");
    let part = give(&mut w, MEDIUM_MOD);
    fit(&mut w, lamp, part);
    w.load_tool_cell(lamp, cell).unwrap();
    // 200 g lamp, 142 g adapter, 750 g cell.
    let size = |w: &World| w.dimensions(w.instance(lamp).unwrap());
    assert_eq!(size(&w), (1_092_000, 500));
    let before = w.load();
    let slot = w
        .item_uses()
        .into_iter()
        .find(|it| it.item == lamp)
        .unwrap()
        .slot;
    w.use_item(lamp, slot).unwrap();
    let w = reload(&w);
    assert_eq!(w.running_charges(lamp), Some(39));
    assert_eq!(size(&w), (1_092_000, 500));
    assert_eq!(w.load(), before);
}

/// Acceptance 2 and 3: the medium mod replaces the light cells of a flashlight
/// with the medium ones, which power it. The car battery mod of a soldering
/// iron also takes every cell that reloads_like a listed one, as BN loads it.
#[test]
fn a_mod_changes_the_cells() {
    let mut w = packed();
    let lamp = give(&mut w, "flashlight");
    assert!(cells(&w, lamp).contains(&"light_battery_cell"));
    let part = give(&mut w, MEDIUM_MOD);
    fit(&mut w, lamp, part);
    let found = cells(&w, lamp);
    assert!(found.contains(&"medium_battery_cell"));
    assert!(!found.contains(&"light_battery_cell"));

    let items = [("light_battery_cell", 30), ("medium_battery_cell", 40)];
    let (mut w, [light, cell]) = charged_later(items);
    let lamp = give(&mut w, "flashlight");
    let part = give(&mut w, MEDIUM_MOD);
    fit(&mut w, lamp, part);
    w.apply(Action::Pickup(light));
    let dark = w.item_uses().into_iter().find(|it| it.item == lamp);
    assert!(
        dark.unwrap().denial.is_some(),
        "a light cell no longer fits"
    );
    w.apply(Action::Pickup(cell));
    let lit = w
        .item_uses()
        .into_iter()
        .find(|it| it.item == lamp)
        .unwrap();
    w.use_item(lamp, lit.slot).unwrap();
    assert!(w.tool_running(lamp));
    let mut w = reload(&w);
    w.advance_time(60 * 100).unwrap();
    assert!(w.tool_running(lamp));

    let iron = give(&mut w, "soldering_iron");
    let car = give(&mut w, "magazine_battery_mod");
    fit(&mut w, iron, car);
    let found = cells(&w, iron);
    for id in [
        "storage_battery",
        "medium_storage_battery",
        "small_storage_battery",
        "battery_car",
        "battery_motorbike",
        "battery_motorbike_small",
        "huge_atomic_battery_cell",
    ] {
        assert!(found.contains(&id), "{id}: {found:?}");
    }
}

/// Acceptance 4: a mod that the survivor fits is IRREMOVABLE. A mod without
/// that tag comes out with a screwdriver, at once and into the pack, and the
/// tool has its own cells again. Without a screwdriver nothing moves.
#[test]
fn only_a_mod_without_irremovable_comes_out() {
    let mut w = packed();
    let lamp = give(&mut w, "flashlight");
    let part = give(&mut w, MEDIUM_MOD);
    fit(&mut w, lamp, part);
    let driver = give(&mut w, "screwdriver");
    assert!(offer(&w, lamp).is_none());
    assert!(w
        .work_on_toolmod(recipes(), lamp, ToolModJob::Remove)
        .is_err());

    let plain = give(&mut w, "flashlight");
    w.update_item_state(plain, |s| {
        s.toolmods.push(FittedToolMod {
            id: MEDIUM_MOD.into(),
            damage: 1,
            ..Default::default()
        });
    })
    .unwrap();
    drop_it(&mut w, driver);
    w.apply(Action::Wait);
    let found = offer(&w, plain).unwrap();
    assert_eq!(found.denial, Some(ToolModDenial::NoScrewdriver));
    w.apply(Action::Pickup(driver));
    assert_eq!(offer(&w, plain).unwrap().denial, None);
    let mut w = reload(&w);
    let before = w.elapsed_moves();
    let report = w
        .work_on_toolmod(recipes(), plain, ToolModJob::Remove)
        .unwrap();
    assert_eq!((w.elapsed_moves() - before, report.dropped), (0, false));
    assert!(mods(&w, plain).is_empty());
    assert_eq!(mods(&w, lamp), [(MEDIUM_MOD, true)]);
    assert!(cells(&w, plain).contains(&"light_battery_cell"));
    let back = all(&w, MEDIUM_MOD);
    assert_eq!(back.len(), 1);
    reload(&w);
}

/// Acceptance 4: dismantling a tool gives back the mods that could be taken
/// out and loses the fixed ones, as BN's disassembly does.
#[test]
fn dismantling_returns_only_removable_mods() {
    for fixed in [false, true] {
        let mut w = packed();
        let plate = give(&mut w, "hotplate");
        w.update_item_state(plate, |s| {
            s.toolmods.push(FittedToolMod {
                id: MEDIUM_MOD.into(),
                fixed,
                ..Default::default()
            });
        })
        .unwrap();
        give(&mut w, "screwdriver");
        w.item_work(recipes(), plate, ItemWork::Dismantle).unwrap();
        assert!(w.instance(plate).is_none());
        assert_eq!(all(&w, MEDIUM_MOD).len(), usize::from(!fixed));
        reload(&w);
    }
}

/// Acceptance 5: before `items-ups`, battery_ups is not offered and a tool
/// that already holds one keeps its own cells. In the current wave, UPS
/// replaces the tool's internal battery slots.
#[test]
fn a_ups_mod_is_not_offered_and_changes_nothing() {
    let mut w = packed();
    let plate = give(&mut w, "hotplate");
    give(&mut w, "battery_ups");
    if w.in_wave(crt_core::gates::ITEMS_UPS) {
        w.update_item_state(plate, |s| {
            s.toolmods.push(FittedToolMod {
                id: "battery_ups".into(),
                fixed: true,
                ..Default::default()
            });
        })
        .unwrap();
        assert!(cells(&w, plate).is_empty());
        reload(&w);
        return;
    }
    assert!(offer(&w, plate).is_none());
    let own: Vec<String> = cells(&w, plate).iter().map(|s| (*s).into()).collect();
    w.update_item_state(plate, |s| {
        s.toolmods.push(FittedToolMod {
            id: "battery_ups".into(),
            fixed: true,
            ..Default::default()
        });
    })
    .unwrap();
    assert_eq!(cells(&w, plate), own);
    assert_eq!(w.dimensions(w.instance(plate).unwrap()).0, 2_977_000);
    reload(&w);
}

/// Acceptance 6: the mod is part of the tool, so it stays through a drop, a
/// vehicle hold, a reload and a pickup.
#[test]
fn a_mod_follows_the_tool_to_the_floor_and_into_a_vehicle() {
    let spec = || -> MapSpec {
        serde_json::from_value(json!({"rows":vec![".".repeat(30);30],"fill_ter":"t_pavement"}))
            .unwrap()
    };
    let calendar = Calendar::new(45, 12, 30).unwrap();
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
    let mut w = start();
    w.spawn_vehicle(
        "ice_cream_cart",
        Point { x: 10, y: 10 },
        crt_core::Direction::East,
        0,
    )
    .unwrap();
    let kind = |id| data().item_kind(id).unwrap();
    let part = w.give_starting_item(kind(MEDIUM_MOD)).unwrap();
    let lamp = w.give_starting_item(kind("flashlight")).unwrap();
    fit(&mut w, lamp, part);
    let load = |w: &World<'static>| {
        let mut copy = start();
        copy.restore_snapshot(&w.snapshot().unwrap(), |_| Ok(start()))
            .unwrap();
        assert_eq!(text(&copy), text(w));
        copy
    };
    drop_it(&mut w, lamp);
    let mut w = load(&w);
    assert_eq!(mods(&w, lamp), [(MEDIUM_MOD, true)]);
    w.apply(Action::Pickup(lamp));
    w.vehicle_action(1, crt_core::vehicles::VehicleAction::Store(lamp))
        .unwrap();
    let w = load(&w);
    assert!(w.vehicle(1).unwrap().cargo.contains(&lamp));
    assert_eq!(mods(&w, lamp), [(MEDIUM_MOD, true)]);
}

/// A campaign of an earlier release has no offers, refuses the work, saves
/// the same bytes as before and refuses a save that carries a mod.
#[test]
fn an_earlier_campaign_does_not_fit_mods() {
    let wave = Wave::of_release("0.209.0").unwrap();
    let mut w = packed_of(wave);
    let lamp = give(&mut w, "flashlight");
    let part = give(&mut w, MEDIUM_MOD);
    assert!(w.toolmod_offers(recipes()).is_empty());
    let before = text(&w);
    let job = ToolModJob::Fit { part };
    assert!(w.work_on_toolmod(recipes(), lamp, job).is_err());
    assert_eq!(text(&w), before);
    assert!(!before.contains("toolmods"));
    assert!(cells(&w, lamp).contains(&"light_battery_cell"));

    let mut modded = packed();
    let lamp = give(&mut modded, "flashlight");
    let part = give(&mut modded, MEDIUM_MOD);
    fit(&mut modded, lamp, part);
    let mut old = game_of(wave);
    let saved = modded.snapshot().unwrap();
    assert!(old.restore_snapshot(&saved, |_| unreachable!()).is_err());
}

/// The Power Armor Soldier starts with a two_way_radio that names battery_ups
/// as its contents. BN puts the mod into the radio without the IRREMOVABLE
/// tag. An earlier rule set still hands out two items.
#[test]
fn a_profession_starts_with_its_mod_inside_the_radio() {
    let data = Catalog::load_for_mission(&root()).unwrap();
    let characters = data.character_catalog().unwrap();
    let job = "power_armor_soldier";
    let scene = characters
        .scenarios
        .keys()
        .find(|scene| characters.permits(scene, job))
        .unwrap();
    let chosen = CharacterOptions {
        scenario: scene.clone(),
        profession: job.into(),
        freeform: true,
        ..Default::default()
    };
    let profile = characters.create(&data, &chosen, 42).unwrap();
    for (wave, inside) in [
        (Wave::CURRENT, true),
        (Wave::of_release("0.209.0").unwrap(), false),
    ] {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["........"],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), HERE).unwrap();
        w.enable_wave(wave).unwrap();
        w.equip_profile(&profile).unwrap();
        let radio = all(&w, "two_way_radio")[0];
        let expected: &[_] = if inside {
            &[("battery_ups", false)]
        } else {
            &[]
        };
        assert_eq!(mods(&w, radio), expected);
        assert_eq!(all(&w, "battery_ups").len(), usize::from(!inside));
    }
}

/// A damaged save can name an unknown mod, a thing that is no mod, too much
/// damage or a mod in a thing that is no tool. Each fails as a whole.
#[test]
fn a_broken_mod_record_does_not_load() {
    let mut w = packed();
    let lamp = give(&mut w, "flashlight");
    let part = give(&mut w, MEDIUM_MOD);
    fit(&mut w, lamp, part);
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let original = saved.to_string();
    let mut replaced = 0;
    for (from, to) in [
        (
            r#""id":"magazine_battery_medium_mod""#,
            r#""id":"no_such_mod""#,
        ),
        (r#""id":"magazine_battery_medium_mod""#, r#""id":"hammer""#),
        (r#""fixed":true"#, r#""fixed":true,"damage":999999"#),
        (r#""id":"magazine_battery_medium_mod""#, r#""id":"""#),
    ] {
        let changed = original.replace(from, to);
        replaced += usize::from(changed != original);
        let bad: Value = serde_json::from_str(&changed).unwrap();
        let restored = serde_json::from_value(bad).map_err(anyhow::Error::from);
        let restored = restored.and_then(|s| game().restore_snapshot(&s, |_| unreachable!()));
        assert!(restored.is_err(), "{to}");
    }
    assert_eq!(replaced, 4);
}
