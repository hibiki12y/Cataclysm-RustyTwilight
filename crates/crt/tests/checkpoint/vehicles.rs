//! Exercise actual campaign vehicles, parts, passengers and cargo across processes.
use super::*;

const BIKE: &str = "aeddvawssssssssssssss1aaa";

/// Match the displayed bicycle with the data available to a mechanic.
/// The model and reusable horn both retain the original BN mount order.
#[test]
fn part_queries_match_a_real_bicycle_and_spawn_group() {
    let crt = Sandbox::pinned("");
    for (mode, expected) in [
        ("--list-vehicles", 268), // +1 for cargo_ship (5e6f344c4e)
        ("--list-vehicle-parts", 827),
        ("--list-vehicle-groups", 79),
    ] {
        assert_eq!(crt.success(&[mode]).lines().count(), expected);
        crt.reject(&[mode, "--seed", "1"]);
        crt.reject(&[mode, "--survival"]);
    }
    let catalog = crt.replay(&["--vehicle-info", "bicycle_electric"]);
    let part = crt.replay(&["--vehicle-part-info", "horn_bicycle"]);
    let active = crt.replay(&["--campaign", "--replay", ""]);
    let bike = &active["vehicles"][0];
    assert_eq!(bike["prototype"], catalog["id"]);
    let parts = bike["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 17);
    for (i, mounted) in parts.iter().enumerate() {
        let template = &catalog["parts"][i];
        assert_eq!(mounted["offset"], template["offset"]);
        assert_eq!(mounted["part"], template["part"]);
    }
    assert_eq!(part["id"], parts[2]["part"]);
    assert_eq!(part["durability"], parts[2]["hp"]);
    assert!(part["flags"]
        .as_array()
        .unwrap()
        .contains(&json!("FOLDABLE")));
    assert_eq!(part["requirements"]["install"]["time"], "150 s");
    let group = crt.replay(&["--vehicle-group-info", "FUNERAL"]);
    assert_eq!(group["members"][0], json!({"vehicle":"car","weight":300}));
    for mode in [
        "--vehicle-info",
        "--vehicle-part-info",
        "--vehicle-group-info",
    ] {
        crt.reject(&[mode]);
        crt.reject(&[mode, "missing"]);
    }
}

/// Save on the last valley square, cross one road with both passengers
/// and a bandage pack, then reverse through the same gate and recover it.
#[test]
fn a_driver_a_follower_and_cargo_cross_and_return_together() {
    let crt = Sandbox::pinned("");
    let args = [
        "--campaign",
        "--seed",
        "4",
        "--strength",
        "20",
        "--dexterity",
        "20",
        "--melee",
        "10",
    ];
    let script = include_str!("../../data/road-trip.keys");
    let keys = script.lines().collect::<String>();
    let outbound = keys.strip_suffix('.').unwrap();
    let home = "5s5$e$b$t1.";
    let depart = crt.replay(&[&args[..], &["--replay", outbound, "--save", SAVE]].concat());
    assert_eq!(depart["active_zone"], "valley");
    assert_eq!(depart["boarded_vehicle"], 2);
    assert_eq!(depart["passengers"], json!([1]));
    assert_eq!(depart["vehicles"][1]["cargo"], json!([7]));
    let before = fs::read(crt.dir.join(SAVE)).unwrap();
    for key in ["_", "|", "\"", "~7", "$b", "$e", "$t1."] {
        crt.reject(&["--load", SAVE, "--replay", key, "--save", SAVE]);
    }
    assert_eq!(before, fs::read(crt.dir.join(SAVE)).unwrap());
    let arrived = crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    assert_eq!(arrived["active_zone"], "frontier/-1/0");
    assert_eq!(arrived["npcs"][0]["zone"], arrived["active_zone"]);
    assert_eq!(arrived["passengers"], json!([1]));
    assert_eq!(arrived["vehicle_report"]["moved"], 6);
    assert_eq!(arrived["vehicle_report"]["moves"], 600);
    assert_eq!(arrived["vehicles"][1]["cargo"], json!([7]));
    assert!(arrived["item_instances"]
        .as_array()
        .unwrap()
        .iter()
        .all(|item| item["instance"] != 7));
    assert_eq!(arrived, crt.replay(&["--load", SAVE, "--replay", ""]));
    let back = crt.replay(&["--load", SAVE, "--replay", home, "--save", SAVE]);
    assert_eq!(back["active_zone"], "valley");
    assert!(back["boarded_vehicle"].is_null());
    assert_eq!(back["passengers"], json!([]));
    assert_eq!(back["vehicles"][1]["cargo"], json!([]));
    assert_eq!(back["vehicles"][1]["speed"], 0);
    assert_eq!(back["npcs"][0]["duty"], "follow");
    assert_eq!(instance(&back, 7)["id"], "bandages");
    assert_eq!(instance(&back, 7)["count"], 3);
    assert_eq!(
        back,
        crt.replay(&[&args[..], &["--replay", &format!("{keys}{home}")]].concat())
    );
}

/// Reopen a bike with its horn on the ground halfway through choosing
/// the replacement. Installation spends 150 s and leaves the tool intact.
#[test]
fn horn_removal_and_installation_survive_a_saved_search() {
    let crt = Sandbox::pinned("");
    let start = crt.replay(&["--campaign", "--replay", BIKE]);
    let prefix = format!("{BIKE}$x3.$i1/horn_bi");
    let edit = crt.replay(&["--campaign", "--replay", &prefix, "--save", SAVE]);
    assert_eq!(edit["vehicle"]["part"], "horn_bi");
    assert_eq!(edit["vehicle"]["editing"], true);
    assert_eq!(edit["vehicles"][0]["parts"].as_array().unwrap().len(), 16);
    assert_eq!(edit, crt.replay(&["--load", SAVE, "--replay", ""]));
    let installed = crt.replay(&["--load", SAVE, "--replay", "cycle..", "--save", SAVE]);
    assert_eq!(installed["vehicle_report"]["moves"], 15_000);
    assert_eq!(
        installed["vehicles"][0]["parts"][16],
        start["vehicles"][0]["parts"][2]
    );
    assert_eq!(
        installed,
        crt.replay(&["--campaign", "--replay", &format!("{prefix}cycle..")])
    );
}

/// A submerged start prepares two other maps. Its surface needs a
/// vehicle population record even if no actual vehicle was generated.
#[test]
fn tower_before_first_move_has_no_unregistered_surface() {
    let crt = Sandbox::pinned("");
    let start = crt.replay(&[
        "--campaign",
        "--freeform",
        "--start-location",
        "water_tower",
        "--replay",
        "",
        "--save",
        SAVE,
    ]);
    assert_eq!(start["region"]["z"], -1);
    assert_eq!(
        start,
        crt.replay(&["--load", SAVE, "--replay", "", "--save", SAVE])
    );
    let surface = crt.replay(&["--load", SAVE, "--replay", "]", "--save", SAVE]);
    assert_eq!(surface["region"]["z"], 0);
    assert_eq!(surface, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Finish an older chair using two more work sessions. That world
/// retains its original supply numbers and has no vehicle menu.
#[test]
fn an_existing_job_finishes_without_adding_vehicles() {
    let crt = Sandbox::new("");
    fs::write(
        crt.dir.join(SAVE),
        include_bytes!("fixtures/chair-030.json"),
    )
    .unwrap();
    let start = crt.replay(&["--load", SAVE, "--replay", "", "--save", SAVE]);
    assert_eq!(start["current_build"]["worked"], 60_000);
    let done = crt.replay(&["--load", SAVE, "--replay", "|>|>|1", "--save", SAVE]);
    assert_eq!(done["homestead"]["furniture"], "f_chair");
    assert!(done.get("vehicles").is_none());
    crt.reject(&["--load", SAVE, "--replay", "|$", "--save", SAVE]);
    assert_eq!(done, crt.replay(&["--load", SAVE, "--replay", ""]));
}

fn refrigerated_truck(crt: &Sandbox, paired: bool) -> PathBuf {
    let root = crt.dir.join("cold");
    fs::create_dir_all(root.join("maps/-1.-1.0")).unwrap();
    let player = json!({"turn":3931200,"player":{"id":1,"name":"Kai","abs_pos":[-7,-7,0],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,
        "worn":[{"typeid":"backpack"}],"inv":[{"typeid":"apple","charges":1}]}});
    fs::write(root.join("test.sav"), format!("# version 30\n{player}")).unwrap();
    let mount = |id: &str, item: &str, x: i16| json!({"id":id,"base":{"typeid":item},"mount_dx":x,"mount_dy":0});
    let hold = |id: &str, item: &str, x: i16, on: bool| {
        let mut part = mount(id, item, x);
        part["items"] = json!([{"typeid":"apple","charges":1}]);
        part["enabled"] = json!(on);
        part
    };
    let mut cell = mount("small_storage_battery", "small_storage_battery", 0);
    cell["base"]["charges"] = json!(100);
    let mut map = json!([{"version":30,"coordinates":[-1,-1,0],"terrain":[["t_pavement",144]],
        "vehicles":[{"type":"food_truck","posx":5,"posy":6,"faceDir":0,"parts":[
            mount("xlframe_vertical_2","xlframe",0),cell,hold("minifridge","minifridge",0,true),
            mount("xlframe_vertical_2","xlframe",1),hold("minifreezer","minifreezer",1,false),
            mount("xlframe_vertical_2","xlframe",2),hold("basketsm_bike_rear","bike_basket",2,false)
        ]}]
    }]);
    if paired {
        map[0]["vehicles"][0]["parts"]
            .as_array_mut()
            .unwrap()
            .extend([
                mount("xlframe_vertical_2", "xlframe", 3),
                hold("minifridge", "minifridge", 3, false),
                mount("xlframe_vertical_2", "xlframe", 4),
                hold("minifreezer", "minifreezer", 4, true),
            ]);
    }
    fs::write(root.join("maps/-1.-1.0/-1.-1.0.map"), map.to_string()).unwrap();
    root
}

/// Import a truck with one enabled appliance. Save while selecting the
/// freezer, remove the BN source, and check the battery and each apple's rot.
#[test]
fn imported_refrigeration_resumes_with_the_selected_compartment() {
    let crt = Sandbox::new("");
    let root = refrigerated_truck(&crt, false);
    let select = crt.replay(&[
        "--import-bn-world",
        "cold/test.sav",
        "--seed",
        "42",
        "--replay",
        "$k$o1>>",
        "--save",
        SAVE,
    ]);
    assert_eq!(select["vehicle"]["hold"], 1);
    assert_eq!(select["vehicles"][0]["battery_j"], 99925);
    assert_eq!(select["vehicles"][0]["cooling_parts"], json!([2, 4]));
    fs::remove_dir_all(root).unwrap();
    assert_eq!(select, crt.replay(&["--load", SAVE, "--replay", ""]));
    let after = crt.replay(&["--load", SAVE, "--replay", ".~2$", "--save", SAVE]);
    let truck = &after["vehicles"][0];
    assert_eq!(truck["cargo"], json!([3, 4, 5, 2]));
    assert_eq!(truck["cargo_parts"], json!([2, 4, 6, 4]));
    assert_eq!(truck["battery_j"], 100_000 - 302 * 75);
    let holds = &truck["holds"];
    assert_eq!(holds[0]["temperature"]["storage"], "fridge");
    assert_eq!(holds[1]["temperature"]["storage"], "freezer");
    assert_eq!(holds[2]["temperature"]["storage"], "ambient");
    assert_eq!(holds[1]["food"]["4"]["age_seconds"], 0);
    assert!(
        holds[2]["food"]["5"]["age_seconds"].as_u64().unwrap()
            > holds[0]["food"]["3"]["age_seconds"].as_u64().unwrap()
    );
    assert_eq!(after, crt.replay(&["--load", SAVE, "--replay", ""]));
    let off = crt.replay(&["--load", SAVE, "--replay", "k$y"]);
    assert!(off["vehicles"][0].get("cooling_parts").is_none());
    assert_eq!(off["vehicles"][0]["battery_j"], 100_000 - 302 * 75 - 30);
}

/// BN stores mixed switches per vehicle part. Pause on the second fridge,
/// remove the source, and compare the two fridges and two freezers after
/// swapping which fridge is running for five minutes.
#[test]
fn imported_coolers_resume_on_the_selected_mount() {
    let crt = Sandbox::new("");
    let root = refrigerated_truck(&crt, true);
    let menu = crt.replay(&[
        "--import-bn-world",
        "cold/test.sav",
        "--seed",
        "42",
        "--replay",
        "$j3",
        "--save",
        SAVE,
    ]);
    assert_eq!(menu["elapsed_moves"], 0);
    assert_eq!(menu["vehicle"]["rows"], 4);
    assert_eq!(menu["vehicle"]["cooler"], 8);
    assert_eq!(menu["vehicles"][0]["cooling_parts"], json!([2, 10]));
    fs::remove_dir_all(root).unwrap();
    let on = crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    assert_eq!(on["vehicle_report"]["cooler"], 8);
    assert_eq!(on["vehicles"][0]["cooling_parts"], json!([2, 8, 10]));
    assert_eq!(on["vehicles"][0]["battery_j"], 100_000 - 105);
    assert_eq!(on, crt.replay(&["--load", SAVE, "--replay", ""]));
    let after = crt.replay(&["--load", SAVE, "--replay", "$j1.~2$j", "--save", SAVE]);
    let truck = &after["vehicles"][0];
    assert_eq!(truck["cooling_parts"], json!([8, 10]));
    assert_eq!(truck["battery_j"], 100_000 - 105 - 301 * 75);
    let holds = &truck["holds"];
    let age = |i: usize| {
        holds[i]["food"][(3 + i).to_string()]["age_seconds"]
            .as_u64()
            .unwrap()
    };
    assert_eq!(age(1), age(2));
    assert!(age(0) > age(3) && age(3) > 0);
    assert_eq!(age(4), 0);
    assert_eq!(after, crt.replay(&["--load", SAVE, "--replay", ""]));
}
