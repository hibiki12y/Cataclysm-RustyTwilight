//! Each test runs the real client across processes, with a private directory for save files.

#[path = "checkpoint/autosave.rs"]
mod autosave;
#[path = "checkpoint/campaign.rs"]
mod campaign;
#[path = "checkpoint/character.rs"]
mod character;
#[path = "checkpoint/clock.rs"]
mod clock;
#[path = "checkpoint/community.rs"]
mod community;
#[path = "checkpoint/compatibility.rs"]
mod compatibility;
#[path = "checkpoint/crafting.rs"]
mod crafting;
#[path = "checkpoint/deployed.rs"]
mod deployed;
#[path = "checkpoint/direct.rs"]
mod direct;
#[path = "checkpoint/flames.rs"]
mod flames;
#[path = "checkpoint/guides.rs"]
mod guides;
#[path = "checkpoint/homestead.rs"]
mod homestead;
#[path = "checkpoint/levels.rs"]
mod levels;
#[path = "checkpoint/mission_claims.rs"]
mod mission_claims;
#[path = "checkpoint/mobility.rs"]
mod mobility;
#[path = "checkpoint/mod_options.rs"]
mod mod_options;
#[path = "checkpoint/native_animals.rs"]
mod native_animals;
#[path = "checkpoint/native_horde.rs"]
mod native_horde;
#[path = "checkpoint/native_tracker.rs"]
mod native_tracker;
#[path = "checkpoint/native_transport.rs"]
mod native_transport;
#[path = "checkpoint/native_travel.rs"]
mod native_travel;
#[path = "checkpoint/needs.rs"]
mod needs;
#[path = "common/pinned.rs"]
mod pinned;
#[path = "checkpoint/powers.rs"]
mod powers;
#[path = "checkpoint/rules.rs"]
mod rules;
#[path = "checkpoint/senses.rs"]
mod senses;
#[path = "checkpoint/tactics.rs"]
mod tactics;
#[path = "checkpoint/vehicles.rs"]
mod vehicles;
#[path = "checkpoint/weather.rs"]
mod weather;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{json, Value};

const SAVE: &str = "mission slot.json";

struct Sandbox {
    dir: PathBuf,
    data: PathBuf,
    /// Start new campaigns with the rules of [`pinned::PINNED_RELEASE`].
    pinned: bool,
}

impl Sandbox {
    fn new(data: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "crt-checkpoint-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let data = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../data/json")
            .join(data);
        Self {
            dir,
            data,
            pinned: false,
        }
    }

    /// For a fixed key script with exact numbers whose subject is not a rule
    /// of the open wave. Loaded and imported games are not changed.
    fn pinned(data: &str) -> Self {
        let mut crt = Self::new(data);
        crt.pinned = true;
        crt
    }

    fn with_local_tiles() -> Self {
        let mut crt = Sandbox::new("furniture_and_terrain");
        let root = crt.dir.join("tiles");
        fs::create_dir(&root).unwrap();
        for entry in fs::read_dir(&crt.data).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_file() {
                fs::copy(entry.path(), root.join(entry.file_name())).unwrap();
            }
        }
        crt.data = root;
        crt
    }

    fn run(&self, args: &[&str]) -> Output {
        let new_campaign = args.contains(&"--campaign")
            && !["--load", "--import-bn", "--import-bn-world", "--rules"]
                .iter()
                .any(|flag| args.contains(flag));
        let rules: &[&str] = if self.pinned && new_campaign {
            &["--rules", pinned::PINNED_RELEASE]
        } else {
            &[]
        };
        Command::new(env!("CARGO_BIN_EXE_crt"))
            .args(rules)
            .current_dir(&self.dir)
            .arg("--data-dir")
            .arg(&self.data)
            .args(args)
            .output()
            .unwrap()
    }

    fn success(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn replay(&self, args: &[&str]) -> Value {
        serde_json::from_str(&self.success(args)).unwrap()
    }

    fn reject(&self, args: &[&str]) {
        let out = self.run(args);
        assert!(
            !out.status.success() && out.stdout.is_empty() && !out.stderr.is_empty(),
            "{args:?}: {out:?}"
        );
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn instance(state: &Value, id: u64) -> &Value {
    state["item_instances"]
        .as_array()
        .unwrap()
        .iter()
        .find(|it| it["instance"] == id)
        .unwrap_or_else(|| panic!("missing physical item {id}"))
}

/// Save before a killing blow and again while choosing a drop. Check that
/// reloading neither rerolls the loot nor loses the selected physical id.
#[test]
fn encounter_restores_injured_monsters_loot_selection_and_restart() {
    let crt = Sandbox::new("");
    let map = "prison_1_b_9_hidden";
    let hit = crt.replay(&["--encounter", map, "--replay", "ss", "--save", SAVE]);
    assert_eq!(hit["monsters"][0]["hp"], 10);
    assert_eq!(hit["item_instances"].as_array().unwrap().len(), 24);
    let choosing = crt.replay(&["--load", SAVE, "--replay", "s,25", "--save", SAVE]);
    assert_eq!(choosing["kills"], 1);
    assert_eq!(choosing["monsters"], json!([hit["monsters"][1]]));
    for (id, name) in [(25, "striped_shirt"), (26, "striped_pants")] {
        assert_eq!(instance(&choosing, id)["id"], name);
        assert_eq!(instance(&choosing, id)["position"], json!([20, 12]));
    }
    let picked = crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    assert_eq!(picked["inventory"], json!({"striped_shirt":1}));
    assert_eq!(instance(&picked, 25)["position"], Value::Null);
    assert_eq!(instance(&picked, 26)["position"], json!([20, 12]));
    let moved = crt.replay(&["--load", SAVE, "--replay", "s", "--save", SAVE]);
    assert_eq!(moved["inventory"]["striped_pants"], 1);
    assert_eq!(
        moved,
        crt.replay(&["--encounter", map, "--replay", "sss,25.s"])
    );
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", "rss"]), hit);
}

/// The encounter rules include inherited stats and the actual loot draw,
/// even before a monster dies. A rejected load must keep the slot usable.
#[test]
fn encounter_detects_changed_monsters_and_uncollected_loot() {
    let mut crt = Sandbox::new("");
    crt.data = crt.dir.join("data");
    fs::create_dir(&crt.data).unwrap();
    let file = crt.data.join("arena.json");
    let rows = vec![".".repeat(24); 24];
    let base = json!([
        {"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
        {"type":"GENERIC","id":"token","weight":"1 g","volume":"2 ml"},
        {"type":"item_group","id":"tokens","subtype":"collection","entries":[{"item":"token","count":2}]},
        {"type":"MONSTER","abstract":"parent","hp":80,"death_drops":"tokens"},
        {"type":"MONSTER","id":"enemy","copy-from":"parent"},
        {"type":"mapgen","method":"json","om_terrain":"arena","object":{
            "fill_ter":"floor","rows":rows,"place_monster":[{"monster":"enemy","x":12,"y":12}]}}
    ]);
    fs::write(&file, base.to_string()).unwrap();
    let initial = crt.replay(&[
        "--encounter",
        "arena",
        "--seed",
        "7",
        "--replay",
        "s",
        "--save",
        SAVE,
    ]);
    assert_eq!(initial["monsters"][0]["hp"], 40);
    let original = fs::read(crt.dir.join(SAVE)).unwrap();
    for (field, value) in [
        ("/3/hp", json!(81)),
        ("/2/entries/0/count", json!(3)),
        ("/1/weight", json!("2 g")),
        ("/5/object/place_monster/0/x", json!(6)),
    ] {
        let mut changed = base.clone();
        *changed.pointer_mut(field).unwrap() = value;
        fs::write(&file, changed.to_string()).unwrap();
        let output = crt.run(&["--load", SAVE, "--replay", "s", "--save", SAVE]);
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && error.contains("save data mismatch"),
            "{field}: {error}"
        );
        assert_eq!(fs::read(crt.dir.join(SAVE)).unwrap(), original);
    }
    fs::write(&file, base.to_string()).unwrap();
    let resumed = crt.replay(&["--load", SAVE, "--replay", "ss"]);
    assert_eq!(resumed["inventory"], json!({"token":2}));
    assert_eq!(resumed["monsters"], json!([]));
    assert_eq!(resumed["phase"], "exploring");
}

/// Equip the middle bat and move the older one without changing hands. Save
/// while aiming a drop, then pay for a wait to ensure the free drop survives
/// action history compaction and a second reload.
#[test]
fn selected_bat_and_pending_drop_survive_reload() {
    let crt = Sandbox::new("");
    let equipped = crt.replay(&[
        "--survival",
        "--shelter-item",
        "bat",
        "--replay",
        ",12. ;12e ,2. ;2.",
        "--save",
        SAVE,
    ]);
    assert_eq!(equipped["player"], json!([101, 77]));
    assert_eq!(equipped["elapsed_moves"], 487);
    assert_eq!(equipped["inventory"], json!({"bat":1}));
    assert_eq!(equipped["equipment"]["weapon"], "bat");
    for (id, position) in [
        (2, json!([101, 77])),
        (12, Value::Null),
        (13, json!([101, 76])),
    ] {
        let bat = instance(&equipped, id);
        assert_eq!(bat["id"], "bat");
        assert_eq!(bat["position"], position);
        assert_eq!(bat["equipped"], id == 12);
    }
    let aiming = crt.replay(&["--load", SAVE, "--replay", ";12d", "--save", SAVE]);
    assert_eq!(aiming, equipped);
    let released = crt.replay(&["--load", SAVE, "--replay", "6.", "--save", SAVE]);
    assert_eq!(released["player"], equipped["player"]);
    assert_eq!(released["elapsed_moves"], 587);
    assert!(released.get("inventory").is_none());
    assert_eq!(released["equipment"]["weapon"], Value::Null);
    assert_eq!(instance(&released, 12)["position"], json!([102, 77]));
    assert_eq!(instance(&released, 12)["equipped"], false);
    for id in [2, 13] {
        assert_eq!(instance(&released, id), instance(&equipped, id));
    }
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", ""]), released);
}

/// Split off one bandage, reload to recover it and fight the first guard.
/// Healing must consume one use and leave both surviving pack ids intact.
#[test]
fn split_bandage_packs_survive_reload_and_treatment() {
    let crt = Sandbox::new("");
    let split = crt.replay(&[
        "--survival",
        "--manual-pickup",
        "--replay",
        ",2.,5.,10.;10*1.",
        "--save",
        SAVE,
    ]);
    assert_eq!(split["manual_pickup"], true);
    assert_eq!(split["elapsed_moves"], 401);
    assert_eq!(split["load"]["volume_ml"], 56);
    assert_eq!(split["load"]["storage_ml"], 1000);
    assert_eq!(instance(&split, 10)["count"], 2);
    assert_eq!(instance(&split, 10)["position"], Value::Null);
    assert_eq!(instance(&split, 14)["count"], 1);
    assert_eq!(instance(&split, 14)["position"], split["player"]);
    let wounded = crt.replay(&["--load", SAVE, "--replay", ",14.sssssss"]);
    assert_eq!(wounded["inventory"]["bandages"], 3);
    assert_eq!(wounded["load"]["volume_ml"], 84);
    assert_eq!(wounded["hp"], 94);
    let healed = crt.replay(&["--load", SAVE, "--replay", ",14.sssssssf", "--save", SAVE]);
    assert_eq!(healed["hp"], 100);
    assert_eq!(healed["elapsed_moves"], 1507);
    assert_eq!(healed["inventory"]["bandages"], 2);
    assert_eq!(healed["load"], split["load"]);
    for id in [10, 14] {
        let pack = instance(&healed, id);
        assert_eq!(pack["id"], "bandages");
        assert_eq!(pack["count"], 1);
        assert_eq!(pack["position"], Value::Null);
    }
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", ""]), healed);
}

/// Start with two physical copies on the floor. Equip one from the inventory,
/// reload in a new process, swap to the wooden bat and finally restart.
#[test]
fn shelter_weapon_instances_survive_reload_and_restart() {
    let crt = Sandbox::new("");
    let initial = crt.replay(&["--survival", "--replay", ""]);
    let copies = |state: &Value| -> Vec<Value> {
        state["item_instances"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|it| it["id"] == "bat_metal_bolted")
            .cloned()
            .collect()
    };
    let mut bats = copies(&initial);
    assert_eq!(bats.len(), 2);
    assert_ne!(bats[0]["instance"], bats[1]["instance"]);
    for bat in &mut bats {
        assert_eq!(bat["position"], json!([101, 76]));
        assert_eq!(bat["count"], 1);
        assert_eq!(bat["equipped"], false);
        bat["position"] = Value::Null;
    }
    let equipped = crt.replay(&["--survival", "--replay", "wi=i", "--save", SAVE]);
    bats[0]["equipped"] = true.into();
    assert_eq!(copies(&equipped), bats);
    assert_eq!(equipped["inventory"], json!({"bat_metal_bolted":2}));
    assert_eq!(equipped["elapsed_moves"], 200);
    assert_eq!(equipped["equipment"]["weapon"], "bat_metal_bolted");
    assert_eq!(equipped["equipment"]["attack_damage"], 73);
    assert_eq!(equipped["equipment"]["attack_cost"], 87);
    assert_eq!(equipped["equipment"]["stamina_cost"], 103);
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", ""]), equipped);
    let swapped = crt.replay(&["--load", SAVE, "--replay", "isae"]);
    bats[0]["equipped"] = false.into();
    assert_eq!(copies(&swapped), bats);
    assert_eq!(swapped["equipment"]["weapon"], "bat");
    assert_eq!(swapped["inventory"], json!({"bat":1,"bat_metal_bolted":2}));
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", "r"]), initial);
}

fn survival_records() -> Value {
    let mut records = json!([
        {"type":"palette","id":"cabin_palette_common"},
        {"type":"GENERIC","id":"bat","bashing":26},
        {"type":"GENERIC","id":"cudgel","bashing":8},
        {"type":"GENERIC","id":"2h_flail_wood","bashing":30},
        {"type":"ARMOR","abstract":"coat","material_thickness":3,"storage":"1 L"},
        {"type":"ARMOR","id":"jacket_leather","copy-from":"coat"},
        {"type":"ARMOR","id":"kevlar","material_thickness":6},
        {"type":"COMESTIBLE","id":"bandages","charges":3,"stack_size":9,
         "use_action":{"type":"heal","bandages_power":4,"move_cost":300}},
        {"type":"GENERIC","id":"my_club","copy-from":"base","relative":{"bashing":6}},
        {"type":"GENERIC","abstract":"base","weight":"520 g","volume":"1 ml","bashing":11}
    ]);
    for id in ["mon_zombie", "mon_zombie_rot", "mon_zombie_tough"] {
        records.as_array_mut().unwrap().push(json!({
            "type":"MONSTER","id":id,"hp":5,"speed":10,"vision_night":2,
            "melee_dice":1,"melee_dice_sides":1
        }));
    }
    records
}

/// Give the shelter a new item without changing Rust. Adding an unrelated
/// earlier id may change the compact index. Inherited weapon or pocket changes
/// and changes to the bandage stack size must invalidate the original save.
#[test]
fn checkpoints_bind_the_resolved_definition_not_the_catalog_index() {
    let crt = Sandbox::with_local_tiles();
    let path = crt.data.join("supplies.json");
    let mut records = survival_records();
    fs::write(&path, records.to_string()).unwrap();
    let state = crt.replay(&[
        "--survival",
        "--shelter-item",
        "my_club",
        "--replay",
        "w=",
        "--save",
        SAVE,
    ]);
    assert_eq!(state["inventory"], json!({"my_club":2}));
    assert_eq!(state["equipment"]["weapon"], "my_club");
    assert_eq!(state["equipment"]["attack_damage"], 57);
    let original = fs::read(crt.dir.join(SAVE)).unwrap();
    records
        .as_array_mut()
        .unwrap()
        .push(json!({"type":"GENERIC","id":"a_decoy"}));
    fs::write(&path, records.to_string()).unwrap();
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", ""]), state);
    for (id, field) in [
        ("base", "bashing"),
        ("base", "volume"),
        ("coat", "storage"),
        ("bandages", "stack_size"),
    ] {
        let mut changed = records.clone();
        let definition = changed
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|it| it["abstract"] == id || it["id"] == id)
            .unwrap();
        definition.as_object_mut().unwrap().remove(field);
        fs::write(&path, changed.to_string()).unwrap();
        let out = crt.run(&["--load", SAVE, "--replay", "=", "--save", SAVE]);
        assert!(!out.status.success() && out.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("save data mismatch"),
            "{out:?}"
        );
        assert_eq!(fs::read(crt.dir.join(SAVE)).unwrap(), original);
    }
}

/// Suspend while typing the second target, then transfer the remaining water
/// and drop and recover the filled bag. The water must never become loose loot.
#[test]
fn water_kit_round_trips_across_processes() {
    let crt = Sandbox::new("");
    let start = ",5.,12.,13.;12f13.;12.,12f1";
    let half = crt.replay(&[
        "--survival",
        "--manual-pickup",
        "--water-kit",
        "--replay",
        start,
        "--save",
        SAVE,
    ]);
    assert_eq!(half["water_kit"], true);
    assert_eq!(half["elapsed_moves"], 525);
    assert_eq!(instance(&half, 12)["contents"]["instance"], 14);
    assert_eq!(instance(&half, 12)["volume_ml"], 500);
    assert_eq!(instance(&half, 13)["contents"]["instance"], 15);
    assert_eq!(instance(&half, 13)["volume_ml"], 300);
    let end = "3.;13.,13.";
    let recovered = crt.replay(&["--load", SAVE, "--replay", end]);
    assert_eq!(
        recovered,
        crt.replay(&[
            "--survival",
            "--manual-pickup",
            "--water-kit",
            "--replay",
            &format!("{start}{end}"),
        ])
    );
    assert_eq!(recovered["elapsed_moves"], 852);
    assert_eq!(
        recovered["inventory"],
        json!({"jacket_leather":1,"bag_iv":1})
    );
    assert_eq!(recovered["load"]["weight_mg"], 1_960_000);
    assert_eq!(recovered["load"]["volume_ml"], 550);
    assert!(instance(&recovered, 12)["contents"].is_null());
    let bag = instance(&recovered, 13);
    assert_eq!(bag["weight_mg"], 510_000);
    assert_eq!(bag["capacity_ml"], 500);
    assert_eq!(
        bag["contents"],
        json!({
            "instance":15,"id":"water_clean","charges":2,"volume_ml":500,"weight_mg":500_000
        })
    );
}

/// Container and content definitions both participate in the rules hash.
/// Moving the catalog indexes alone must still allow replay of the same pour.
#[test]
fn water_kit_checks_both_vessel_and_liquid_rules() {
    let crt = Sandbox::with_local_tiles();
    let path = crt.data.join("supplies.json");
    let mut records = survival_records();
    let kit = json!([
        {"type":"CONTAINER","id":"bottle_plastic","contains":"500 ml","volume":"500 ml","seals":true,"watertight":true},
        {"type":"CONTAINER","id":"bag_iv","copy-from":"bottle_plastic","volume":"50 ml","rigid":false},
        {"type":"COMESTIBLE","id":"water","phase":"liquid","volume":"250 ml","weight":"250 g"},
        {"type":"COMESTIBLE","id":"water_clean","copy-from":"water"}
    ]);
    records
        .as_array_mut()
        .unwrap()
        .extend(kit.as_array().unwrap().iter().cloned());
    fs::write(&path, records.to_string()).unwrap();
    let state = crt.replay(&[
        "--survival",
        "--water-kit",
        "--replay",
        ",12f13.",
        "--save",
        SAVE,
    ]);
    let original = fs::read(crt.dir.join(SAVE)).unwrap();
    records
        .as_array_mut()
        .unwrap()
        .push(json!({"type":"GENERIC","id":"a_decoy"}));
    fs::write(&path, records.to_string()).unwrap();
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", ""]), state);
    for (id, field, value) in [
        ("water", "weight", json!("245 g")),
        ("bottle_plastic", "contains", json!("750 ml")),
        ("bag_iv", "rigid", json!(true)),
    ] {
        let mut changed = records.clone();
        let def = changed
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|d| d["id"] == id)
            .unwrap();
        def[field] = value;
        fs::write(&path, changed.to_string()).unwrap();
        let out = crt.run(&["--load", SAVE, "--replay", "", "--save", SAVE]);
        assert!(
            !out.status.success()
                && String::from_utf8_lossy(&out.stderr).contains("save data mismatch"),
            "{out:?}"
        );
        assert_eq!(fs::read(crt.dir.join(SAVE)).unwrap(), original);
    }
}

