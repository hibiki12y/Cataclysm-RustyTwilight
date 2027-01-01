//! Exercise BN's physical mounts, cargo and resident records in the real client.
use super::*;

const FILE: &str = "border/test.sav";
const ROCK_ID: u64 = 2;

fn route(crt: &Sandbox, z: i32, bike: bool) {
    let dir = crt.dir.join("border");
    fs::create_dir_all(&dir).unwrap();
    let mut save = json!({"turn":43200,"player":{
        "id":1,"name":"Scout","abs_pos":[-61,-7,z],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
        "stamina":8000,"skills":{"survival":4}
    }});
    if bike {
        // The rider needs room to stow the 250 ml rock after unloading.
        // The waist pack takes item 1 before the basket gets its cargo.
        save["player"]["worn"] = json!([{"typeid":"fanny"}]);
        let region = json!({"layers":vec![json!([["field",32400]]);21],
            "npcs":[{"name":"Friend","id":2,"abs_pos":[-60,-5,z],"my_fac":"no_faction","myclass":"NC_SCAVENGER","inv":[],
                "attitude":3,"str_max":8,"chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR"},"body":{"torso":{"hp_cur":50,"hp_max":88}}}]});
        fs::write(dir.join("o.-1.-1"), format!("# version 30\n{region}")).unwrap();
    } else {
        let effect =
            |id: &str| json!({id:{"12":{"eff_type":id,"bp":"num_bp","intensity":1,"duration":1}}});
        save["player"]["mounted_creature"] = json!(0);
        save["player"]["effects"] = effect("riding");
        save["active_monsters"] = json!([{"typeid":"mon_horse","pos_abs":[-61,-7,z],"hp":42,"friendly":-1,
            "tack_item":{"typeid":"horse_tack"},"mounted_player_id":1,"effects":effect("ridden"),"inv":[{"typeid":"rock"}]}]);
    }
    fs::write(crt.dir.join(FILE), format!("# version 30\n{save}")).unwrap();
    for x in -3i32..=0 {
        let folder = dir.join(format!("maps/{}.-1.{z}", x.div_euclid(32)));
        fs::create_dir_all(&folder).unwrap();
        let mut cells = json!([{"version":30,"coordinates":[x*2,-1,z],"terrain":[["t_floor",144]]},
            {"version":30,"coordinates":[x*2+1,-1,z],"terrain":[["t_floor",144]]}]);
        if x == -3 && bike {
            let mount = |id: &str, item: &str, dx: i16, dy: i16| json!({"id":id,"base":{"typeid":item},"mount_dx":dx,"mount_dy":dy});
            let mut basket = mount("basketsm_bike_rear", "bike_basket", -1, 0);
            basket["items"] = json!([{"typeid":"rock","charges":1}]);
            let mut cell = mount("small_storage_battery", "small_storage_battery", 0, 0);
            cell["base"]["charges"] = json!(250);
            cells[0]["vehicles"] = json!([{"type":"bicycle_electric","posx":11,"posy":6,"faceDir":0,"owner":"no_faction","name":"Dawn",
                "parts":[mount("xlframe_vertical_2","xlframe",0,0),mount("saddle_pedal","saddle",0,0),
                mount("foot_pedals","foot_crank",0,0),mount("wheel_bicycle","wheel_bicycle",1,0),
                mount("wheel_bicycle_rear","wheel_bicycle",-1,0),basket,mount("seat","seat",0,1),
                mount("engine_electric_tiny","motor_tiny",0,0),cell]}]);
        }
        fs::write(folder.join(format!("{x}.-1.{z}.map")), cells.to_string()).unwrap();
    }
}

fn edge(crt: &Sandbox, keys: &str) -> Value {
    let state = crt.replay(&[
        "--import-bn-world",
        FILE,
        "--seed",
        "42",
        "--replay",
        keys,
        "--save",
        SAVE,
    ]);
    fs::remove_dir_all(crt.dir.join("border")).unwrap();
    state
}

fn resume(crt: &Sandbox, keys: &str) -> Value {
    crt.replay(&["--load", SAVE, "--replay", keys, "--save", SAVE])
}

/// The imported underground follower boards the actual spare seat. Reload
/// with the engine running on both sides and recover the original cargo id.
#[test]
fn underground_driver_passenger_and_cargo_reverse_together() {
    let crt = Sandbox::new("");
    route(&crt, -1, true);
    let before = edge(&crt, &format!("$b$ew{}", ".".repeat(59)));
    assert_eq!(before["bn_import"]["current_position"], json!([-2, -6, -1]));
    assert_eq!(before["vehicles"][0]["cargo"], json!([ROCK_ID]));
    let east = resume(&crt, ".");
    assert_eq!(east["active_zone"], "bn/0/-72/-1");
    assert_eq!(east["bn_import"]["current_position"], json!([1, -6, -1]));
    assert_eq!(east["vehicle_report"]["moved"], 3);
    assert_eq!(east["vehicle_report"]["moves"], 300);
    // Wave 45 `VEH_FUEL_LOAD_SCALING` (`#460`): speed-1 accel burns 1000 J and
    // each held step burns 250 J (1 * 1000 + 61 * 250 = 16250 J; 250000 - 16250).
    assert_eq!(east["vehicles"][0]["battery_j"], 233750);
    assert_eq!(east["npcs"][0]["position"], json!({"x":1,"y":67}));
    let west = resume(&crt, "5s.");
    assert_eq!(west["active_zone"], "valley");
    assert_eq!(
        west["bn_import"]["current_position"],
        before["bn_import"]["current_position"]
    );
    assert_eq!(west["vehicles"][0]["speed"], -1);
    // Brake, set reverse, then drive. Each of the three steps across
    // the boundary draws the electric motor's full 1 kJ accelerating load.
    assert_eq!(west["vehicles"][0]["battery_j"], 230750);
    for s in [&before, &east, &west] {
        assert_eq!(s["vehicles"].as_array().unwrap().len(), 1);
        assert_eq!(s["boarded_vehicle"], 1);
        assert_eq!(s["passengers"], json!([1]));
        assert_eq!(s["npcs"][0]["zone"], s["active_zone"]);
        assert_eq!(s["vehicles"][0]["zone"], s["active_zone"]);
        assert_eq!(
            s["vehicles"][0]["identity"],
            before["vehicles"][0]["identity"]
        );
        assert_eq!(s["vehicles"][0]["cargo"], json!([ROCK_ID]));
        assert_eq!(s["vehicles"][0]["holds"][0]["items"], json!([ROCK_ID]));
    }
    let unloaded = resume(&crt, "5$e$b$t1.");
    assert_eq!(unloaded["vehicles"][0]["cargo"], json!([]));
    assert_eq!(instance(&unloaded, ROCK_ID)["id"], "rock");
    assert_eq!(unloaded["inventory"]["rock"], 1);
    assert_eq!(unloaded, resume(&crt, ""));
}

