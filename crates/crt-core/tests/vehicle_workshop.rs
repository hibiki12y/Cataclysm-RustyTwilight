//! `veh-workshop`: jacks for `NEEDS_JACKING` parts and BN's `unfold_vehicle`
//! items.
use crt_core::{
    vehicles::{VehicleAction, VehicleWork},
    Action, Calendar, Catalog, DamageType,
    Direction::{self, East, West},
    MapSpec, Point, Survivor, Wave, World,
};
use serde_json::json;
use std::{collections::BTreeMap, path::Path, sync::OnceLock};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn floor() -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": vec![".".repeat(32); 32], "fill_ter": "t_pavement"}))
            .unwrap();
    World::new(spec.build(data()).unwrap(), p(9, 9)).unwrap()
}

fn yard(wave: Wave) -> World<'static> {
    let mut w = floor();
    w.enable_wave(wave).unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), Calendar::default())
        .unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_vehicle_assembly().unwrap();
    w
}

fn old() -> World<'static> {
    yard(Wave::of_release("0.209.0").unwrap())
}

fn new() -> World<'static> {
    yard(Wave::CURRENT)
}

fn bytes(w: &World<'_>) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}

fn resume(mut fresh: World<'static>, w: &World<'_>) -> World<'static> {
    fresh
        .restore_snapshot(&serde_json::from_slice(&bytes(w)).unwrap(), |_| Ok(floor()))
        .unwrap();
    assert_eq!(bytes(w), bytes(&fresh));
    fresh
}

fn beside(w: &World<'_>, side: Direction) -> Point {
    w.player().neighbor(side).unwrap()
}

fn drop_item(w: &mut World<'_>, id: &str) -> u64 {
    let at = beside(w, West);
    w.place_single_by_id(at, id).unwrap()
}

/// Put an item into the survivor's hands or a worn bag.
fn carry(w: &mut World<'_>, id: &str) -> u64 {
    let bag = drop_item(w, "duffelbag");
    let _ = w.apply(Action::Pickup(bag));
    if !w.instance(bag).unwrap().equipped {
        let _ = w.apply(Action::ToggleInstance(bag));
    }
    let item = drop_item(w, id);
    let _ = w.apply(Action::Pickup(item));
    assert!(w.instance(item).unwrap().position.is_none(), "carry {id}");
    item
}

fn mechanic() -> BTreeMap<String, u8> {
    BTreeMap::from([("mechanics".to_owned(), 10)])
}

/// A car with one of its wheels beside the survivor, and that wheel.
fn parked_car(w: &mut World<'_>) -> (u32, usize) {
    let parts = data().vehicle_catalog().unwrap().parts();
    for (x, y) in (5..20).flat_map(|x| (5..20).map(move |y| (x, y))) {
        let mut next = w.clone();
        let Ok(car) = next.spawn_vehicle("car", p(x, y), East, 0) else {
            continue;
        };
        let v = next.vehicle(car).unwrap();
        let found = v.parts.iter().position(|part| {
            let at = v.position(part.offset).unwrap();
            let flags = &parts[&part.part].flags;
            flags.contains("NEEDS_JACKING") && flags.contains("WHEEL") && next.can_access_items(at)
        });
        if let Some(wheel) = found {
            *w = next;
            return (car, wheel);
        }
    }
    panic!("no place for a car");
}

/// What: a car wheel comes off and goes on only with a jack that can lift the
/// car, and the preview names the missing level. Why: acceptance 1 (BN
/// `NEEDS_JACKING`). How: try with a wrench only, then add a jack; an older
/// campaign removes the same wheel without one.
#[test]
fn a_wheel_of_a_car_needs_a_jack() {
    let recipes = data().recipe_catalog().unwrap();
    let mut w = new();
    let (car, index) = parked_car(&mut w);
    let part = w.vehicle(car).unwrap().parts[index].clone();
    drop_item(&mut w, "wrench");
    let remove = VehicleWork::Remove(index);
    let need = w.vehicle_jacking(car, &remove).unwrap();
    assert!(need.level > 1 && !need.jack && !need.met(), "{need:?}");
    let before = bytes(&w);
    let refused = w.vehicle_work(car, remove.clone(), recipes, &mechanic());
    assert!(refused.unwrap_err().to_string().contains("jack"));
    assert_eq!(bytes(&w), before);

    drop_item(&mut w, "jack");
    assert!(w.vehicle_jacking(car, &remove).unwrap().met());
    let mut w = resume(new(), &w);
    w.vehicle_work(car, remove.clone(), recipes, &mechanic())
        .unwrap();
    let back = VehicleWork::Install {
        part: part.part.clone(),
        offset: part.offset,
    };
    assert!(w.vehicle_jacking(car, &back).unwrap().met());
    w.vehicle_work(car, back, recipes, &mechanic()).unwrap();
    resume(new(), &w);

    let mut o = old();
    let (car, _) = parked_car(&mut o);
    drop_item(&mut o, "wrench");
    assert_eq!(o.vehicle_jacking(car, &remove), None);
    o.vehicle_work(car, remove, recipes, &mechanic()).unwrap();
}