/// Save partway through a draw, resume in a new process and move the
/// selected battery twice. The other copy and the relay objective stay intact.
#[test]
fn battery_charge_and_pending_amount_survive_reloads() {
    let crt = Sandbox::new("");
    let options = [
        "--survival",
        "--manual-pickup",
        "--shelter-item",
        "light_battery_cell",
    ];
    let first = ",5.,12.,13.;13c.;13u4";
    let half = crt.replay(&[&options[..], &["--replay", first, "--save", SAVE]].concat());
    assert_eq!(instance(&half, 13)["battery"]["charges"], 100);
    assert_eq!(instance(&half, 12)["battery"]["charges"], 0);
    assert_eq!(half["elapsed_moves"], 400);
    let initial = fs::read(crt.dir.join(SAVE)).unwrap();
    let saved: Value = serde_json::from_slice(&initial).unwrap();
    assert_eq!(saved["game"]["menu"]["power"], "discharge");
    assert_eq!(saved["game"]["menu"]["amount"], 4);
    let after = crt.replay(&["--load", SAVE, "--replay", "0.;13.", "--save", "floor.json"]);
    assert_eq!(fs::read(crt.dir.join(SAVE)).unwrap(), initial);
    assert_eq!(instance(&after, 13)["position"], after["player"]);
    assert_eq!(instance(&after, 13)["battery"]["charges"], 60);
    let recovered = crt.replay(&["--load", "floor.json", "--replay", ",13."]);
    assert_eq!(recovered["inventory"]["light_battery_cell"], 2);
    assert_eq!(recovered["load"], half["load"]);
    assert_eq!(recovered["elapsed_moves"], 705);
    assert_eq!(recovered["phase"], "find_battery");
    assert_eq!(instance(&recovered, 1), instance(&half, 1));
    assert_eq!(instance(&recovered, 12), instance(&half, 12));
    assert_eq!(instance(&recovered, 13)["battery"]["charges"], 60);
    let keys = format!("{first}0.;13.,13.");
    assert_eq!(
        recovered,
        crt.replay(&[&options[..], &["--replay", &keys]].concat())
    );
    let restarted = crt.replay(&["--load", "floor.json", "--replay", "r"]);
    assert_eq!(
        restarted,
        crt.replay(&[&options[..], &["--replay", ""]].concat())
    );
}

/// Battery charge and capacity are inherited rules. Changing either must
/// stop replay before an old charge action is applied or the save is replaced.
#[test]
fn checkpoints_bind_the_battery_rules_of_the_selected_catalog() {
    let crt = Sandbox::with_local_tiles();
    let path = crt.data.join("supplies.json");
    let mut records = survival_records();
    let items = records.as_array_mut().unwrap();
    let parent = items.len();
    items.push(
        json!({"type":"MAGAZINE","abstract":"base_cell","ammo_type":"battery",
        "capacity":100,"count":30,"flags":["RECHARGE"]}),
    );
    items.push(json!({"type":"MAGAZINE","id":"custom_cell","copy-from":"base_cell"}));
    fs::write(&path, records.to_string()).unwrap();
    let state = crt.replay(&[
        "--survival",
        "--shelter-item",
        "custom_cell",
        "--replay",
        "w;12c10.",
        "--save",
        SAVE,
    ]);
    assert_eq!(instance(&state, 12)["battery"]["charges"], 40);
    let original = fs::read(crt.dir.join(SAVE)).unwrap();
    records
        .as_array_mut()
        .unwrap()
        .push(json!({"type":"GENERIC","id":"a_decoy"}));
    fs::write(&path, records.to_string()).unwrap();
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", ""]), state);
    for (field, value) in [
        ("capacity", json!(120)),
        ("count", json!(20)),
        ("flags", json!([])),
        ("ammo_type", json!("other")),
    ] {
        let mut changed = records.clone();
        changed[parent][field] = value;
        fs::write(&path, changed.to_string()).unwrap();
        let out = crt.run(&["--load", SAVE, "--replay", "", "--save", SAVE]);
        assert!(
            !out.status.success()
                && String::from_utf8_lossy(&out.stderr).contains("save data mismatch"),
            "{out:?}"
        );
        assert_eq!(fs::read(crt.dir.join(SAVE)).unwrap(), original);
    }
}