/// A rider already linked in the BN source must stay paired with a single
/// horse after a source-free crossing, a restart of the process and a return.
#[test]
fn linked_bn_horse_survives_a_source_free_round_trip() {
    let crt = Sandbox::new("");
    route(&crt, 0, false);
    let before = edge(&crt, &"d".repeat(60));
    let east = resume(&crt, "d");
    assert_eq!(east["bn_import"]["current_position"], json!([0, -7, 0]));
    assert_eq!(east["elapsed_moves"], 732);
    let back = resume(&crt, "a");
    assert_eq!(back["active_zone"], "valley");
    assert_eq!(back["elapsed_moves"], 744);
    for s in [&before, &east, &back] {
        assert_eq!(s["monsters"].as_array().unwrap().len(), 1);
        let horse = &s["monsters"][0];
        assert_eq!(horse["combat_status"]["origin"], json!(["valley", 0]));
        assert_eq!(horse["position"], s["player"]);
        assert_eq!(horse["ridden"], true);
        assert_eq!(horse["hp"], 42);
        assert_eq!(horse["saddled"], true);
        assert_eq!(
            horse["animal_care"]["weight_mg"],
            before["monsters"][0]["animal_care"]["weight_mg"]
        );
    }
    assert_eq!(back, resume(&crt, ""));
}

/// Start directly on an occupied moving bike, remove every BN file,
/// then check the follower, battery, controls and physical cargo after restart.
#[test]
fn native_boarding_resumes_a_running_bike_without_replaying_board_or_start() {
    let crt = Sandbox::new("");
    route(&crt, -1, true);
    for (file, kind, y) in [(FILE, "player", -6), ("border/o.-1.-1", "npcs", -5)] {
        let path = crt.dir.join(file);
        let source = fs::read_to_string(&path).unwrap();
        let mut record: Value = serde_json::from_str(source.split_once('\n').unwrap().1).unwrap();
        let driver = kind == "player";
        let actor = if driver {
            &mut record[kind]
        } else {
            &mut record[kind][0]
        };
        actor["abs_pos"] = json!([-61, y, -1]);
        actor["in_vehicle"] = json!(true);
        actor["controlling_vehicle"] = json!(driver);
        fs::write(path, format!("# version 30\n{record}")).unwrap();
    }
    let path = crt.dir.join("border/maps/-1.-1.-1/-3.-1.-1.map");
    let mut map: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let bike = &mut map[0]["vehicles"][0];
    bike["engine_on"] = json!(true);
    bike["velocity"] = json!(100);
    bike["cruise_on"] = json!(true);
    bike["cruise_velocity"] = json!(100);
    for (index, id) in [(1, 1), (6, 2)] {
        bike["parts"][index]["flags"] = json!(1);
        bike["parts"][index]["passenger_id"] = json!(id);
    }
    fs::write(path, map.to_string()).unwrap();
    let before = edge(&crt, "");
    assert_eq!(before["elapsed_moves"], 0);
    assert_eq!(
        before["bn_import"]["current_position"],
        json!([-61, -6, -1])
    );
    assert_eq!(before["boarded_vehicle"], 1);
    assert_eq!(before["passengers"], json!([1]));
    assert_eq!(before["vehicles"][0]["speed"], 1);
    assert_eq!(before["vehicles"][0]["engine_on"], true);
    assert_eq!(before["vehicles"][0]["cargo"], json!([ROCK_ID]));
    let bytes = fs::read(crt.dir.join(SAVE)).unwrap();
    assert_eq!(before, resume(&crt, ""));
    assert_eq!(bytes, fs::read(crt.dir.join(SAVE)).unwrap());
    let moved = resume(&crt, ".");
    assert_eq!(moved["bn_import"]["current_position"], json!([-60, -6, -1]));
    // Wave 45 `VEH_FUEL_LOAD_SCALING` (`#460`): holding speed 1 burns 250 J.
    assert_eq!(moved["vehicles"][0]["battery_j"], 249750);
    assert_eq!(moved["npcs"][0]["position"], json!({"x":60,"y":67}));
    let unloaded = resume(&crt, "5$e$b$t1.");
    assert!(unloaded["boarded_vehicle"].is_null());
    assert_eq!(unloaded["passengers"], json!([]));
    assert_eq!(unloaded["vehicles"][0]["cargo"], json!([]));
    assert_eq!(instance(&unloaded, ROCK_ID)["id"], "rock");
    assert_eq!(unloaded["inventory"]["rock"], 1);
    assert_eq!(unloaded, resume(&crt, ""));
}
