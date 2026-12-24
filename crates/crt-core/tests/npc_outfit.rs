//! Starting gear for newly spawned residents (`N08:gear`) and physical item
//! preservation for imported resident inventories (`N04:gear`).
use std::path::Path;
use std::sync::OnceLock;

use crt_core::{BnSave, Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::{json, Value};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn world(wave: Wave) -> World<'static> {
    let data = data();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ["...", "...", "..."],
        "fill_ter": "t_floor"
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 1 }).unwrap();
    w.enable_wave(wave).unwrap();
    w.seed_combat(42);
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w
}

/// The catalog loads BN `npc_class` starting-gear override groups
/// (`worn_override`, `carry_override`, `weapon_override`) deterministically.
#[test]
fn catalog_loads_npc_class_gear_overrides() {
    let data = data();
    assert!(data.npc_class_gear_all().len() >= 70);
    let guard = data.npc_class_gear("NC_SUPERLABGUARD").unwrap();
    assert_eq!(
        guard.worn_override.as_deref(),
        Some("NC_SUPERLABGUARD_worn")
    );
    assert_eq!(
        guard.weapon_override.as_deref(),
        Some("NC_SUPERLABGUARD_rifle")
    );
    let apis = data.npc_class_gear("NC_APIS").unwrap();
    assert_eq!(apis.worn_override.as_deref(), Some("EMPTY_GROUP"));
    assert_eq!(apis.carry_override.as_deref(), Some("EMPTY_GROUP"));
    assert_eq!(apis.weapon_override.as_deref(), Some("EMPTY_GROUP"));
    let cyborg = data.npc_class_gear("NC_CYBORG").unwrap();
    assert_eq!(cyborg.weapon_override.as_deref(), Some("EMPTY_GROUP"));
    assert_eq!(cyborg.carry_override.as_deref(), Some("NC_CYBORG_carried"));
}

/// Newly spawned residents in the current wave receive `NpcGear` from class
/// groups without duplicating items into `npc.stock`; earlier waves leave
/// `gear` as `None`.
#[test]
fn spawn_equips_residents_only_in_current_wave_without_duplicating_stock() {
    let mut old = world(Wave::of_release("0.209.0").unwrap());
    old.enable_community(data().community_catalog().unwrap())
        .unwrap();
    let old_id = old
        .spawn_npc("NPC_evac_shelter_survivor", Point { x: 0, y: 1 })
        .unwrap();
    assert!(
        old.npc(old_id).unwrap().gear.is_none(),
        "pre-wave NPC must not have outfit"
    );

    let mut fresh = world(Wave::CURRENT);
    fresh
        .enable_community(data().community_catalog().unwrap())
        .unwrap();
    let id = fresh
        .spawn_npc("NPC_evac_shelter_survivor", Point { x: 0, y: 1 })
        .unwrap();
    let gear = fresh
        .npc(id)
        .unwrap()
        .gear
        .as_ref()
        .expect("current-wave NPC should receive starting gear");
    assert!(gear.ids().next().is_some());

    // Snapshot round-trip keeps equipped gear intact.
    let snap = fresh.snapshot().unwrap();
    let mut restored = world(Wave::CURRENT);
    restored
        .enable_community(data().community_catalog().unwrap())
        .unwrap();
    restored
        .spawn_npc("NPC_evac_shelter_survivor", Point { x: 0, y: 1 })
        .unwrap();
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    assert_eq!(fresh.npc(id).unwrap().gear, restored.npc(id).unwrap().gear);
}