/// Checkpoints from the v0.13.1 executable omit the new battery field but
/// include container rules. Resume both kinds of selection before upgrading.
#[test]
fn pre_battery_saves_keep_their_selected_cells_and_water() {
    let crt = Sandbox::new("");
    let mut game = json!({
        "format":"crt-save-v1","version":"0.13.1","seed":42,"survival":true,
        "survivor":{"strength":8,"dexterity":8,"melee":0,"stamina":10000},
        "shelter_item":"light_battery_cell","pickup":"manual","actions":",5.,12.,13.",
        "menu":{"sort":"id","filter":"","editing":false,"id":12,"typing_id":true,"count":null,"aiming":false},
        "mode":"carried","guide":false,"rules":11113287310389302382_u64
    });
    let cell = json!({"game":game,"checksum":2837242535876716964_u64});
    fs::write(crt.dir.join(SAVE), cell.to_string()).unwrap();
    let updated = crt.replay(&["--load", SAVE, "--replay", "c.;12u40.", "--save", SAVE]);
    assert_eq!(instance(&updated, 12)["battery"]["charges"], 60);
    assert_eq!(instance(&updated, 13)["battery"]["charges"], 0);
    let on_disk: Value = serde_json::from_slice(&fs::read(crt.dir.join(SAVE)).unwrap()).unwrap();
    assert_eq!(on_disk["game"]["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", ""]), updated);

    game["shelter_item"] = Value::Null;
    game["water_kit"] = json!(true);
    game["actions"] = json!(",12f13.");
    game["menu"]["id"] = json!(1);
    game["menu"]["pour_from"] = json!(12);
    game["mode"] = json!("nearby");
    game["rules"] = json!(12707401007389621918_u64);
    let water = json!({"game":game,"checksum":10431243240081994750_u64});
    fs::write(crt.dir.join(SAVE), water.to_string()).unwrap();
    let poured = crt.replay(&["--load", SAVE, "--replay", "3."]);
    assert_eq!(instance(&poured, 13)["contents"]["charges"], 2);
    assert_eq!(
        fs::read_to_string(crt.dir.join(SAVE)).unwrap(),
        water.to_string()
    );
}

/// This checkpoint came from the unmodified 0.13.0 binary with the bottle
/// selected as an ordinary shelter item. Its original rules omit container fields.
#[test]
fn a_pre_liquid_bottle_save_resumes_as_an_empty_container() {
    let crt = Sandbox::new("");
    let old = json!({
        "game": {
            "format":"crt-save-v1","version":"0.13.0","seed":42,"survival":true,
            "survivor":{"strength":8,"dexterity":8,"melee":0,"stamina":10000},
            "shelter_item":"bottle_plastic","pickup":"manual","actions":",5.,12.",
            "menu":{"sort":"id","filter":"","editing":false,"id":null,"typing_id":false,"count":null,"aiming":false},
            "mode":"carried","guide":false,"rules":11076131391353063938_u64
        },
        "checksum":7760212729999824525_u64
    });
    fs::write(crt.dir.join(SAVE), old.to_string()).unwrap();
    let next = crt.replay(&["--load", SAVE, "--replay", "12.", "--save", "next.json"]);
    assert_eq!(instance(&next, 12)["position"], json!([101, 77]));
    assert_eq!(instance(&next, 12)["contents"], Value::Null);
    assert_eq!(instance(&next, 12)["capacity_ml"], 500);
    assert_eq!(crt.replay(&["--load", "next.json", "--replay", ""]), next);
    assert_eq!(
        fs::read_to_string(crt.dir.join(SAVE)).unwrap(),
        old.to_string()
    );
}

/// Save between strikes, bandage from the inventory, then compare later combat with an unbroken run.
#[test]
fn survival_resume_preserves_combat_and_supplies() {
    let crt = Sandbox::new("");
    let route = crt.success(&["--survival", "--route"]);
    // The standard route goes around the first guard after stepping into the doorway.
    // Stop to fight it instead and resume the route from the same square.
    let remaining = route.trim().strip_prefix("4e66v422222").unwrap();
    let wounded = crt.replay(&["--survival", "--replay", "aieddiva ssssss", "--save", SAVE]);
    assert_eq!(
        wounded["inventory"],
        json!({"bat":1, "jacket_leather":1, "bandages":3})
    );
    assert_eq!(wounded["hp"], 94);
    assert_eq!(wounded["last_hit"], json!({"part":"arm_l", "blocked":3}));
    assert_eq!(wounded["elapsed_moves"], 1203);
    assert_eq!(wounded["equipment"]["weapon"], "bat");
    assert_eq!(wounded["equipment"]["armor"], "jacket_leather");
    assert!(wounded["zombies"].as_array().unwrap().contains(&json!({
        "id":"mon_zombie", "position":[101,82], "hp":14
    })));
    assert_eq!(wounded["kills"], 0);
    let healed = crt.replay(&["--load", SAVE, "--replay", "sif", "--save", SAVE]);
    assert_eq!(
        healed["inventory"],
        json!({"bat":1, "jacket_leather":1, "bandages":2})
    );
    assert_eq!(healed["hp"], 100);
    assert!(healed.get("last_hit").is_none());
    assert_eq!(healed["kills"], 1);
    assert_eq!(healed["elapsed_moves"], 1606);
    assert_eq!(healed["equipment"], wounded["equipment"]);
    let resumed = crt.replay(&["--load", SAVE, "--replay", remaining]);
    let direct = crt.replay(&[
        "--survival",
        "--replay",
        &format!("aeddvasssssssif{remaining}"),
    ]);
    assert_eq!(resumed, direct);
    assert_eq!(resumed["phase"], "transmitted");
    assert_eq!(
        resumed["inventory"],
        json!({"bat":1, "jacket_leather":1, "bandages":2})
    );
}

/// Reach from inside the shelter and reload after the first blow. The guard must close the
/// gap before the next hit, and a malformed attack must leave the checkpoint untouched.
#[test]
fn flail_fight_round_trips_through_the_cli() {
    let crt = Sandbox::new("");
    let opening = "aaa Z ddd ssss";
    let before = crt.replay(&["--survival", "--replay", opening, "--save", SAVE]);
    assert_eq!(before["player"], json!([101, 80]));
    assert_eq!(before["elapsed_moves"], 1100);
    assert!(before["zombies"].as_array().unwrap().contains(&json!({
        "id":"mon_zombie", "position":[101,82], "hp":80
    })));
    assert_eq!(
        before["equipment"],
        json!({"weapon":"2h_flail_wood","armor":null,"attack_damage":70,"attack_cost":99,"stamina_cost":150,
            "reach":2,"protection":0,"coverage":0,"covers":[]})
    );
    let saved = fs::read(crt.dir.join(SAVE)).unwrap();
    for invalid in ["/", "/.", "/z", "i/s", "m/s"] {
        crt.reject(&["--load", SAVE, "--replay", invalid, "--save", SAVE]);
        assert_eq!(fs::read(crt.dir.join(SAVE)).unwrap(), saved);
    }
    let hit = crt.replay(&["--load", SAVE, "--replay", "/s", "--save", SAVE]);
    assert_eq!(hit["elapsed_moves"], 1199);
    assert_eq!(hit["survivor"]["stamina"], 9850);
    assert_eq!(hit["player"], before["player"]);
    assert!(hit["zombies"].as_array().unwrap().contains(&json!({
        "id":"mon_zombie", "position":[101,81], "hp":10
    })));
    let kill = crt.replay(&["--load", SAVE, "--replay", "/2"]);
    assert_eq!(kill["kills"], 1);
    assert_eq!(kill["hp"], 100);
    assert_eq!(kill["elapsed_moves"], 1298);
    assert_eq!(kill["survivor"]["stamina"], 9720);
    assert_eq!(kill["player"], before["player"]);
    assert_eq!(
        kill,
        crt.replay(&["--survival", "--replay", &format!("{opening} /s /s")])
    );
}

/// Save a tired survivor 96 moves into a turn. The next swing gets slower and crosses
/// a recovery boundary. Restart must restore the original stats before either swing.
#[test]
fn custom_survivor_recovers_across_a_save_boundary() {
    let crt = Sandbox::new("");
    let profile = [
        "--strength",
        "12",
        "--dexterity",
        "14",
        "--melee",
        "6",
        "--stamina",
        "1250",
        "--survival",
    ];
    let hit = crt.replay(
        &[
            &profile[..],
            &["--replay", "aaa z ddd ssss /s", "--save", SAVE],
        ]
        .concat(),
    );
    assert_eq!(hit["elapsed_moves"], 1196);
    assert_eq!(hit["equipment"]["stamina_cost"], 114);
    assert_eq!(hit["equipment"]["attack_cost"], 98);
    assert_eq!(
        hit["survivor"],
        json!({"strength":12,"dexterity":14,"melee":6,"stamina":1284,"stamina_max":10000})
    );
    let original = fs::read(crt.dir.join(SAVE)).unwrap();
    for option in ["--strength", "--dexterity", "--melee", "--stamina"] {
        crt.reject(&["--load", SAVE, option, "1", "--replay", ".", "--save", SAVE]);
        assert_eq!(fs::read(crt.dir.join(SAVE)).unwrap(), original);
    }
    let resumed = crt.replay(&["--load", SAVE, "--replay", "/s .5", "--save", SAVE]);
    assert_eq!(resumed["elapsed_moves"], 1494);
    assert_eq!(resumed["survivor"]["stamina"], 1230);
    assert_eq!(resumed["kills"], 1);
    assert_eq!(
        resumed,
        crt.replay(&[&profile[..], &["--replay", "aaa z ddd ssss /s /s .5"]].concat())
    );
    let restarted = crt.replay(&["--load", SAVE, "--replay", "r"]);
    assert_eq!(restarted["survivor"]["stamina"], 1250);
    assert_eq!(
        restarted,
        crt.replay(&[&profile[..], &["--replay", ""]].concat())
    );
}

/// Resume halfway through a turn. The second running step reaches 10% before
/// recovery. Gaining enough to run again must not silently change back to running.
#[test]
fn resume_running_across_exhaustion_and_manual_restart() {
    let crt = Sandbox::new("");
    let start = ["--survival", "--stamina", "1116"];
    let first = crt.replay(&[&start[..], &["--replay", "!a", "--save", SAVE]].concat());
    assert_eq!(first["elapsed_moves"], 50);
    assert_eq!(first["survivor"]["stamina"], 1058);
    assert_eq!(first["movement"]["mode"], "run");
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", ""]), first);
    let second = crt.replay(&["--load", SAVE, "--replay", "d", "--save", SAVE]);
    assert_eq!(second["elapsed_moves"], 100);
    assert_eq!(second["survivor"]["stamina"], 1020);
    assert_eq!(
        second["movement"],
        json!({"mode":"walk", "auto_stopped":true, "can_run":true})
    );
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", ""]), second);
    assert_eq!(
        crt.replay(&["--load", SAVE, "--replay", "a"])["elapsed_moves"],
        200
    );
    let resumed = crt.replay(&["--load", SAVE, "--replay", "!a"]);
    assert_eq!(resumed["elapsed_moves"], 150);
    assert_eq!(
        resumed,
        crt.replay(&[&start[..], &["--replay", "!ad!a"]].concat())
    );
    assert_eq!(
        crt.replay(&["--load", SAVE, "--replay", "r"]),
        crt.replay(&[&start[..], &["--replay", ""]].concat())
    );
}

/// Resume with the bag open, switch both slots and save between strikes. Switching back
/// beside a live guard must reproduce the damage and timing of an uninterrupted fight.
#[test]
fn swaps_across_checkpoints_preserve_spare_gear_and_attack_timing() {
    let crt = Sandbox::new("");
    let ready = crt.replay(&["--survival", "--replay", "aa dddd aa e v i", "--save", SAVE]);
    assert_eq!(ready["elapsed_moves"], 1000);
    let first = crt.replay(&["--load", SAVE, "--replay", "T iX ssssss", "--save", SAVE]);
    assert_eq!(
        first["inventory"],
        json!({"bat":1, "cudgel":1, "jacket_leather":1, "kevlar":1, "bandages":3})
    );
    assert_eq!(
        first["equipment"],
        json!({"weapon":"cudgel", "armor":"kevlar", "attack_damage":48, "attack_cost":82,"stamina_cost":75,
            "reach":1, "protection":6, "coverage":85, "covers":["torso"]})
    );
    assert_eq!(first["elapsed_moves"], 1782);
    assert_eq!(first["hp"], 95);
    let resumed = crt.replay(&["--load", SAVE, "--replay", "ie iv s"]);
    assert_eq!(resumed["equipment"], ready["equipment"]);
    assert_eq!(resumed["inventory"], first["inventory"]);
    assert_eq!(resumed["elapsed_moves"], 2085);
    assert_eq!(resumed["hp"], 87);
    assert_eq!(resumed["kills"], 1);
    assert_eq!(
        resumed,
        crt.replay(&["--survival", "--replay", "aa dddd aa ev tx ssssss ev s"])
    );
}