/// What: each of BN's seven `unfold_vehicle` items builds its vehicle, takes
/// its time, fills the battery only where the data says so and asks for its
/// tools. Why: acceptance 2. How: unfold every item beside the survivor.
#[test]
fn every_unfold_item_builds_its_vehicle() {
    let cases = [
        ("folding_bicycle", "bicycle", 500, false),
        ("folding_skateboard", "skateboard", 0, false),
        ("folding_wagon", "folding_wagon", 100, false),
        ("sea_scooter", "sea_scooter", 0, false),
        ("inflatable_boat", "inflatable_boat", 15_000, false),
        ("delivery_drone_item", "delivery_drone", 0, true),
        ("combat_drone_item", "combat_drone", 0, true),
    ];
    for (item, vehicle, moves, full) in cases {
        let mut w = new();
        let id = drop_item(&mut w, item);
        assert!(w.unfolds_vehicle(id), "{item}");
        let at = p(10, 10);
        if item == "inflatable_boat" {
            let before = bytes(&w);
            let refused = w.unfold_item(id, at).unwrap_err().to_string();
            assert!(refused.contains("hand_pump"), "{refused}");
            assert_eq!(bytes(&w), before);
            carry(&mut w, "hand_pump");
        }
        let (car, report) = w
            .unfold_item(id, at)
            .unwrap_or_else(|e| panic!("{item} {e}"));
        assert_eq!(report.elapsed, moves, "{item}");
        assert!(w.instance(id).is_none(), "{item}");
        let v = w.vehicle(car).unwrap();
        assert_eq!(v.prototype, vehicle);
        assert_eq!(v.battery_j > 0, full, "{item}");
        resume(new(), &w);
    }
}

/// A disabled switch must not make a folded vehicle impossible to load.
#[test]
fn a_folded_bicycle_keeps_its_paused_cruise_switch() {
    let mut w = new();
    let item = drop_item(&mut w, "folding_bicycle");
    let at = p(10, 10);
    let (bike, _) = w.unfold_item(item, at).unwrap();
    w.set_vehicle_cruise(bike, Some(2)).unwrap();
    w.toggle_vehicle_cruise(bike).unwrap();
    let packed = w.fold_vehicle(bike).unwrap().produced[0];
    let mut w = resume(new(), &w);
    w.unfold_item(packed, at).unwrap();
    assert_eq!(w.vehicle_cruise(bike), None);
    w.toggle_vehicle_cruise(bike).unwrap();
    assert_eq!(w.vehicle_cruise(bike), Some(2));
    let packed = w.fold_vehicle(bike).unwrap().produced[0];
    let mut w = resume(new(), &w);
    w.unfold_item(packed, at).unwrap();
    assert_eq!(w.vehicle_cruise(bike), Some(0));
}

