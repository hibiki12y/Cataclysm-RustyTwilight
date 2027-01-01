use super::*;
use crate::controls::{VehicleFeedback, VehicleInput};
use serde_json::json;
use std::fs;

/// An electric bicycle next to the survivor, hung on the grid connector of
/// the same submap.
fn plugged(name: &str) -> Session<'static> {
    bicycle(name, true)
}

fn bicycle(name: &str, cabled: bool) -> Session<'static> {
    let (data, _) = populated_catalog();
    let dir = std::env::temp_dir().join(format!("crt-grid-cable-{name}-{}", std::process::id()));
    let path = dir.join("test.sav");
    fs::create_dir_all(dir.join("maps/-1.-1.0")).unwrap();
    let survivor = json!({"turn":43200,"player":{
        "id":1,"name":"Explorer","abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,"int_max":8,
        "per_max":8,"stamina":8000
    }});
    fs::write(&path, format!("# version 30\n{survivor}")).unwrap();
    let part = |id: &str, item: &str, x: i32| json!({"id":id,"base":{"typeid":item},"mount_dx":x,"mount_dy":0});
    let mut bike = json!({"type":"bicycle_electric","posx":7,"posy":5,"faceDir":0,"parts":[
        part("xlframe_vertical_2","xlframe",0), part("saddle_pedal","saddle",0),
        part("foot_pedals","foot_crank",0), part("wheel_bicycle","wheel_bicycle",1),
        part("wheel_bicycle_rear","wheel_bicycle",-1), part("engine_electric_tiny","motor_tiny",0),
        part("small_storage_battery","small_storage_battery",0),
        {"id":"jumper_cable","base":{"typeid":"jumper_cable","charges":3,"active":true},
            "mount_dx":-1,"mount_dy":0,"flags":32,
            "target_first_x":-10,"target_first_y":-10,"target_first_z":0,
            "target_second_x":-10,"target_second_y":-10,"target_second_z":0}]});
    bike["parts"][6]["base"]["charges"] = json!(125);
    if !cabled {
        bike["parts"].as_array_mut().unwrap().pop();
    }
    let cells = json!([{"version":30,"coordinates":[-1,-1,0],"terrain":[["t_floor",144]],
        "furniture":[[2,2,"f_cable_connector"],[3,2,"f_battery"]],
        "active_furniture":[
            [2,2],["vehicle_connector",{"last_updated":43200,"connected_vehicles":[[-5,-7,0]]}],
            [3,2],["battery",{"last_updated":43200,"stored":100,"max_stored":10000}]],
        "vehicles":[bike]}]);
    fs::write(dir.join("maps/-1.-1.0/-1.-1.0.map"), cells.to_string()).unwrap();
    let om = json!({"layers":vec![json!([["field",32400]]);21]});
    fs::write(dir.join("o.-1.-1"), format!("# version 30\n{om}")).unwrap();
    let save = crt_core::BnSave::load_world(&path, data);
    fs::remove_dir_all(dir).unwrap();
    imported_campaign(save.unwrap(), Start::default())
}

fn resumed(s: &Session) -> Session<'static> {
    let (data, maps) = populated_catalog();
    let bytes = crate::checkpoint::encode(data, s).unwrap();
    crate::checkpoint::decode_with_maps(&bytes, data, maps).unwrap()
}

/// What: the cable menu lists a grid cable and takes it off. Why: the player
/// must see what feeds from the grid. How: the menu in both languages at both
/// sizes, then the choice, then a checkpoint of the client.
#[test]
fn a_grid_cable_is_shown_and_recovered() {
    let mut s = plugged("menu");
    assert_eq!(s.mission.world.grid_cables().len(), 1);
    s.replay("$=").unwrap();
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("회수 전력망  jumper cable", "Recover grid  jumper cable")),
            "{screen}"
        );
        assert!(
            screen.contains(lang.text("전력망 100/10000 kJ", "Grid 100/10000 kJ")),
            "{screen}"
        );
    });
    s.replay(".").unwrap();
    assert!(s.mission.world.grid_cables().is_empty());
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("#1 ↔ 전력망", "#1 ↔ grid")),
            "{screen}"
        );
    });
    assert!(resumed(&s).mission.world.grid_cables().is_empty());
}

/// What: a checkpoint loads after the car has driven off its cable. Why: the
/// drive reports the dropped spool although no vehicle cable exists. How:
/// board, start the motor, drive one step and save through the client.
#[test]
fn a_checkpoint_keeps_the_drop_of_a_grid_cable() {
    let mut s = plugged("drive");
    s.replay("$b$ew").unwrap();
    assert_eq!(s.mission.world.grid_cables().len(), 1);
    s.replay(".").unwrap();
    assert!(s.mission.world.grid_cables().is_empty());
    assert!(resumed(&s).mission.world.grid_cables().is_empty());
}

/// What: a report that names its own vehicle counts only where the import
/// placed a grid cable. Why: such a report was always refused before, and
/// earlier campaigns must go on refusing it. How: the same report with a
/// carried spool, after a recovered grid cable and in a campaign without one.
#[test]
fn a_report_of_a_grid_cable_needs_an_imported_one() {
    for cabled in [true, false] {
        let mut s = bicycle(if cabled { "report" } else { "forged" }, cabled);
        let item = if cabled {
            let item = s.mission.world.grid_cables()[0].item;
            s.replay("$=.").unwrap();
            item
        } else {
            let data = s.mission.world.map().catalog();
            let kind = data.item_kind("jumper_cable").unwrap();
            s.mission.world.give_starting_item(kind).unwrap()
        };
        let report = VehicleFeedback {
            id: 1,
            input: VehicleInput::Cables,
            moves: 500,
            moved: 0,
            collision: false,
            transferred: 0,
            produced: 1,
            cooler: None,
            cable: serde_json::from_value(json!({"other":1,"item":item})).unwrap(),
            tank: None,
            ignition: None,
            interrupted: false,
        };
        assert_eq!(report.valid_cable(&s.mission.world), cabled, "{cabled}");
    }
}