/// Cross a save boundary one step from the C4 cache. Both stacks should transfer together,
/// leave the equipped bat in use and reappear on the overmap only after restarting.
#[test]
fn cabin_pickup_survives_reloading_and_restarts() {
    let crt = Sandbox::new("");
    let approach = format!("aeddva222221444441{}744444788", "4".repeat(36));
    let overmap = || crt.success(&["--load", SAVE, "--lang", "en"]);
    let before = crt.replay(&[
        "--survival",
        "--seed",
        "42",
        "--replay",
        &format!("{approach}m"),
        "--save",
        SAVE,
    ]);
    assert_eq!(before["player"], json!([53, 79]));
    assert_eq!(
        before["inventory"],
        json!({"bandages":3, "bat":1, "jacket_leather":1})
    );
    assert!(overmap().contains("&  C4  Loot (53, 78)"));

    let after = crt.replay(&["--load", SAVE, "--replay", "m8m", "--save", SAVE]);
    assert_eq!(after["player"], json!([53, 78]));
    assert_eq!(
        after["inventory"],
        json!({"bandages":6, "bat":2, "jacket_leather":1})
    );
    assert_eq!(after["equipment"], before["equipment"]);
    assert_eq!(after["equipment"]["weapon"], "bat");
    assert_eq!(after["equipment"]["armor"], "jacket_leather");
    assert_eq!(
        after,
        crt.replay(&[
            "--survival",
            "--seed",
            "42",
            "--replay",
            &format!("{approach}8")
        ])
    );
    assert!(!overmap().contains('&'));

    let restarted = crt.replay(&["--load", SAVE, "--replay", "RM", "--save", SAVE]);
    assert!(restarted.get("inventory").is_none());
    assert_eq!(restarted["elapsed_moves"], 0);
    assert!(overmap().contains("&  C4  Loot (53, 78)"));
}

/// The relay consumes the saved battery once. Restarting the same save returns to the original map.
#[test]
fn relay_resume_can_transmit_or_restart() {
    let crt = Sandbox::new("furniture_and_terrain");
    let pickup = crt.replay(&["--save", SAVE, "--replay", "dd wwwww wwwww i"]);
    assert_eq!(pickup["inventory"], json!({"medium_battery_cell": 1}));
    assert_eq!(pickup["phase"], "reach_relay");
    let frame = crt.success(&["--load", SAVE, "--lang", "en"]);
    assert!(frame.contains("INVENTORY") && frame.contains("Medium battery × 1"));
    let sent = crt.replay(&["--load", SAVE, "--replay", "i dddddd dddddd dddddd"]);
    assert_eq!(sent["phase"], "transmitted");
    assert_eq!(sent["elapsed_moves"], 3300);
    assert!(sent.get("inventory").is_none());
    assert_eq!(
        crt.replay(&["--load", SAVE, "--replay", "r"]),
        crt.replay(&["--replay", ""])
    );
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", ""]), pickup);
}

/// A redirected peaceful run restores its full-width seed and the player's guidance preference.
#[test]
fn redirected_play_round_trips_a_peaceful_valley() {
    let crt = Sandbox::new("");
    let seed = u64::MAX.to_string();
    let before = crt.success(&["--seed", &seed]);
    let _ = crt.replay(&["--seed", &seed, "--replay", "", "--save", SAVE]);
    let title = before.lines().next().unwrap();
    assert!(title.split_whitespace().any(|field| field == seed));
    assert!(title.contains("F1"));
    assert!(!before.contains("HP "));
    assert_eq!(crt.success(&["--load", SAVE]), before);
    let guided = crt.replay(&["--load", SAVE, "--replay", "g", "--save", SAVE]);
    assert_eq!(guided["elapsed_moves"], 0);
    assert!(crt.success(&["--load", SAVE]).contains('•'));
}

/// Bad options and replay keys must fail without replacing a valid checkpoint or saving by default.
#[test]
fn invalid_commands_leave_the_checkpoint_untouched() {
    let crt = Sandbox::new("furniture_and_terrain");
    let _ = crt.replay(&["--replay", "", "--save", SAVE]);
    let path = crt.dir.join(SAVE);
    let original = fs::read(&path).unwrap();
    for args in [
        &["--load"][..],
        &["--save"],
        &["--load", SAVE, "--load", SAVE],
        &["--save", SAVE, "--save", SAVE],
        &["--load", SAVE, "--seed", "42"],
        &["--survival", "--load", SAVE],
        &["--load", SAVE, "--demo"],
        &["--load", SAVE, "--route"],
        &["--demo", "--save", SAVE],
        &["--route", "--save", SAVE],
        &["--load", SAVE, "--replay", "dp", "--save", SAVE],
        &["--replay", "P"],
        &["--replay", "/s", "--save", SAVE],
        &["--replay", "!", "--save", SAVE],
        &["--replay", "d", "--save", "."],
        &["--save", "missing-dir/slot.json"],
    ] {
        crt.reject(args);
        assert_eq!(fs::read(&path).unwrap(), original);
    }
    assert_eq!(fs::read_dir(&crt.dir).unwrap().count(), 1);
}

/// The data loader reads nested JSON files. A save under its root would break the next launch.
#[test]
fn saves_cannot_pollute_the_catalog() {
    let crt = Sandbox::with_local_tiles();
    fs::create_dir(crt.data.join("nested")).unwrap();
    crt.reject(&["--save", "tiles/nested/slot.json"]);
    assert!(!crt.data.join("nested/slot.json").exists());
    crt.reject(&["--save", "tiles/nested/slot.jsonc"]);
    assert!(!crt.data.join("nested/slot.jsonc").exists());
    let _ = crt.replay(&["--replay", "", "--save", "tiles/../slot.json"]);
    crt.success(&["--load", "slot.json"]);
}

/// Truncated files, edited actions with a stale checksum and unrelated JSON all need protection.
#[test]
fn damaged_and_foreign_files_are_protected() {
    let crt = Sandbox::new("furniture_and_terrain");
    crt.reject(&["--load", SAVE]);
    let _ = crt.replay(&["--replay", "", "--save", SAVE]);
    let path = crt.dir.join(SAVE);
    let original = fs::read(&path).unwrap();
    let mut changed: Value = serde_json::from_slice(&original).unwrap();
    changed["game"]["actions"] = json!("d");
    let edited = serde_json::to_vec(&changed).unwrap();
    for bytes in [
        &original[..original.len() / 2],
        edited.as_slice(),
        br#"{"score":42}"#,
    ] {
        fs::write(&path, bytes).unwrap();
        crt.reject(&["--load", SAVE]);
        crt.reject(&["--save", SAVE]);
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}

/// Older rules can change replay results. Reject old checkpoints before loading or replacing them.
#[test]
fn previous_versions_are_neither_loaded_nor_overwritten() {
    let crt = Sandbox::new("furniture_and_terrain");
    let _ = crt.replay(&["--replay", "", "--save", SAVE]);
    let path = crt.dir.join(SAVE);
    let mut saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for version in [
        "0.12.0", "0.11.0", "0.10.0", "0.9.0", "0.8.0", "0.7.0", "0.6.0", "0.5.0", "0.4.0",
    ] {
        if version == "0.9.0" {
            saved["game"].as_object_mut().unwrap().remove("survivor");
        }
        saved["game"]["version"] = json!(version);
        let old = serde_json::to_vec(&saved).unwrap();
        fs::write(&path, &old).unwrap();
        for flag in ["--load", "--save"] {
            let out = crt.run(&[flag, SAVE]);
            assert!(!out.status.success());
            assert!(String::from_utf8_lossy(&out.stderr)
                .contains(&format!("save requires CRT {version}")));
            assert_eq!(fs::read(&path).unwrap(), old);
        }
    }
}

/// Use a fixed relay to isolate each stamina rule from changes to route timing and gear.
#[test]
fn changed_stamina_settings_invalidate_checkpoints() {
    let crt = Sandbox::with_local_tiles();
    let path = crt.data.join("game_balance.jsonc");
    let rules = json!([
        {"type":"EXTERNAL_OPTION", "name":"PLAYER_MAX_STAMINA", "stype":"int", "value":9000},
        {"type":"EXTERNAL_OPTION", "name":"PLAYER_BASE_STAMINA_REGEN_RATE", "stype":"float", "value":21},
        {"type":"EXTERNAL_OPTION", "name":"PLAYER_BASE_STAMINA_BURN_RATE", "stype":"int", "value":16},
        {"type":"EXTERNAL_OPTION", "name":"MIN_MOVE_COST", "stype":"int", "value":20}
    ]);
    fs::write(&path, rules.to_string()).unwrap();
    let _ = crt.replay(&["--replay", "", "--save", SAVE]);
    for index in 0..rules.as_array().unwrap().len() {
        let mut changed = rules.clone();
        changed[index]["value"] = json!(25);
        fs::write(&path, changed.to_string()).unwrap();
        let out = crt.run(&["--load", SAVE]);
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("save data mismatch"));
    }
    fs::write(&path, rules.to_string()).unwrap();
    crt.success(&["--load", SAVE]);
}

/// Hold the map and time limit fixed to isolate changes to the equipment and enemy rules.
#[test]
fn combat_data_changes_invalidate_saves() {
    let crt = Sandbox::with_local_tiles();
    let path = crt.data.join("combat.json");
    let records = json!([
        {"type":"GENERIC", "id":"bat", "bashing":26, "weight":"1133 g", "volume":"1750 ml"},
        {"type":"ARMOR", "id":"jacket_leather", "material_thickness":3, "coverage":90, "covers":["torso","arms"]},
        {"type":"MONSTER", "id":"mon_zombie_rot", "hp":55, "speed":70,
         "vision_night":3, "melee_dice":3, "melee_dice_sides":2},
        {"type":"MONSTER", "id":"mon_zombie_tough", "hp":100, "speed":85,
         "vision_night":3, "melee_dice":4, "melee_dice_sides":3, "attack_cost":115},
        {"type":"GENERIC", "id":"cudgel", "bashing":8, "weight":"400 g", "volume":"600 ml"},
        {"type":"ARMOR", "id":"kevlar", "material_thickness":6, "coverage":85, "covers":["torso"]},
        {"type":"GENERIC", "id":"2h_flail_wood", "bashing":30, "weight":"1600 g", "volume":"1850 ml", "flags":["REACH_ATTACK"]}
    ]);
    fs::write(&path, records.to_string()).unwrap();
    let _ = crt.replay(&["--replay", "", "--save", SAVE]);
    for (index, field) in [
        (0, "bashing"),
        (0, "weight"),
        (0, "volume"),
        (1, "material_thickness"),
        (1, "coverage"),
        (1, "encumbrance"),
        (1, "covers"),
        (2, "hp"),
        (3, "attack_cost"),
        (4, "bashing"),
        (4, "weight"),
        (4, "volume"),
        (5, "material_thickness"),
        (5, "coverage"),
        (5, "covers"),
        (6, "bashing"),
        (6, "flags"),
    ] {
        let mut changed = records.clone();
        changed[index][field] = match field {
            "flags" => json!(["REACH_ATTACK", "REACH3"]),
            "covers" => json!(["legs"]),
            // Same base attack time for the bat, different stamina drain.
            "weight" => json!("1100 g"),
            "volume" => json!("2000 ml"),
            _ => json!(7),
        };
        fs::write(&path, changed.to_string()).unwrap();
        let out = crt.run(&["--load", SAVE]);
        assert!(!out.status.success() && out.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("data mismatch"),
            "record {index}, {field}"
        );
    }
    fs::write(&path, records.to_string()).unwrap();
    crt.success(&["--load", SAVE]);
}

/// A new distribution can change the next wound without changing the map or any item.
#[test]
fn changing_anatomy_invalidates_saved_actions() {
    let crt = Sandbox::with_local_tiles();
    let file = crt.data.join("body_parts.json");
    let parts = |torso: u8| {
        let records = crt_core::BodyPart::ALL.map(|part| {
            let weight = if part == crt_core::BodyPart::Torso {
                torso
            } else {
                1
            };
            json!({"type":"body_part","id":part.id(),"hit_size_relative":[0,weight,0]})
        });
        serde_json::to_vec(&records).unwrap()
    };
    fs::write(&file, parts(10)).unwrap();
    let _ = crt.replay(&["--replay", "", "--save", SAVE]);
    fs::write(&file, parts(11)).unwrap();
    let out = crt.run(&["--load", SAVE]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("save data mismatch"));
    fs::write(&file, parts(10)).unwrap();
    crt.success(&["--load", SAVE]);
}

/// Both catalogs can build the relay. A save still requires the catalog it was made with.
#[test]
fn incompatible_data_cannot_resume_a_checkpoint() {
    let mut crt = Sandbox::new("furniture_and_terrain");
    let _ = crt.replay(&["--replay", "", "--save", SAVE]);
    crt.data.pop();
    let out = crt.run(&["--load", SAVE]);
    assert!(!out.status.success() && out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("data mismatch"));
}