/// What: a vehicle folded back into its item keeps damage and charge, and its
/// cargo lands on the ground as in BN `fold_up`. Why: acceptance 3. How: damage
/// and load a folding bicycle, fold, save, unfold; fold a used drone too.
#[test]
fn refolding_keeps_damage_charge_and_cargo() {
    let mut w = new();
    let item = drop_item(&mut w, "folding_bicycle");
    let at = p(10, 10);
    let (bike, _) = w.unfold_item(item, at).unwrap();
    w.damage_vehicle_part(bike, 0, DamageType::Bash, 30)
        .unwrap();
    let bottle = drop_item(&mut w, "bottle_plastic");
    w.vehicle_action(bike, VehicleAction::Store(bottle))
        .unwrap();
    let parts = w.vehicle(bike).unwrap().parts.clone();
    let packed = w.fold_vehicle(bike).unwrap().produced[0];
    let pack = w.instance(packed).unwrap();
    assert_eq!(w.item_id(pack.kind), "folding_bicycle");
    assert_eq!(w.instance(bottle).unwrap().position, Some(w.player()));
    assert!(w.vehicle(bike).unwrap().cargo.is_empty());
    let mut w = resume(new(), &w);
    w.unfold_item(packed, at).unwrap();
    assert_eq!(w.vehicle(bike).unwrap().parts, parts);
    assert_eq!(w.vehicles().count(), 1);
    resume(new(), &w);

    let mut w = new();
    let item = drop_item(&mut w, "delivery_drone_item");
    let (drone, _) = w.unfold_item(item, at).unwrap();
    let full = w.vehicle(drone).unwrap().battery_j;
    let cell = carry(&mut w, "medium_battery_cell");
    w.vehicle_action(
        drone,
        VehicleAction::Charge {
            item: cell,
            amount: 10,
        },
    )
    .unwrap();
    let used = w.vehicle(drone).unwrap().battery_j;
    assert!(used < full);
    let packed = w.fold_vehicle(drone).unwrap().produced[0];
    let mut w = resume(new(), &w);
    w.unfold_vehicle(drone, at).unwrap();
    assert!(w.instance(packed).is_none());
    assert_eq!(w.vehicle(drone).unwrap().battery_j, used);
}

/// What: without room the item and the clock stay as they were. Why:
/// acceptance 4. How: unfold onto a square that another vehicle holds, with a
/// new item and with a folded one.
#[test]
fn no_room_keeps_the_item_and_the_time() {
    let mut w = new();
    let at = p(10, 10);
    w.spawn_vehicle("skateboard", at, East, 0).unwrap();
    let item = drop_item(&mut w, "folding_bicycle");
    let before = bytes(&w);
    assert!(w.unfold_item(item, at).is_err());
    assert_eq!(bytes(&w), before);

    let free = p(10, 8);
    let (bike, _) = w.unfold_item(item, free).unwrap();
    let packed = w.fold_vehicle(bike).unwrap().produced[0];
    let before = bytes(&w);
    assert!(w.unfold_item(packed, at).is_err());
    assert_eq!(bytes(&w), before);
}

/// What: an older campaign has no unfold action. Why: released saves must
/// replay unchanged. How: the same item, gate closed.
#[test]
fn older_campaigns_do_not_unfold() {
    let mut w = old();
    let item = drop_item(&mut w, "folding_bicycle");
    assert!(!w.unfolds_vehicle(item));
    let before = bytes(&w);
    assert!(w.unfold_item(item, p(10, 10)).is_err());
    assert_eq!(bytes(&w), before);
}