/// Imported residents keep weapons, ammo and tools in physical `NpcGear.carried`
/// instead of converting them into abstract trader `stock`.
#[test]
fn imported_resident_keeps_weapons_ammo_and_tools_out_of_stock() {
    let dir = std::env::temp_dir().join(format!("crt-npc-outfit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("maps/-1.-1.0")).unwrap();
    let write = |name: &str, row: Value| {
        std::fs::write(dir.join(name), format!("# version 30\n{row}")).unwrap();
    };
    write(
        "test.sav",
        json!({
            "turn": 123,
            "player": {
                "id": 1, "name": "Explorer", "abs_pos": [-7, -7, 0],
                "str_max": 8, "dex_max": 8, "int_max": 8, "per_max": 8,
                "stamina": 8000, "active_missions": []
            },
            "active_monsters": []
        }),
    );
    write("master.gsav", json!({"active_missions": []}));
    write(
        "o.-1.-1",
        json!({
            "layers": vec![json!([["field", 32399], ["house_01", 1]]); 21],
            "npcs": [{
                "name": "Scav", "id": 2, "abs_pos": [-8, -7, 0],
                "my_fac": "no_faction", "myclass": "NC_SCAVENGER",
                "attitude": 1, "str_max": 9,
                "chatbin": {"first_topic": "TALK_NPC_EVAC_SURVIVOR"},
                "inv": [
                    {"typeid": "hammer"},
                    {"typeid": "glock_19"},
                    {"typeid": "9mm"},
                    {"typeid": "jerky"},
                    {"typeid": "bandages"},
                    {"typeid": "2x4"}
                ],
                "body": {"torso": {"hp_cur": 43, "hp_max": 87}}
            }]
        }),
    );
    std::fs::write(
        dir.join("maps/-1.-1.0/-1.-1.0.map"),
        json!([{"version": 30, "coordinates": [-1, -1, 0], "terrain": [["t_floor", 144]]}])
            .to_string(),
    )
    .unwrap();
    let save = BnSave::load_world(&dir.join("test.sav"), data()).unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    let mut w = save.build_nearby(data()).unwrap();
    w.import_bn_save(&save).unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    save.populate_nearby(&mut w).unwrap();

    let npc = w.npc(1).unwrap();
    // Plain trade goods (including `uses` / `bashing > 0` goods) stay in stock.
    assert_eq!(npc.stock.get("jerky"), Some(&1));
    assert_eq!(npc.stock.get("bandages"), Some(&1));
    assert_eq!(npc.stock.get("2x4"), Some(&1));
    // Weapon, ammo, and tool stay out of stock and inside physical `gear.carried`.
    assert!(!npc.stock.contains_key("hammer"));
    assert!(!npc.stock.contains_key("glock_19"));
    assert!(!npc.stock.contains_key("9mm"));
    let carried: Vec<&str> = npc
        .gear
        .as_ref()
        .expect("resident must have gear")
        .carried
        .iter()
        .filter_map(|&id| w.cargo_item(id).map(|i| w.item_id(i.kind)))
        .collect();
    assert!(carried.contains(&"hammer"), "carried={carried:?}");
    assert!(carried.contains(&"glock_19"), "carried={carried:?}");
    assert!(carried.contains(&"9mm"), "carried={carried:?}");
    assert!(!carried.contains(&"jerky"), "carried={carried:?}");
    assert!(!carried.contains(&"bandages"), "carried={carried:?}");
    assert!(!carried.contains(&"2x4"), "carried={carried:?}");
}

/// Spawning a resident after `elapsed_moves > 0` succeeds and round-trips
/// through snapshots (does not call `give_starting_item`).
#[test]
fn mid_game_npc_spawn_equips_gear_and_round_trips() {
    let mut w = world(Wave::CURRENT);
    w.enable_community(data().community_catalog().unwrap())
        .unwrap();
    w.apply(crt_core::Action::Wait);
    assert!(w.elapsed_moves() > 0);
    let id = w
        .spawn_npc("NPC_evac_shelter_survivor", Point { x: 0, y: 1 })
        .unwrap();
    let gear = w
        .npc(id)
        .unwrap()
        .gear
        .as_ref()
        .expect("mid-game NPC should receive starting gear");
    assert!(gear.ids().next().is_some());

    let snap = w.snapshot().unwrap();
    let mut restored = world(Wave::CURRENT);
    restored
        .enable_community(data().community_catalog().unwrap())
        .unwrap();
    restored
        .spawn_npc("NPC_evac_shelter_survivor", Point { x: 0, y: 1 })
        .unwrap();
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    assert_eq!(w.npc(id).unwrap().gear, restored.npc(id).unwrap().gear);
}