/// Save the second bat at its limit. Its next hit breaks it and must leave
/// the other copy untouched, even after another save and process restart.
#[test]
fn the_breaking_blow_preserves_the_spare_across_reloads() {
    let crt = Sandbox::new("");
    let opts = [
        "--survival",
        "--seed",
        "46",
        "--shelter-item",
        "bat",
        "--weapon-wear",
        "always",
    ];
    let route = crt.success(&[&opts[..], &["--route"]].concat());
    let keys = route.trim().replacen("4e66v4", ",12.,13.;13e6v4", 1);
    // The last guard is nine inputs from the relay on this route.
    let (before, last) = keys.split_at(keys.len() - 9);
    let damaged = crt.replay(&[&opts[..], &["--replay", before, "--save", SAVE]].concat());
    assert_eq!(damaged["weapon_wear"], "always");
    assert_eq!(damaged["equipment"]["attack_damage"], 55);
    assert_eq!(instance(&damaged, 13)["equipped"], true);
    assert_eq!(
        instance(&damaged, 13)["weapon_condition"],
        json!({"damage":4,"level":4,"max_damage":4,"bashing":15})
    );
    assert_eq!(instance(&damaged, 12)["weapon_condition"]["damage"], 0);
    assert_eq!(instance(&damaged, 12)["wear_one_in"], 1);
    let (hit, finish) = last.split_at(1);
    let broken = crt.replay(&["--load", SAVE, "--replay", hit, "--save", SAVE]);
    assert_eq!(
        broken,
        crt.replay(&[&opts[..], &["--replay", &format!("{before}{hit}")]].concat())
    );
    assert_eq!(
        broken["last_weapon_wear"],
        json!({"id":"bat","instance":13,"destroyed":true})
    );
    assert_eq!(broken["equipment"]["weapon"], Value::Null);
    assert_eq!(broken["equipment"]["attack_damage"], 40);
    assert_eq!(broken["elapsed_moves"], 20_661);
    assert_eq!(broken["survivor"]["stamina"], 9679);
    assert_eq!(broken["inventory"]["bat"], 1);
    assert!(broken["item_instances"]
        .as_array()
        .unwrap()
        .iter()
        .all(|i| i["instance"] != 13));
    assert_eq!(instance(&broken, 12), instance(&damaged, 12));
    assert_eq!(broken, crt.replay(&["--load", SAVE, "--replay", ""]));
    let rearmed = crt.replay(&["--load", SAVE, "--replay", ";12e"]);
    assert_eq!(rearmed["equipment"]["attack_damage"], 66);
    assert_eq!(instance(&rearmed, 12)["equipped"], true);
    assert!(rearmed.get("last_weapon_wear").is_none());
    let won = crt.replay(&["--load", SAVE, "--replay", finish]);
    assert_eq!(won["phase"], "transmitted");
    assert_eq!(won, crt.replay(&[&opts[..], &["--replay", &keys]].concat()));
}

/// Replay a real v0.13.2 fight where new wear rules would damage the bat.
/// A pending battery discharge from that version must also resume and upgrade.
#[test]
fn legacy_missions_keep_wear_off_and_restore_battery_input() {
    let crt = Sandbox::new("");
    let mut game = json!({
        "format":"crt-save-v1","version":"0.13.2","seed":46,"survival":true,
        "survivor":{"strength":8,"dexterity":8,"melee":0,"stamina":10000},
        "shelter_item":"bat","pickup":"automatic",
        "actions":",12.,13.;13e6v488888966666666966666666666666666666666666666669966666",
        "menu":{"sort":"id","filter":"","editing":false,"id":null,"typing_id":false,"count":null,"aiming":false},
        "mode":"move","guide":false,"rules":8090377008415838048_u64
    });
    let old = json!({"game":game,"checksum":9510565080462880994_u64});
    fs::write(crt.dir.join(SAVE), old.to_string()).unwrap();
    let kept = crt.replay(&["--load", SAVE, "--replay", "", "--save", SAVE]);
    assert_eq!(kept["weapon_wear"], "off");
    assert_eq!(kept["equipment"]["attack_damage"], 66);
    assert_eq!(kept["elapsed_moves"], 6070);
    assert_eq!(kept, crt.replay(&["--load", SAVE, "--replay", ""]));
    let actions = game["actions"].as_str().unwrap();
    let current = crt.replay(&[
        "--survival",
        "--seed",
        "46",
        "--shelter-item",
        "bat",
        "--replay",
        actions,
    ]);
    assert_eq!(current["equipment"]["attack_damage"], 63);
    assert_eq!(instance(&current, 13)["wear_one_in"], 480);
    assert_eq!(current["last_weapon_wear"]["instance"], 13);
    let (start, end) = actions.split_at(actions.len() - 1);
    let first = crt.replay(&[
        "--survival",
        "--seed",
        "46",
        "--shelter-item",
        "bat",
        "--replay",
        start,
        "--save",
        SAVE,
    ]);
    assert_eq!(first["equipment"]["attack_damage"], 66);
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", end]), current);

    game["seed"] = json!(42);
    game["shelter_item"] = json!("light_battery_cell");
    game["actions"] = json!("w;12c.");
    game["menu"]["id"] = json!(12);
    game["menu"]["power"] = json!("discharge");
    game["menu"]["amount"] = json!(4);
    game["mode"] = json!("carried");
    game["rules"] = json!(13411422174518496975_u64);
    let old = json!({"game":game,"checksum":15502308805644365796_u64});
    fs::write(crt.dir.join(SAVE), old.to_string()).unwrap();
    let state = crt.replay(&["--load", SAVE, "--replay", "0.", "--save", SAVE]);
    assert_eq!(instance(&state, 12)["battery"]["charges"], 60);
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", ""]), state);
}

/// The material's chip resistance and the parent weapon's damage range
/// affect every future hit. Reject either change without replacing the save.
#[test]
fn saves_check_inherited_weapon_limits_and_materials() {
    let crt = Sandbox::with_local_tiles();
    let path = crt.data.join("weapon.json");
    let mut data = survival_records();
    let records = data.as_array_mut().unwrap();
    let parent = records
        .iter()
        .position(|v| v["abstract"] == "base")
        .unwrap();
    records[parent]["material"] = json!("wood");
    records[parent]["damage_states"] = json!([-1, 2]);
    let material = records.len();
    records.push(json!({"type":"material","id":"wood","chip_resist":10}));
    fs::write(&path, data.to_string()).unwrap();
    let state = crt.replay(&[
        "--survival",
        "--shelter-item",
        "my_club",
        "--replay",
        "w=",
        "--save",
        SAVE,
    ]);
    assert_eq!(instance(&state, 12)["weapon_condition"]["max_damage"], 2);
    assert_eq!(instance(&state, 12)["wear_one_in"], 120);
    let original = fs::read(crt.dir.join(SAVE)).unwrap();
    for (index, key, value) in [
        (parent, "damage_states", json!([-1, 3])),
        (material, "chip_resist", json!(12)),
    ] {
        let mut changed = data.clone();
        changed[index][key] = value;
        fs::write(&path, changed.to_string()).unwrap();
        let out = crt.run(&["--load", SAVE, "--replay", "=", "--save", SAVE]);
        assert!(
            !out.status.success()
                && String::from_utf8_lossy(&out.stderr).contains("save data mismatch")
        );
        assert_eq!(fs::read(crt.dir.join(SAVE)).unwrap(), original);
    }
}

/// A v0.13.2 club used its full 17 bash to kill a 55 HP guard in one hit.
/// Upgrading and reopening that save must preserve the kill. A new game with
/// wear disabled still applies REDUCED_BASHING, leaving the guard alive.
#[test]
fn legacy_club_keeps_raw_bashing_after_upgrading_the_save() {
    let crt = Sandbox::with_local_tiles();
    let mut data = survival_records();
    for item in data.as_array_mut().unwrap() {
        if item["id"] == "my_club" {
            item["flags"] = json!(["REDUCED_BASHING"]);
        } else if item["id"] == "mon_zombie" {
            item["hp"] = json!(55);
        }
    }
    fs::write(crt.data.join("club.json"), data.to_string()).unwrap();
    let actions = "w=sssssss";
    let old = json!({
        "game": {
            "format":"crt-save-v1","version":"0.13.2","seed":42,"survival":true,
            "survivor":{"strength":8,"dexterity":8,"melee":0,"stamina":10000},
            "shelter_item":"my_club","pickup":"automatic","actions":actions,
            "menu":{"sort":"id","filter":"","editing":false,"id":null,"typing_id":false,"count":null,"aiming":false},
            "mode":"move","guide":false,"rules":5171172763778637087_u64
        },
        "checksum":1066767773056818726_u64
    });
    fs::write(crt.dir.join(SAVE), old.to_string()).unwrap();
    let kept = crt.replay(&["--load", SAVE, "--replay", "", "--save", SAVE]);
    assert_eq!(kept["weapon_wear"], "off");
    assert_eq!(kept["equipment"]["attack_damage"], 57);
    assert_eq!(instance(&kept, 12)["weapon_condition"]["bashing"], 17);
    assert_eq!(kept["kills"], 1);
    let upgraded: Value = serde_json::from_slice(&fs::read(crt.dir.join(SAVE)).unwrap()).unwrap();
    assert_eq!(upgraded["game"]["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", ""]), kept);

    let fresh = crt.replay(&[
        "--survival",
        "--shelter-item",
        "my_club",
        "--weapon-wear",
        "off",
        "--replay",
        actions,
        "--save",
        SAVE,
    ]);
    assert_eq!(fresh["equipment"]["attack_damage"], 48);
    assert_eq!(instance(&fresh, 12)["weapon_condition"]["bashing"], 8);
    assert_eq!(fresh["kills"], 0);
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", ""]), fresh);
}