/// What: a heavy non-`NEEDS_JACKING` part asks for `LIFT` or strength, a crane
/// or enough strength satisfies it, `NO_LIFT_REQ` skips it, and older waves
/// skip it too. Why: `veh-workshop` `LIFT` requirement. How: spawn a custom
/// vehicle with `engine_v8` (250 kg) and `storage_battery_removable`, check
/// refusal, add `engine_crane` (`crane_small`), remove, reload, check old wave.
#[test]
fn heavy_non_jacking_part_requires_lift_or_strength() {
    let recipes = data().recipe_catalog().unwrap();
    let mut w = new();
    let spawn_with_v8 = |w: &mut World<'static>| -> (u32, usize, usize) {
        let (mut copy, id) = (5u16..20)
            .flat_map(|x| (5u16..20).map(move |y| (x, y)))
            .find_map(|(x, y)| {
                let mut next = w.clone();
                let id = next.spawn_vehicle("car", p(x, y), East, 0).ok()?;
                let v = next.vehicle(id)?;
                let eng = v
                    .parts
                    .iter()
                    .find(|part| part.part.starts_with("engine_"))?;
                let eng_at = v.position(eng.offset)?;
                next.can_access_items(eng_at).then_some((next, id))
            })
            .expect("a car with its engine in reach");
        let mut snap = serde_json::to_value(copy.snapshot().unwrap()).unwrap();
        let parts = snap["vehicles"]["vehicles"][0]["parts"]
            .as_array_mut()
            .unwrap();
        let eng = parts
            .iter()
            .position(|part| part["part"].as_str().unwrap().starts_with("engine_"))
            .unwrap();
        parts[eng]["part"] = json!("engine_v8");
        let bat = parts.len();
        parts.push(
            json!({"part":"storage_battery_removable","offset":[0,0],"hp":100,"fuel":null,"charges":0}),
        );
        copy.restore_snapshot(&serde_json::from_value(snap).unwrap(), |_| Ok(floor()))
            .unwrap();
        *w = copy;
        (id, eng, bat)
    };
    let (id, eng, bat) = spawn_with_v8(&mut w);
    let remove = VehicleWork::Remove(eng);
    let need = w.vehicle_jacking(id, &remove).unwrap();
    assert!(need.lift && !need.met() && need.strength == 25, "{need:?}");
    // `NO_LIFT_REQ` skips the lift requirement even for a heavy battery.
    assert_eq!(w.vehicle_jacking(id, &VehicleWork::Remove(bat)), None);

    drop_item(&mut w, "wrench");
    let before = bytes(&w);
    let err = w
        .vehicle_work(id, remove.clone(), recipes, &mechanic())
        .unwrap_err()
        .to_string();
    assert!(err.contains("lift"), "{err}");
    assert_eq!(bytes(&w), before);

    // An `engine_crane` (`LIFT 7`) satisfies the requirement.
    let player = w.player();
    let placed = (-2i32..=2)
        .flat_map(|dx| (-2i32..=2).map(move |dy| (dx, dy)))
        .any(|(dx, dy)| {
            let at = p(
                (i32::from(player.x) + dx) as u16,
                (i32::from(player.y) + dy) as u16,
            );
            w.spawn_vehicle("engine_crane", at, East, 0).is_ok()
        });
    assert!(placed, "no room for engine_crane");
    let met = w.vehicle_jacking(id, &remove).unwrap();
    assert!(met.lift && met.jack && met.met(), "{met:?}");
    let w = resume(new(), &w);
    assert!(w.vehicle_jacking(id, &remove).unwrap().met());

    // Older wave has no `LIFT` requirement.
    let mut o = old();
    let (oid, oeng, _) = spawn_with_v8(&mut o);
    assert_eq!(o.vehicle_jacking(oid, &VehicleWork::Remove(oeng)), None);
}

/// What: piloting a rideable mech grants its strength and jack/lift rating for
/// both `NEEDS_JACKING` and `LIFT` parts. Why: `veh-workshop` ridden mech jack
/// and strength. How: import a BN save with `mon_mech_lifter`, mount it, park a
/// car with `engine_v8` and a wheel, verify `vehicle_jacking` and checkpoint.
#[test]
fn ridden_mech_provides_jack_lift_and_strength() {
    let load_mech = || {
        use std::{
            fs,
            sync::atomic::{AtomicUsize, Ordering},
        };
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "crt-mech-jack-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(dir.join("maps/0.0.0")).unwrap();
        let bat = json!({"typeid":"huge_atomic_battery_cell","contents":{"items":[{"typeid":"battery","charges":5000}]}});
        let sav = json!({"turn":43200,"player":{
            "name":"Pilot","abs_pos":[5,5,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
            "skills":{"mechanics":8},"stamina":8000},
            "active_monsters":[{"typeid":"mon_mech_lifter","pos_abs":[6,5,0],"hp":150,"friendly":-1,
                "battery_item":bat}]});
        let path = dir.join("test.sav");
        fs::write(&path, format!("# version 30\n{sav}")).unwrap();
        let map = json!([{"version":30,"coordinates":[0,0,0],"terrain":[["t_pavement",144]]}]);
        fs::write(dir.join("maps/0.0.0/0.0.0.map"), map.to_string()).unwrap();
        let save = crt_core::BnSave::load_world(&path, data()).unwrap();
        fs::remove_dir_all(dir).unwrap();
        save
    };
    let build = |save: &crt_core::BnSave| {
        let mut w = save.build_nearby(data()).unwrap();
        w.import_bn_save(save).unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        w.enable_lifecycle(81).unwrap();
        w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
            .unwrap();
        w.enable_vehicle_assembly().unwrap();
        w.enable_mobility(0).unwrap();
        w.enable_environment(save.calendar(), 9).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        save.populate_nearby(&mut w).unwrap();
        w.enable_web_fields().unwrap();
        w.enable_resident_webs().unwrap();
        w.enable_animal_mounts(175).unwrap();
        w.enable_animal_care().unwrap();
        w.enable_native_rescue_dogs().unwrap();
        w.enable_native_animal_followers().unwrap();
        w.enable_native_pet_leashes().unwrap();
        save.apply_combat_conditions(&mut w).unwrap();
        w.enable_mounted_travel().unwrap();
        w.enable_native_mount_fear().unwrap();
        w.enable_native_pet_orders().unwrap();
        w.enable_native_pet_bags().unwrap();
        w.enable_native_pet_storage().unwrap();
        w.enable_native_pet_stairs().unwrap();
        w.enable_native_mount_stairs().unwrap();
        w.enable_native_pet_stash().unwrap();
        w.enable_native_pet_stash_activity().unwrap();
        w.enable_native_mounted_combat().unwrap();
        if !w.ranged_enabled() {
            w.enable_ranged().unwrap();
        }
        w.enable_native_pet_push().unwrap();
        w.enable_native_companions().unwrap();
        w
    };
    let save = load_mech();
    let mut w = build(&save);
    let here = w.player();
    let (mut w_car, car) = (-4i32..=4)
        .flat_map(|dx| (-4i32..=4).map(move |dy| (dx, dy)))
        .find_map(|(dx, dy)| {
            let at = p(
                (i32::from(here.x) + dx) as u16,
                (i32::from(here.y) + dy) as u16,
            );
            let mut next = w.clone();
            let id = next.spawn_vehicle("car", at, East, 0).ok()?;
            let v = next.vehicle(id)?;
            let eng = v
                .parts
                .iter()
                .find(|part| part.part.starts_with("engine_"))?;
            let eng_at = v.position(eng.offset)?;
            (eng_at.x.abs_diff(here.x).max(eng_at.y.abs_diff(here.y)) <= 4).then_some((next, id))
        })
        .expect("a car near the pilot");
    std::mem::swap(&mut w, &mut w_car);
    let wheel = w
        .vehicle(car)
        .unwrap()
        .parts
        .iter()
        .position(|part| {
            data().vehicle_catalog().unwrap().parts()[&part.part]
                .flags
                .contains("NEEDS_JACKING")
        })
        .unwrap();
    let engine = w
        .vehicle(car)
        .unwrap()
        .parts
        .iter()
        .position(|part| part.part.starts_with("engine_"))
        .unwrap();
    let before_wheel = w.vehicle_jacking(car, &VehicleWork::Remove(wheel)).unwrap();
    let before_eng = w
        .vehicle_jacking(car, &VehicleWork::Remove(engine))
        .unwrap();
    assert!(!before_wheel.jack && before_wheel.available_strength == 8);
    assert!(before_eng.lift && !before_eng.jack && before_eng.available_strength == 8);

    w.mount_animal(East).unwrap();
    assert!(w.piloting_mech());
    let wheel_need = w.vehicle_jacking(car, &VehicleWork::Remove(wheel)).unwrap();
    let eng_need = w
        .vehicle_jacking(car, &VehicleWork::Remove(engine))
        .unwrap();
    assert!(wheel_need.jack && wheel_need.available_strength == 30 && wheel_need.met());
    assert!(eng_need.lift && eng_need.jack && eng_need.available_strength == 30 && eng_need.met());

    let snap = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let mut loaded = build(&save);
    loaded
        .restore_snapshot(
            &serde_json::from_value(snap.clone()).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(
        serde_json::to_value(loaded.snapshot().unwrap()).unwrap(),
        snap
    );
    let eng_after = loaded
        .vehicle_jacking(car, &VehicleWork::Remove(engine))
        .unwrap();
    assert!(eng_after.jack && eng_after.available_strength == 30 && eng_after.met());
}

/// What: unfolding a BN-imported `unfold_vehicle` item restores part damage
/// from `folding_bicycle_parts` (both JSON `base.damaged` and legacy HP ints),
/// survives save/reload, and stays disabled in older waves. Why: `veh-workshop`
/// BN folded damage restoration. How: import two `folding_bicycle` items with
/// `folding_bicycle_parts`, unfold both, verify HP, checkpoint, and check old wave.
#[test]
fn imported_unfold_item_restores_part_damage() {
    let import = |parts_var: &str, wave: Wave| {
        use std::{
            fs,
            sync::atomic::{AtomicUsize, Ordering},
        };
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "crt-unfold-hp-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(dir.join("maps/0.0.0")).unwrap();
        let bike =
            json!({"typeid":"folding_bicycle","item_vars":{"folding_bicycle_parts":parts_var}});
        let sav = json!({"turn":43200,"player":{
            "name":"Rider","abs_pos":[5,5,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
            "stamina":8000,"worn":[{"typeid":"backpack"}],"inv":[bike]}});
        let path = dir.join("test.sav");
        fs::write(&path, format!("# version 30\n{sav}")).unwrap();
        let map = json!([{"version":30,"coordinates":[0,0,0],"terrain":[["t_pavement",144]]}]);
        fs::write(dir.join("maps/0.0.0/0.0.0.map"), map.to_string()).unwrap();
        let mut save = crt_core::BnSave::load_world(&path, data()).unwrap();
        fs::remove_dir_all(dir).unwrap();
        if wave != Wave::CURRENT {
            let mut record = serde_json::to_value(&save).unwrap();
            record["wave"] = serde_json::to_value(wave).unwrap();
            save = serde_json::from_value(record).unwrap();
        }
        let mut w = save.build_nearby(data()).unwrap();
        w.import_bn_save(&save).unwrap();
        w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
            .unwrap();
        w.enable_vehicle_assembly().unwrap();
        (save, w)
    };
    let catalog = data().vehicle_catalog().unwrap();
    let probe = new().spawn_vehicle("bicycle", p(10, 10), East, 0).unwrap();
    let probe_w = {
        let mut w = new();
        w.spawn_vehicle("bicycle", p(10, 10), East, 0).unwrap();
        w
    };
    let first_part = probe_w.vehicle(probe).unwrap().parts[0].part.clone();
    let dur = catalog.parts()[&first_part].durability;
    let json_var = json!([{"id": first_part, "base": {"damaged": 2000}}]).to_string();
    let (save, mut w) = import(&json_var, Wave::CURRENT);
    let item = w
        .instances()
        .find(|it| w.item_id(it.kind) == "folding_bicycle")
        .unwrap()
        .id;
    let at = p(w.player().x, w.player().y + 1);
    let (bike, _) = w.unfold_item(item, at).unwrap();
    let hp = w.vehicle(bike).unwrap().parts[0].hp;
    assert_eq!(
        hp,
        dur - dur / 2,
        "expected half durability for damaged=2000"
    );

    let snap = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let mut loaded = import(&json_var, Wave::CURRENT).1;
    let _ = save;
    loaded
        .restore_snapshot(
            &serde_json::from_value(snap.clone()).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(loaded.vehicle(bike).unwrap().parts[0].hp, hp);

    // Legacy space-separated HP format with leading whitespace and > u16::MAX clamps to durability.
    let (_, mut legacy) = import(" 65536 9999", Wave::CURRENT);
    let item = legacy
        .instances()
        .find(|it| legacy.item_id(it.kind) == "folding_bicycle")
        .unwrap()
        .id;
    let (lbike, _) = legacy
        .unfold_item(item, p(legacy.player().x, legacy.player().y + 1))
        .unwrap();
    let first_dur = catalog.parts()[&legacy.vehicle(lbike).unwrap().parts[0].part].durability;
    assert_eq!(legacy.vehicle(lbike).unwrap().parts[0].hp, first_dur);
    let second_dur = catalog.parts()[&legacy.vehicle(lbike).unwrap().parts[1].part].durability;
    assert_eq!(legacy.vehicle(lbike).unwrap().parts[1].hp, second_dur);

    // JSON object `hp > u16::MAX` also clamps to durability instead of wrapping to 0.
    let huge_json = json!([{"id": first_part, "hp": 65536}]).to_string();
    let (_, mut huge) = import(&huge_json, Wave::CURRENT);
    let item = huge
        .instances()
        .find(|it| huge.item_id(it.kind) == "folding_bicycle")
        .unwrap()
        .id;
    let (hbike, _) = huge
        .unfold_item(item, p(huge.player().x, huge.player().y + 1))
        .unwrap();
    assert_eq!(huge.vehicle(hbike).unwrap().parts[0].hp, dur);

    // Older wave disables unfold.
    let (_, o) = import("12", Wave::of_release("0.209.0").unwrap());
    let oitem = o
        .instances()
        .find(|it| o.item_id(it.kind) == "folding_bicycle")
        .unwrap()
        .id;
    assert!(!o.unfolds_vehicle(oitem));
}