/// A v0.13.3 save ended with the second shield highlighted. Restore its
/// number, wear setting and inventory, then equip it and save the new side.
#[test]
fn a_saved_selection_can_equip_a_previously_unwearable_shield() {
    let crt = Sandbox::new("");
    let old = json!({
        "game": {
            "format":"crt-save-v1","version":"0.13.3","seed":42,"survival":true,
            "survivor":{"strength":8,"dexterity":8,"melee":0,"stamina":10000},
            "shelter_item":"shield_wooden","pickup":"automatic","weapon_wear":"always","actions":"w",
            "menu":{"sort":"id","filter":"","editing":false,"id":13,"typing_id":true,"count":null,"aiming":false},
            "mode":"carried","guide":false,"rules":8876397636942327829_u64
        },
        "checksum":6140186185257609318_u64
    });
    fs::write(crt.dir.join(SAVE), old.to_string()).unwrap();
    let kept = crt.replay(&["--load", SAVE, "--replay", "", "--save", SAVE]);
    assert_eq!(kept["weapon_wear"], "always");
    assert_eq!(kept["elapsed_moves"], 100);
    assert_eq!(kept["inventory"]["shield_wooden"], 2);
    assert!(kept["equipment"]["shield"].is_null());
    let worn = crt.replay(&["--load", SAVE, "--replay", "e;13]", "--save", SAVE]);
    assert_eq!(worn["equipment"]["shield_side"], "right");
    assert_eq!(instance(&worn, 12)["equipped"], false);
    assert_eq!(instance(&worn, 13)["equipped"], true);
    assert_eq!(worn["elapsed_moves"], 450);
    assert_eq!(worn, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// The old inventory could not fit a shield into a 1 L jacket. Replaying
/// the failed pickup must not wear it until the player actually retries.
#[test]
fn upgrading_a_failed_pickup_does_not_spend_an_extra_turn() {
    let crt = Sandbox::new("");
    let old = json!({
        "game": {
            "format":"crt-save-v1","version":"0.13.3","seed":42,"survival":true,
            "survivor":{"strength":8,"dexterity":8,"melee":0,"stamina":10000},
            "shelter_item":"shield_wooden","pickup":"manual","weapon_wear":"normal","actions":",5.,13.",
            "menu":{"sort":"id","filter":"","editing":false,"id":null,"typing_id":false,"count":null,"aiming":false},
            "mode":"move","guide":false,"rules":11872363713053416313_u64
        },
        "checksum":17122517882875507387_u64
    });
    fs::write(crt.dir.join(SAVE), old.to_string()).unwrap();
    let kept = crt.replay(&["--load", SAVE, "--replay", "", "--save", SAVE]);
    assert_eq!(kept["elapsed_moves"], 100);
    assert_eq!(kept["inventory"], json!({"jacket_leather":1}));
    assert_eq!(instance(&kept, 13)["position"], json!([101, 76]));
    assert_eq!(kept, crt.replay(&["--load", SAVE, "--replay", ""]));
    let retry = crt.replay(&["--load", SAVE, "--replay", ",13.", "--save", SAVE]);
    assert_eq!(retry["elapsed_moves"], 200);
    assert_eq!(retry["equipment"]["shield_side"], "left");
    assert_eq!(retry, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Restore midway through a side selection and compare the rest of the fight
/// with an uninterrupted game. Switching back must also survive a fresh process.
#[test]
fn shield_changes_replay_across_a_battle_and_restart() {
    let crt = Sandbox::new("");
    let start = ",2.,5.,12.;12e,13.;13";
    let options = [
        "--survival",
        "--armor-kit",
        "--manual-pickup",
        "--weapon-wear",
        "always",
    ];
    let initial = crt.replay(&[&options[..], &["--replay", ""]].concat());
    let left = crt.replay(&[&options[..], &["--replay", start, "--save", SAVE]].concat());
    assert_eq!(left["armor_kit"], true);
    assert_eq!(left["equipment"]["shield_side"], "left");
    assert_eq!(left["equipment"]["attack_cost"], 134);
    assert_eq!(left["equipment"]["stamina_cost"], 210);
    assert_eq!(left["load"]["storage_ml"], 1000);
    assert_eq!(left["load"]["volume_ml"], 0);
    let right = crt.replay(&["--load", SAVE, "--replay", "]ssssss", "--save", SAVE]);
    assert_eq!(right["equipment"]["shield_side"], "right");
    assert_eq!(instance(&right, 2)["weapon_condition"]["damage"], 1);
    assert_eq!(
        right,
        crt.replay(&[&options[..], &["--replay", &format!("{start}]ssssss")]].concat())
    );
    let again = crt.replay(&["--load", SAVE, "--replay", ";13[", "--save", SAVE]);
    assert_eq!(again["equipment"]["shield_side"], "left");
    assert_eq!(again, crt.replay(&["--load", SAVE, "--replay", ""]));
    assert_eq!(initial, crt.replay(&["--load", SAVE, "--replay", "r"]));
}

/// Give the shield an inherited coverage definition. The saved mission must
/// detect a change even when the item's common fields and id are unchanged.
#[test]
fn saves_pin_the_inherited_shield_rules() {
    let crt = Sandbox::with_local_tiles();
    let mut data = survival_records();
    let rows = data.as_array_mut().unwrap();
    let parent = rows.len();
    rows.push(json!({"type":"ARMOR","abstract":"shield","material_thickness":3,"encumbrance":15,
                     "covers":["arm_either","hand_either"],"coverage":90,"flags":["RESTRICT_HANDS"]}));
    rows.push(json!({"type":"ARMOR","id":"shield_wooden","copy-from":"shield"}));
    let path = crt.data.join("armor.json");
    fs::write(&path, data.to_string()).unwrap();
    let worn = crt.replay(&[
        "--survival",
        "--shelter-item",
        "shield_wooden",
        "--replay",
        "w;13e;13]",
        "--save",
        SAVE,
    ]);
    assert_eq!(worn["equipment"]["shield_side"], "right");
    let original = fs::read(crt.dir.join(SAVE)).unwrap();
    for (key, value) in [
        ("coverage", json!(91)),
        ("material_thickness", json!(4)),
        ("encumbrance", json!(16)),
        ("covers", json!(["arm_either"])),
        ("flags", json!([])),
    ] {
        let mut changed = data.clone();
        changed[parent][key] = value;
        fs::write(&path, changed.to_string()).unwrap();
        let out = crt.run(&["--load", SAVE, "--replay", "", "--save", SAVE]);
        assert!(
            !out.status.success()
                && String::from_utf8_lossy(&out.stderr).contains("save data mismatch"),
            "{key}: {out:?}"
        );
        assert_eq!(fs::read(crt.dir.join(SAVE)).unwrap(), original);
    }
}

/// In v0.13.3 a failed shield pickup cleared the notice that running stopped.
/// Upgrade and reload the save before retrying the pickup on the same square.
#[test]
fn legacy_pickup_keeps_the_previous_run_notice_cleared() {
    let crt = Sandbox::new("");
    let old = json!({
        "game": {
            "format":"crt-save-v1","version":"0.13.3","seed":42,"survival":true,
            "survivor":{"strength":8,"dexterity":8,"melee":0,"stamina":1001},
            "shelter_item":"shield_wooden","pickup":"manual","weapon_wear":"normal","actions":"!w,12.",
            "menu":{"sort":"id","filter":"","editing":false,"id":null,"typing_id":false,"count":null,"aiming":false},
            "mode":"move","guide":false,"rules":5491575900684666080_u64
        },
        "checksum":6541329009392661595_u64
    });
    fs::write(crt.dir.join(SAVE), old.to_string()).unwrap();
    let kept = crt.replay(&["--load", SAVE, "--replay", "", "--save", SAVE]);
    assert_eq!(kept["elapsed_moves"], 50);
    assert_eq!(kept["survivor"]["stamina"], 944);
    assert_eq!(
        kept["movement"],
        json!({"mode":"walk","can_run":false,"auto_stopped":false})
    );
    assert_eq!(kept["player"], json!([101, 76]));
    assert_eq!(instance(&kept, 12)["position"], kept["player"]);
    assert_eq!(instance(&kept, 12)["equipped"], false);
    assert!(kept["equipment"]["shield"].is_null());
    assert_eq!(kept, crt.replay(&["--load", SAVE, "--replay", ""]));

    let retry = crt.replay(&["--load", SAVE, "--replay", ",12.", "--save", SAVE]);
    assert_eq!(retry["elapsed_moves"], 150);
    assert_eq!(retry["equipment"]["shield_side"], "left");
    assert_eq!(instance(&retry, 12)["equipped"], true);
    assert_eq!(instance(&retry, 13)["position"], kept["player"]);
    assert_eq!(retry, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// A v0.13.3 survivor tried to recover dropped gloves after a fight.
/// Keep the damage but clear both combat notices until a new action occurs.
#[test]
fn legacy_pickup_keeps_the_previous_hit_and_wear_notices_cleared() {
    let crt = Sandbox::new("");
    let old = json!({
        "game": {
            "format":"crt-save-v1","version":"0.13.3","seed":42,"survival":true,
            "survivor":{"strength":8,"dexterity":8,"melee":0,"stamina":10000},
            "shelter_item":"gloves_leather","pickup":"manual","weapon_wear":"always",
            "actions":",2.,5.,12.sssss;12*1.;5*1.s,12.",
            "menu":{"sort":"id","filter":"","editing":false,"id":null,"typing_id":false,"count":null,"aiming":false},
            "mode":"move","guide":false,"rules":10862581790358691655_u64
        },
        "checksum":2268807843460613348_u64
    });
    fs::write(crt.dir.join(SAVE), old.to_string()).unwrap();
    let kept = crt.replay(&["--load", SAVE, "--replay", "", "--save", SAVE]);
    assert_eq!(kept["elapsed_moves"], 1252);
    assert_eq!(kept["hp"], 79);
    assert_eq!(kept["inventory"], json!({"bat":1}));
    assert_eq!(instance(&kept, 2)["weapon_condition"]["damage"], 1);
    assert_eq!(instance(&kept, 12)["position"], json!([101, 81]));
    assert!(kept.get("last_hit").is_none());
    assert!(kept.get("last_weapon_wear").is_none());
    assert_eq!(kept, crt.replay(&["--load", SAVE, "--replay", ""]));

    let retry = crt.replay(&["--load", SAVE, "--replay", ",12.", "--save", SAVE]);
    assert_eq!(retry["elapsed_moves"], 1352);
    assert_eq!(retry["equipment"]["gloves"], "gloves_leather");
    assert_eq!(instance(&retry, 12)["equipped"], true);
    assert_eq!(retry["hp"], 71);
    assert_eq!(retry["last_hit"]["part"], "torso");
    assert!(retry.get("last_weapon_wear").is_none());
    assert_eq!(retry, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// At strength 1 the bat takes both hands. Preserve the v0.13.3 storage
/// failure across an upgrade and show the new shield conflict only on retry.
#[test]
fn legacy_pickup_shows_the_original_failure_until_the_shield_is_retried() {
    let crt = Sandbox::new("");
    let old = json!({
        "game": {
            "format":"crt-save-v1","version":"0.13.3","seed":42,"survival":true,
            "survivor":{"strength":1,"dexterity":8,"melee":0,"stamina":10000},
            "shelter_item":"shield_wooden","pickup":"manual","weapon_wear":"normal","actions":",2.,12.",
            "menu":{"sort":"id","filter":"","editing":false,"id":null,"typing_id":false,"count":null,"aiming":false},
            "mode":"move","guide":false,"rules":5491575900684666080_u64
        },
        "checksum":3473999125480109789_u64
    });
    fs::write(crt.dir.join(SAVE), old.to_string()).unwrap();
    let shown = crt.success(&["--load", SAVE, "--lang", "en"]);
    assert!(shown.contains("Not enough storage space."), "{shown}");
    let _ = crt.replay(&["--load", SAVE, "--replay", "", "--save", SAVE]);
    let saved: Value = serde_json::from_slice(&fs::read(crt.dir.join(SAVE)).unwrap()).unwrap();
    assert_eq!(saved["game"]["version"], env!("CARGO_PKG_VERSION"));
    let resumed = crt.success(&["--load", SAVE, "--lang", "ko"]);
    assert!(resumed.contains("수납 공간이 부족합니다."), "{resumed}");

    let retry = crt.replay(&["--load", SAVE, "--replay", ",12.", "--save", SAVE]);
    assert_eq!(retry["elapsed_moves"], 100);
    assert_eq!(retry["equipment"]["weapon"], "bat");
    assert_eq!(instance(&retry, 2)["two_handed"], true);
    assert_eq!(instance(&retry, 12)["position"], json!([101, 76]));
    let blocked = crt.success(&["--load", SAVE, "--lang", "en"]);
    assert!(
        blocked.contains("This shield blocks two-handed use."),
        "{blocked}"
    );
}

/// The fixtures and checksums below come from the v0.13.4 executable.
/// Continue the saved input, upgrade in place, then reload in another process.
fn upgrade_0134(crt: &Sandbox, game: &Value, checksum: u64, keys: &str) -> Value {
    let path = crt.dir.join(SAVE);
    let old = json!({"game":game,"checksum":checksum});
    fs::write(&path, old.to_string()).unwrap();
    let state = crt.replay(&["--load", SAVE, "--replay", keys, "--save", SAVE]);
    let saved: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(saved["game"]["version"], env!("CARGO_PKG_VERSION"));
    assert!(saved["game"].get("encounter").is_none());
    assert_eq!(state, crt.replay(&["--load", SAVE, "--replay", ""]));
    state
}

/// The automatic relay already collected the battery. The manual relay
/// paused on its number. Both can transmit after completing their own input.
#[test]
fn v0134_relay_resumes_both_pickup_modes() {
    let crt = Sandbox::new("");
    let mut game = json!({
        "format":"crt-save-v1","version":"0.13.4","seed":null,"survival":false,
        "survivor":null,"shelter_item":null,"pickup":"automatic","actions":"ddwwwwwwwwww",
        "menu":{"sort":"id","filter":"","editing":false,"id":null,"typing_id":false,"count":null,"aiming":false},
        "mode":"move","guide":false,"rules":11476421873260757779_u64
    });
    let route = "dddddd dddddd dddddd";
    let auto = upgrade_0134(&crt, &game, 7688706482040870124, route);
    assert_eq!(auto["phase"], "transmitted");
    assert_eq!(auto["elapsed_moves"], 3300);

    game["pickup"] = json!("manual");
    game["mode"] = json!("nearby");
    game["menu"]["id"] = json!(1);
    game["menu"]["typing_id"] = json!(true);
    let manual = upgrade_0134(&crt, &game, 10402624158041046418, &format!(".{route}"));
    assert_eq!(manual["manual_pickup"], true);
    assert_eq!(manual["phase"], "transmitted");
    assert_eq!(manual["elapsed_moves"], 3400);
}

/// Finish a pour from the dropped bottle into the carried IV bag. The
/// v0.13.4 rules include the liquid, both vessels and the jacket's storage.
#[test]
fn v0134_water_kit_resumes_a_partial_target_number() {
    let crt = Sandbox::new("");
    let game = json!({
        "format":"crt-save-v1","version":"0.13.4","seed":42,"survival":true,
        "survivor":{"strength":8,"dexterity":8,"melee":0,"stamina":10000},
        "shelter_item":null,"water_kit":true,"pickup":"manual","weapon_wear":"normal",
        "actions":",5.,12.,13.;12f13.;12*1.",
        "menu":{"sort":"id","filter":"","editing":false,"id":1,"typing_id":true,"count":null,
                "aiming":false,"pour_from":12},
        "mode":"nearby","guide":false,"rules":5867608024690255922_u64
    });
    let poured = upgrade_0134(&crt, &game, 17456392870016913938, "3.;13.,13.");
    assert_eq!(poured["elapsed_moves"], 852);
    assert!(instance(&poured, 12)["contents"].is_null());
    assert_eq!(instance(&poured, 13)["contents"]["instance"], 15);
    assert_eq!(instance(&poured, 13)["contents"]["charges"], 2);
    assert_eq!(poured["load"]["volume_ml"], 550);
}

/// The same item was wearable in a new v0.13.4 game and too large to pick
/// up in a v0.13.3 game re-saved by v0.13.4. Only the latter needs a retry.
#[test]
fn v0134_distinguishes_a_worn_shield_from_an_inherited_pickup_failure() {
    let crt = Sandbox::new("");
    let mut game = json!({
        "format":"crt-save-v1","version":"0.13.4","seed":42,"survival":true,
        "survivor":{"strength":8,"dexterity":8,"melee":0,"stamina":10000},
        "shelter_item":"shield_wooden","pickup":"manual","weapon_wear":"normal","actions":",5.,13.",
        "menu":{"sort":"id","filter":"","editing":false,"id":null,"typing_id":false,"count":null,"aiming":false},
        "mode":"move","guide":false,"rules":17053466531940486502_u64
    });
    let worn = upgrade_0134(&crt, &game, 8621116195926919349, "");
    assert_eq!(worn["elapsed_moves"], 200);
    assert_eq!(worn["equipment"]["shield_side"], "left");
    assert_eq!(instance(&worn, 13)["equipped"], true);

    game["actions"] = json!(",5.");
    game["legacy_pickup"] = json!(13);
    let failed = upgrade_0134(&crt, &game, 12210929290341508981, "");
    assert_eq!(failed["elapsed_moves"], 100);
    assert_eq!(instance(&failed, 13)["position"], json!([101, 76]));
    let notice = crt.success(&["--load", SAVE, "--lang", "en"]);
    assert!(notice.contains("Not enough storage space."), "{notice}");
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", ",13."]), worn);
}

/// The automatic pickup gave the survivor two identical shields. Resume
/// aiming a drop of the replaced shield, then change sides with the other.
#[test]
fn v0134_moves_the_replaced_shield_without_unequipping_the_new_one() {
    let crt = Sandbox::new("");
    let game = json!({
        "format":"crt-save-v1","version":"0.13.4","seed":42,"survival":true,
        "survivor":{"strength":8,"dexterity":8,"melee":0,"stamina":10000},
        "shelter_item":"shield_wooden","pickup":"automatic","weapon_wear":"always",
        "actions":"w;12e;12];13e;13]",
        "menu":{"sort":"id","filter":"","editing":false,"id":12,"typing_id":true,"count":null,"aiming":true},
        "mode":"carried","guide":false,"rules":3359727536689587946_u64
    });
    let right = upgrade_0134(&crt, &game, 1756206943034265902, "");
    assert_eq!(right["equipment"]["shield_side"], "right");
    assert_eq!(right["elapsed_moves"], 800);
    assert_eq!(right["inventory"]["shield_wooden"], 2);
    let left = crt.replay(&["--load", SAVE, "--replay", "2;13[", "--save", SAVE]);
    assert_eq!(left["equipment"]["shield_side"], "left");
    assert_eq!(left["elapsed_moves"], 1300);
    assert_eq!(left["inventory"]["shield_wooden"], 1);
    assert_eq!(instance(&left, 12)["position"], json!([101, 77]));
    assert_eq!(instance(&left, 13)["equipped"], true);
    assert_eq!(left, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Resume a v0.13.4 armor kit with the shield selected. The saved wear
/// setting must damage the bat when the first guard is hit after switching sides.
#[test]
fn v0134_armor_kit_keeps_gloves_shield_and_wear_in_combat() {
    let crt = Sandbox::new("");
    let game = json!({
        "format":"crt-save-v1","version":"0.13.4","seed":42,"survival":true,
        "survivor":{"strength":8,"dexterity":8,"melee":0,"stamina":10000},
        "shelter_item":null,"armor_kit":true,"pickup":"manual","weapon_wear":"always",
        "actions":",2.,5.,12.;12e,13.;13]",
        "menu":{"sort":"id","filter":"","editing":false,"id":13,"typing_id":true,"count":null,"aiming":false},
        "mode":"carried","guide":false,"rules":10200742865624764616_u64
    });
    let fight = upgrade_0134(&crt, &game, 11765943544728434793, "[ssssss");
    assert_eq!(fight["equipment"]["shield_side"], "left");
    assert_eq!(fight["equipment"]["gloves"], "gloves_leather");
    assert_eq!(fight["weapon_wear"], "always");
    assert_eq!(instance(&fight, 2)["weapon_condition"]["damage"], 1);
    assert_eq!(fight["elapsed_moves"], 1634);
    assert_eq!(fight["hp"], 95);
}

/// These checksums are from the v0.14.0 executable. Its immediate bandage
/// healing and its pending prison loot pickup must survive an in-place upgrade.
#[test]
fn v014_health_and_prison_loot_keep_their_original_rules() {
    let crt = Sandbox::new("");
    let valley = json!({
        "format":"crt-save-v1","version":"0.14.0","seed":42,"survival":true,
        "survivor":{"strength":8,"dexterity":8,"melee":0,"stamina":10000},
        "shelter_item":"bat_metal_bolted","pickup":"automatic","weapon_wear":"normal",
        "actions":"aeddvasssssssf",
        "menu":{"sort":"id","filter":"","editing":false,"id":null,"typing_id":false,"count":null,"aiming":false},
        "mode":"move","guide":false,"rules":16492404480499565448_u64
    });
    let prison = json!({
        "format":"crt-save-v1","version":"0.14.0","seed":42,
        "encounter":"prison_1_b_9_hidden","survival":true,
        "survivor":{"strength":8,"dexterity":8,"melee":0,"stamina":10000},
        "shelter_item":null,"pickup":"automatic","weapon_wear":"normal","actions":"sss",
        "menu":{"sort":"id","filter":"","editing":false,"id":25,"typing_id":true,"count":null,"aiming":false},
        "mode":"nearby","guide":false,"rules":12887714161413719669_u64
    });
    for (game, checksum, keys) in [
        (valley, 10344363181146332511_u64, ""),
        (prison, 14673214756389415318_u64, "."),
    ] {
        let path = crt.dir.join(SAVE);
        fs::write(&path, json!({"game":game,"checksum":checksum}).to_string()).unwrap();
        let state = crt.replay(&["--load", SAVE, "--replay", keys, "--save", SAVE]);
        let upgraded: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(upgraded["game"]["version"], env!("CARGO_PKG_VERSION"));
        assert!(upgraded["game"].get("injury_start").is_none());
        assert!(state.get("injuries").is_none());
        assert_eq!(state["hp"], 100);
        if keys.is_empty() {
            assert_eq!(state["inventory"]["bandages"], 2);
            assert_eq!(state["elapsed_moves"], 1606);
        } else {
            assert_eq!(state["inventory"], json!({"striped_shirt":1}));
            assert_eq!(instance(&state, 26)["position"], json!([20, 12]));
        }
        assert_eq!(state, crt.replay(&["--load", SAVE, "--replay", ""]));
    }
}

/// Resume at the treatment picker, confirm a left leg dressing, then undo
/// the entire run. The original cut must be applied exactly once each time.
#[test]
fn wounded_valley_restarts_with_the_initial_cut_and_resumes_mid_treatment() {
    let crt = Sandbox::new("");
    let start = ["--survival", "--wound", "leg_l:cut:18", "--replay"];
    let run = |keys| crt.replay(&[start.as_slice(), &[keys]].concat());
    let before = run("");
    assert_eq!(before["injuries"]["parts"]["leg_l"]["hp"], 66);
    assert!(
        before["injuries"]["parts"]["leg_l"]["bleeding"]
            .as_u64()
            .unwrap()
            > 0
    );
    assert!(before["movement"]["floor_walk_cost"].as_u64().unwrap() > 100);
    let pending = crt.replay(&[start.as_slice(), &["sf", "--save", SAVE]].concat());
    assert_eq!(pending["treatment_pending"], true);
    assert_eq!(pending["inventory"]["bandages"], 3);
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", ""]), pending);
    let after = crt.replay(&["--load", SAVE, "--replay", "5", "--save", SAVE]);
    assert_eq!(after, run("sf5"));
    assert_eq!(after["inventory"]["bandages"], 2);
    assert_eq!(after["injuries"]["last_treated"], "leg_l");
    assert_eq!(after["injuries"]["parts"]["leg_l"]["bandaged"], true);
    assert_eq!(
        after["injuries"]["parts"]["leg_r"],
        before["injuries"]["parts"]["leg_r"]
    );
    assert!(after.get("treatment_pending").is_none());
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", ""]), after);
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", "r"]), before);
    for option in [&["--injuries"][..], &["--wound", "torso:bash:1"]] {
        crt.reject(&[&["--load", SAVE, "--replay", ""], option].concat());
    }
}

/// Let a prisoner land a blow and save again inside the treatment picker.
/// Even without a dressing, the canceled or failed action costs no time.
#[test]
fn encounter_restores_a_real_hit_and_the_treatment_prompt() {
    let crt = Sandbox::new("");
    let map = "prison_1_b_9_hidden";
    let hit = crt.replay(&[
        "--encounter",
        map,
        "--injuries",
        "--replay",
        "..",
        "--save",
        SAVE,
    ]);
    assert!(hit.get("last_hit").is_some(), "{hit}");
    assert!(hit["injuries"]["parts"]
        .as_object()
        .unwrap()
        .values()
        .any(|s| s["hp"] != s["max_hp"]));
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", ""]), hit);
    let choosing = crt.replay(&["--load", SAVE, "--replay", "f", "--save", SAVE]);
    assert_eq!(choosing["treatment_pending"], true);
    let continued = crt.replay(&["--load", SAVE, "--replay", "1ss", "--save", SAVE]);
    assert_eq!(
        continued,
        crt.replay(&["--encounter", map, "--injuries", "--replay", "..f1ss"])
    );
    assert_eq!(continued, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Body HP and the heal actor affect injury histories only. Verify the
/// refusal happens before replacing the checkpoint in the same slot.
#[test]
fn changing_injury_rules_protects_only_saves_using_them() {
    let crt = Sandbox::with_local_tiles();
    let file = crt.data.join("survival.json");
    let mut records = survival_records();
    records[7]["use_action"]["bleed"] = json!(0.9);
    let parts = crt_core::BodyPart::ALL.map(
        |part| json!({"type":"body_part","id":part.id(),"base_hp":60,"hit_size_relative":[1,1,1]}),
    );
    let torso = records.as_array().unwrap().len();
    records.as_array_mut().unwrap().extend(parts);
    fs::write(&file, records.to_string()).unwrap();
    let old = crt.replay(&["--survival", "--replay", "s", "--save", "basic.json"]);
    let live = crt.replay(&["--survival", "--injuries", "--replay", "sf", "--save", SAVE]);
    let original = fs::read(crt.dir.join(SAVE)).unwrap();
    for change in [
        "/7/use_action/bleed".to_owned(),
        format!("/{torso}/base_hp"),
    ] {
        let mut altered = records.clone();
        *altered.pointer_mut(&change).unwrap() = if change.ends_with("bleed") {
            json!(0.8)
        } else {
            json!(61)
        };
        fs::write(&file, altered.to_string()).unwrap();
        let out = crt.run(&["--load", SAVE, "--replay", "1", "--save", SAVE]);
        assert!(
            !out.status.success()
                && String::from_utf8_lossy(&out.stderr).contains("save data mismatch"),
            "{out:?}"
        );
        assert_eq!(original, fs::read(crt.dir.join(SAVE)).unwrap());
        assert_eq!(old, crt.replay(&["--load", "basic.json", "--replay", ""]));
    }
    fs::write(&file, records.to_string()).unwrap();
    assert_eq!(live, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// An automatic walker can die with a broken leg, but the player can
/// still choose a different route, save and continue at the slower pace.
#[test]
fn severe_injuries_allow_manual_play_when_the_solver_dies() {
    let crt = Sandbox::new("");
    for wound in ["leg_r:bash:84", "torso:bash:75", "head:cut:83"] {
        let opts = ["--survival", "--wound", wound];
        let before = crt.replay(&[opts.as_slice(), &["--replay", "", "--save", SAVE]].concat());
        assert_eq!(before["phase"], "find_battery");
        assert!(before["remaining_moves"].as_u64().unwrap() > 0);
        let restored = crt.replay(&["--load", SAVE, "--replay", ""]);
        assert_eq!(restored, before);
        for cmd in ["--route", "--demo"] {
            let out = crt.run(&[opts.as_slice(), &[cmd]].concat());
            assert!(!out.status.success() && out.stdout.is_empty());
            assert!(String::from_utf8_lossy(&out.stderr).contains("no surviving automatic route"));
        }
    }
}

/// The guard lands two blows on seed 42. Save after the second, then
/// dress only the worse injury. The jacket must still absorb the arm hit.
#[test]
fn wounded_valley_combat_preserves_coverage_and_treatment_choice() {
    let crt = Sandbox::new("");
    let hit = crt.replay(&[
        "--survival",
        "--injuries",
        "--replay",
        "aeddvassssss",
        "--save",
        SAVE,
    ]);
    assert_eq!(hit["last_hit"], json!({"part":"arm_l","blocked":3}));
    assert_eq!(hit["injuries"]["parts"]["arm_l"]["hp"], 83);
    assert_eq!(hit["injuries"]["parts"]["leg_r"]["hp"], 79);
    assert_eq!(hit["injuries"]["treatment_target"], "leg_r");
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", ""]), hit);
    let pending = crt.replay(&["--load", SAVE, "--replay", "sif", "--save", SAVE]);
    assert_eq!(pending["treatment_pending"], true);
    let dressed = crt.replay(&["--load", SAVE, "--replay", "6", "--save", SAVE]);
    assert_eq!(dressed["injuries"]["parts"]["leg_r"]["bandaged"], true);
    assert_eq!(
        dressed["injuries"]["parts"]["arm_l"],
        hit["injuries"]["parts"]["arm_l"]
    );
    assert_eq!(
        dressed,
        crt.replay(&["--survival", "--injuries", "--replay", "aeddvassssss sif6"])
    );
    assert_eq!(dressed, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// The v0.15.0 binary saved a left-leg cut during the treatment picker.
/// Replaying the file must not opt this wounded survivor into detailed combat.
#[test]
fn v015_treatment_does_not_enable_new_combat_on_upgrade() {
    let crt = Sandbox::new("");
    let game = json!({
        "format":"crt-save-v1","version":"0.15.0","seed":42,"survival":true,
        "survivor":{"strength":8,"dexterity":8,"melee":0,"stamina":10000},
        "shelter_item":"bat_metal_bolted","pickup":"automatic","weapon_wear":"normal",
        "injury_start":{"wound":{"part":"leg_l","kind":"cut","damage":18}},"actions":"s",
        "menu":{"sort":"id","filter":"","editing":false,"id":null,"typing_id":false,"count":null,"aiming":false},
        "mode":"treat","guide":false,"rules":139920653725300090_u64
    });
    let path = crt.dir.join(SAVE);
    fs::write(
        &path,
        json!({"game":game,"checksum":3072756125709946155_u64}).to_string(),
    )
    .unwrap();
    let after = crt.replay(&["--load", SAVE, "--replay", "5", "--save", SAVE]);
    assert_eq!(after["elapsed_moves"], 438);
    assert_eq!(after["injuries"]["parts"]["leg_l"]["bandaged"], true);
    assert!(after.get("combat").is_none());
    assert_eq!(after, crt.replay(&["--load", SAVE, "--replay", ""]));
    let upgraded: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(upgraded["game"]["version"], env!("CARGO_PKG_VERSION"));
    assert!(upgraded["game"].get("combat").is_none());
}

/// Reopen the second attack in a two-page exchange and take the next
/// swing. The same actor must defend and the next dice must match live play.
#[test]
fn combat_log_replays_attacks_and_resumes_the_selected_page() {
    let crt = Sandbox::new("");
    let map = "prison_1_b_9_hidden";
    let log = crt.replay(&[
        "--encounter",
        map,
        "--combat",
        "--replay",
        "sss?]",
        "--save",
        SAVE,
    ]);
    assert_eq!(log["combat_pages"], 2);
    assert_eq!(log["combat_page"], 2);
    assert_eq!(log["elapsed_moves"], 168);
    assert_eq!(log["combat_report"]["attacks"][0]["result"], "critical");
    assert_eq!(log["combat_report"]["attacks"][0]["damage"][0]["dealt"], 5);
    assert_eq!(log["combat_report"]["attacks"][1]["part"], "leg_r");
    assert_eq!(log["injuries"]["parts"]["leg_r"]["hp"], 75);
    assert_eq!(log, crt.replay(&["--load", SAVE, "--replay", ""]));
    let next = crt.replay(&["--load", SAVE, "--replay", "?ss", "--save", SAVE]);
    assert_eq!(
        next,
        crt.replay(&["--encounter", map, "--combat", "--replay", "sssss"])
    );
    assert_eq!(next["combat_report"]["attacks"][0]["result"], "miss");
    let end = crt.replay(&[
        "--load",
        SAVE,
        "--replay",
        &format!("{}?", ".".repeat(100)),
        "--save",
        SAVE,
    ]);
    assert_eq!(end["phase"], "dead");
    assert_eq!(end["combat_page"], 1);
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", ""]), end);
    let restarted = crt.replay(&["--load", SAVE, "--replay", "r"]);
    assert_eq!(
        restarted,
        crt.replay(&["--encounter", map, "--combat", "--replay", ""])
    );
}

/// The shirt's physical number survives under two other layers. Swapping
/// just the shirt after reload leaves the vest and jacket equipped.
#[test]
fn three_layers_and_a_spare_survive_reloading_and_switching_copies() {
    let crt = Sandbox::new("");
    let start = [
        "--survival",
        "--combat",
        "--shelter-item",
        "striped_shirt",
        "--replay",
    ];
    let worn = crt.replay(&[start.as_slice(), &["w=sdvdx", "--save", SAVE]].concat());
    assert_eq!(worn["equipment"]["worn"], json!([12, 5, 6]));
    assert_eq!(worn["equipment"]["protection"], 19);
    assert_eq!(instance(&worn, 12)["armor"]["layer"], "regular");
    assert_eq!(instance(&worn, 6)["armor"]["layer"], "underwear");
    assert_eq!(instance(&worn, 5)["armor"]["layer"], "outer");
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", ""]), worn);
    let swapped = crt.replay(&["--load", SAVE, "--replay", ";13e", "--save", SAVE]);
    assert_eq!(swapped["equipment"]["worn"], json!([5, 6, 13]));
    assert_eq!(worn["load"], swapped["load"]);
    assert_eq!(instance(&swapped, 12)["equipped"], false);
    assert_eq!(instance(&swapped, 13)["equipped"], true);
    assert_eq!(
        swapped,
        crt.replay(&[start.as_slice(), &["w=sdvdx;13e"]].concat())
    );
}

/// Check individual material, dodge and inherited defense changes against
/// a combat save. Shared HP histories must remain independent of those fields.
#[test]
fn combat_rules_check_inherited_armor_material_and_monster_dodge() {
    let crt = Sandbox::with_local_tiles();
    let path = crt.data.join("combat.json");
    let mut records = survival_records();
    records[4]["material"] = json!("shell");
    records[4]["flags"] = json!(["OUTER"]);
    records[4]["covers"] = json!("torso");
    records[4]["coverage"] = json!(100);
    records[6]["flags"] = json!(["SKINTIGHT"]);
    records[10]["dodge"] = json!(1);
    records.as_array_mut().unwrap().push(
        json!({"type":"material","id":"shell","chip_resist":5,"cut_resist":3,"bash_resist":1}),
    );
    fs::write(&path, records.to_string()).unwrap();
    let old = crt.replay(&["--survival", "--replay", "dv", "--save", "old.json"]);
    let live = crt.replay(&["--survival", "--combat", "--replay", "dv", "--save", SAVE]);
    let saved = fs::read(crt.dir.join(SAVE)).unwrap();
    for pointer in ["/13/cut_resist", "/10/dodge", "/13/chip_resist"] {
        let mut changed = records.clone();
        *changed.pointer_mut(pointer).unwrap() = json!(7);
        fs::write(&path, changed.to_string()).unwrap();
        let out = crt.run(&["--load", SAVE, "--save", SAVE, "--replay", ""]);
        assert!(
            !out.status.success()
                && String::from_utf8_lossy(&out.stderr).contains("save data mismatch"),
            "{pointer}: {out:?}"
        );
        assert_eq!(saved, fs::read(crt.dir.join(SAVE)).unwrap());
        assert_eq!(old, crt.replay(&["--load", "old.json", "--replay", ""]));
    }
    fs::write(&path, records.to_string()).unwrap();
    assert_eq!(live, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// The previous binary wrote this checkpoint while reading a combat log.
/// Loading retains page two and must leave the new ranged rules disabled.
#[test]
fn v016_log_and_melee_rules_survive_a_checkpoint_upgrade() {
    let crt = Sandbox::new("");
    let game = json!({
        "format":"crt-save-v1","version":"0.16.0","seed":42,"survival":true,
        "survivor":{"strength":8,"dexterity":8,"melee":0,"stamina":10000},
        "shelter_item":"bat_metal_bolted","pickup":"automatic","weapon_wear":"normal",
        "injury_start":{"wound":null},"combat":true,"combat_page":1,"actions":"aeddvassssss",
        "menu":{"sort":"id","filter":"","editing":false,"id":null,"typing_id":false,"count":null,"aiming":false},
        "mode":"combat","guide":false,"rules":11437503892922695520_u64
    });
    fs::write(
        crt.dir.join(SAVE),
        json!({"game":game,"checksum":12966868201854622481_u64}).to_string(),
    )
    .unwrap();
    let log = crt.replay(&["--load", SAVE, "--replay", "", "--save", SAVE]);
    assert_eq!(log["combat_page"], 2);
    assert_eq!(log["elapsed_moves"], 1203);
    assert!(log.get("ranged").is_none());
    assert_eq!(log, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Reload at the shelter and move the cursor independently of the paid aim.
/// The next shot and a later magazine ejection must agree across processes.
#[test]
fn resume_aim_fire_and_return_the_same_detached_magazine() {
    let crt = Sandbox::new("");
    let first = crt.replay(&[
        "--survival",
        "--ranged-kit",
        "glock_19",
        "--replay",
        ":*ddd+d",
        "--save",
        SAVE,
    ]);
    assert_eq!(first["aim"]["target"]["x"], 105);
    assert_eq!(first["aim_target"]["x"], 104);
    assert!(first["recoil"].as_u64().unwrap() < 3000);
    assert_eq!(first["equipment"]["ranged"]["magazine_instance"], 15);
    assert_eq!(first["equipment"]["ranged"]["rounds"], 15);
    assert_eq!(instance(&first, 16)["rounds"], 35);
    assert_eq!(first, crt.replay(&["--load", SAVE, "--replay", ""]));
    let shot = crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    assert_eq!(shot["ranged_report"]["projectile"], "9mm");
    assert_eq!(shot["equipment"]["ranged"]["rounds"], 14);
    assert_eq!(
        shot,
        crt.replay(&[
            "--survival",
            "--ranged-kit",
            "glock_19",
            "--replay",
            ":*ddd+d."
        ])
    );
    let unloaded = crt.replay(&["--load", SAVE, "--replay", "-", "--save", SAVE]);
    assert_eq!(instance(&unloaded, 15)["rounds"], 14);
    assert_eq!(instance(&unloaded, 15)["ammo"], "9mm");
    assert_eq!(instance(&unloaded, 15)["weight_mg"], 203000);
    let inserted = crt.replay(&["--load", SAVE, "--replay", ":"]);
    assert_eq!(inserted["equipment"]["ranged"], shot["equipment"]["ranged"]);
    assert_eq!(instance(&inserted, 16)["rounds"], 35);
}

/// Save a selected grenade before the throw, then save the live fuse.
/// Reloading must never reset its timer or create another throwable copy.
#[test]
fn resume_throw_cursor_and_partial_fuse_before_detonation() {
    let crt = Sandbox::new("");
    let selected = crt.replay(&[
        "--survival",
        "--ranged-kit",
        "glock_19",
        "--replay",
        ";17@ddd",
        "--save",
        SAVE,
    ]);
    assert_eq!(selected["aim"]["thrown"], 17);
    assert_eq!(selected["elapsed_moves"], 0);
    let armed = crt.replay(&["--load", SAVE, "--replay", ".55", "--save", SAVE]);
    assert_eq!(armed["elapsed_moves"], 266);
    assert_eq!(armed["active_explosives"][0]["detonate_at"], 500);
    assert!(!armed["item_instances"]
        .as_array()
        .unwrap()
        .iter()
        .any(|it| it["instance"] == 17));
    assert_eq!(armed, crt.replay(&["--load", SAVE, "--replay", ""]));
    let burst = crt.replay(&["--load", SAVE, "--replay", "555", "--save", SAVE]);
    assert_eq!(burst["active_explosives"], json!([]));
    assert_eq!(
        burst,
        crt.replay(&[
            "--survival",
            "--ranged-kit",
            "glock_19",
            "--replay",
            ";17@ddd.55555"
        ])
    );
    assert_eq!(burst, crt.replay(&["--load", SAVE, "--replay", ""]));
}
