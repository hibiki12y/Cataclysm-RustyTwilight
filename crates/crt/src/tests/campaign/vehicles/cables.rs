//! Operate two imported electric bicycles through the vehicle console.
use super::*;

fn parked(rules: CampaignRules, y: i32, inventory: &[&str]) -> Session<'static> {
    let items = inventory
        .iter()
        .map(|id| json!({"typeid": id}))
        .collect::<Vec<_>>();
    let bike = |name: &str, row: i32, charge: u32| {
        json!({
            "type":"bicycle_electric","posx":5,"posy":row,"faceDir":0,"name":name,
            "parts":[
                {"id":"xlframe_vertical_2","mount_dx":0,"mount_dy":0,"base":{"typeid":"xlframe"}},
                {"id":"saddle_pedal","mount_dx":0,"mount_dy":0,"base":{"typeid":"saddle"}},
                {"id":"foot_pedals","mount_dx":0,"mount_dy":0,"base":{"typeid":"foot_crank"}},
                {"id":"wheel_bicycle","mount_dx":1,"mount_dy":0,"base":{"typeid":"wheel_bicycle"}},
                {"id":"wheel_bicycle_rear","mount_dx":-1,"mount_dy":0,"base":{"typeid":"wheel_bicycle"}},
                {"id":"wheel_mount_light_steerable","mount_dx":1,"mount_dy":0,"base":{"typeid":"wheel_mount_light"}},
                {"id":"engine_electric_tiny","mount_dx":0,"mount_dy":0,"base":{"typeid":"motor_tiny"}},
                {"id":"small_storage_battery","mount_dx":0,"mount_dy":0,
                 "base":{"typeid":"small_storage_battery","charges":charge}}
            ]
        })
    };
    parked_vehicles(
        rules,
        43_200,
        json!(items),
        json!([bike("North", 4, 250), bike("South", y, 30)]),
    )
}

const CABLES: &[&str] = &["jumper_cable", "jumper_cable_heavy"];

/// Keep the second row through a save and recover that cable from the
/// other vehicle. The canonical commands must reproduce both actions.
#[test]
fn vehicle_cables_ui_recovers_the_selected_item_from_either_end() {
    let mut run = parked(CampaignRules::VehicleCables, 6, CABLES);
    let mut replay = Session::new(run.mission.clone());
    run.key('$').unwrap();
    panel(
        &run,
        &[
            ("= 케이블", "= cables"),
            ("C 차량 → 전지", "C vehicle → cell"),
        ],
    );
    assert!(Language::En
        .actions(&run)
        .1
        .contains(&('=', "Power cables")));
    run.replay("=j").unwrap();
    let mut run = resume(&run);
    let menu = run.vehicle_info();
    assert_eq!(menu["rows"], 2);
    assert_eq!(menu["index"], 1);
    assert_eq!(menu["network_charge_j"], 250_000);
    assert_eq!(menu["cable_options"][1]["other"], 2);
    let cable = menu["cable_options"][1]["item"].as_u64().unwrap();
    assert!(run.key('*').is_err());
    assert_eq!(run.mission.world.elapsed_moves(), 0);
    panel(
        &run,
        &[
            ("전력망 250000 J", "Network 250000 J"),
            ("연결 #2", "Connect #2"),
            ("2/3", "2/3"),
            ("2/20", "2/20"),
            ("30 kJ   South", "30 kJ   South"),
        ],
    );
    run.key('.').unwrap();
    let mut run = resume(&run);
    assert_eq!(run.commands(), "$=2.");
    let report = crate::report(&run.mission);
    assert_eq!(report["vehicle_report"]["cable"]["item"], cable);
    assert_eq!(report["vehicle_cables"][0]["item"], cable);
    for v in report["vehicles"].as_array().unwrap() {
        assert_eq!(v["network_charge_j"], 280_000);
    }
    assert!(run.mission.world.instance(cable).is_none());
    panel(&run, &[("케이블 연결", "Cable connected")]);
    run.replay("$]=1").unwrap();
    let mut run = resume(&run);
    let menu = run.vehicle_info();
    assert_eq!(menu["rows"], 1);
    assert_eq!(menu["cable_options"][0]["disconnect"], true);
    assert_eq!(menu["cable_options"][0]["item"], cable);
    panel(
        &run,
        &[
            ("전력망 280000 J", "Network 280000 J"),
            ("회수 #1", "Recover #1"),
        ],
    );
    run.key('.').unwrap();
    let run = resume(&run);
    assert_eq!(run.commands(), "$=2.$]=1.");
    let world = &run.mission.world;
    assert!(world.vehicle_cables().is_empty());
    assert!(world.instance(cable).is_some());
    assert_eq!(world.vehicle_network_charge_j(2), Some(30_000));
    assert_eq!(run.mission.vehicle_report().unwrap().produced, 1);
    panel(&run, &[("케이블 회수", "Cable recovered")]);
    replay.replay(run.commands()).unwrap();
    assert_eq!(crate::report(&run.mission), crate::report(&replay.mission));
}

/// Only the heavy lead can reach the distant bike. An empty list must
/// remain inspectable and refuse confirmation without recording a turn.
#[test]
fn vehicle_cables_ui_filters_by_reach_and_leaves_empty_selection_free() {
    let mut run = parked(CampaignRules::VehicleCables, 10, CABLES);
    run.replay("$=").unwrap();
    let info = run.vehicle_info();
    assert_eq!(info["rows"], 1);
    assert_eq!(info["cable_options"][0]["cable"], "jumper_cable_heavy");
    assert_eq!(info["cable_options"][0]["distance"], 6);
    assert!(run.key('2').is_err());
    run.replay("g$").unwrap();
    assert!(run.commands().is_empty());
    let mut run = parked(CampaignRules::VehicleCables, 6, &["hd_tow_cable"]);
    run.replay("$=").unwrap();
    let mut run = resume(&run);
    assert_eq!(run.vehicle_info()["rows"], 0);
    assert!(run.key('*').is_err());
    assert!(run.key('.').is_err());
    check_empty_transfer(&run);
    panel(
        &run,
        &[(
            "두 차량을 범위 안에 세우세요.",
            "park both vehicles in range.",
        )],
    );
    run.key('$').unwrap();
    assert_eq!(run.mission.world.elapsed_moves(), 0);
    assert!(run.commands().is_empty());
}

/// A pre-cable campaign cannot open or restore a cable menu. Reject a
/// forged item id on a newer checkpoint without losing the genuine link.
#[test]
fn vehicle_cables_ui_rejects_mismatched_rules_and_feedback() {
    let (data, maps) = checkout();
    let invalid = |run: &Session| {
        let bytes = checkpoint::encode(data, run).unwrap();
        assert!(checkpoint::decode_with_maps(&bytes, data, maps).is_err());
    };
    let mut old = parked(CampaignRules::BookPractice, 6, CABLES);
    old.key('$').unwrap();
    assert!(old.key('=').is_err());
    let mut old = resume(&old);
    assert!(!Language::En
        .actions(&old)
        .1
        .iter()
        .any(|(key, _)| *key == '='));
    assert!(old.vehicle_info().get("network_charge_j").is_none());
    let report = crate::report(&old.mission);
    assert!(report.get("vehicle_cables").is_none());
    assert!(report["vehicles"][0].get("network_charge_j").is_none());
    old.vehicle.input = VehicleInput::Cables;
    invalid(&old);
    let mut run = parked(CampaignRules::VehicleCables, 6, CABLES);
    run.replay("$=1.").unwrap();
    let mut run = resume(&run);
    let forge = |run: &mut Session, item| {
        let campaign = run.mission.campaign.as_mut().unwrap();
        let report = campaign.vehicle_report.as_mut().unwrap();
        report.cable.as_mut().unwrap().item = item;
        invalid(run);
    };
    forge(&mut run, u64::MAX);
    run.replay("$=1.").unwrap();
    let mut run = resume(&run);
    let pack = run
        .mission
        .world
        .instances()
        .find(|i| run.mission.world.item_id(i.kind) == "backpack")
        .unwrap()
        .id;
    forge(&mut run, pack);
}

/// A powered departure sheds one cable at its original clip. Save before
/// and after driving to check the physical item and the drive report.
#[test]
fn vehicle_cables_ui_saves_the_dropped_cable_after_departure() {
    let mut run = parked(CampaignRules::VehicleCables, 6, CABLES);
    run.replay("$=1.$b$e").unwrap();
    let mut run = resume(&run);
    let world = &run.mission.world;
    let link = &world.vehicle_cables()[0];
    let item = link.item;
    let clip = world
        .vehicle(link.a)
        .unwrap()
        .position(link.mount_a)
        .unwrap();
    run.key('w').unwrap();
    let mut run = resume(&run);
    let world = &run.mission.world;
    let feedback = run.mission.vehicle_report().unwrap();
    assert_eq!(feedback.input, VehicleInput::Drive);
    assert_eq!(feedback.produced, 1);
    assert_eq!(feedback.moved, 1);
    assert!(world.vehicle_cables().is_empty());
    assert_eq!(world.instance(item).unwrap().position, Some(clip));
    panel(&run, &[("떨어진 케이블 1", "Cables dropped 1")]);
    let campaign = run.mission.campaign.as_mut().unwrap();
    campaign.vehicle_report.as_mut().unwrap().produced = 2;
    let (data, maps) = checkout();
    let bytes = checkpoint::encode(data, &run).unwrap();
    assert!(checkpoint::decode_with_maps(&bytes, data, maps).is_err());
}

/// The same tab offers the BN tow cable in a new campaign. Attach it, read
/// the row and the report in both languages, save, replay and take it off.
#[test]
fn vehicle_cables_ui_attaches_and_recovers_a_tow_line() {
    let mut run = parked(CampaignRules::default(), 6, &["hd_tow_cable"]);
    let mut replay = Session::new(run.mission.clone());
    run.replay("$=").unwrap();
    assert_eq!(run.vehicle_info()["rows"], 1);
    assert_eq!(run.vehicle_info()["cable_options"][0]["tow"], true);
    panel(&run, &[("견인 #2", "Tow #2")]);
    run.key('.').unwrap();
    let mut run = resume(&run);
    assert_eq!(run.commands(), "$=1.");
    assert_eq!(run.mission.world.vehicle_tows().len(), 1);
    assert_eq!(run.mission.vehicle_report().unwrap().moves, 30);
    panel(&run, &[("견인줄 연결", "Tow line attached")]);
    run.replay("$=").unwrap();
    panel(&run, &[("견인 해제 #2", "Untow #2")]);
    run.key('.').unwrap();
    let run = resume(&run);
    assert!(run.mission.world.vehicle_tows().is_empty());
    assert_eq!(run.mission.vehicle_report().unwrap().moves, 500);
    panel(&run, &[("견인줄 회수", "Tow line recovered")]);
    replay.replay(run.commands()).unwrap();
    assert_eq!(crate::report(&run.mission), crate::report(&replay.mission));
}

/// A tow line that damage breaks after the report of its attachment must not
/// make the game unloadable.
#[test]
fn vehicle_cables_ui_loads_after_the_reported_tow_line_breaks() {
    let mut run = parked(CampaignRules::default(), 6, &["hd_tow_cable"]);
    run.replay("$=1.").unwrap();
    let world = &mut run.mission.world;
    let part = world
        .vehicle(2)
        .unwrap()
        .parts
        .iter()
        .position(|p| p.part == "hd_tow_cable")
        .unwrap();
    world
        .damage_vehicle_part(2, part, crt_core::DamageType::Bash, 200)
        .unwrap();
    assert!(world.vehicle_tows().is_empty());
    resume(&run);
}

/// A power cable and a tow line can join the same two vehicles. Taking the
/// line off, here without room for it, must leave a game that loads.
#[test]
fn vehicle_cables_ui_loads_after_untowing_beside_a_power_cable() {
    let mut run = parked(
        CampaignRules::default(),
        6,
        &["jumper_cable", "hd_tow_cable"],
    );
    run.replay("$=1.").unwrap();
    run.replay("$=2.").unwrap();
    assert_eq!(run.mission.world.vehicle_tows().len(), 1);
    assert_eq!(run.mission.world.vehicle_cables().len(), 1);
    run.replay("$=2.").unwrap();
    assert!(run.mission.world.vehicle_tows().is_empty());
    let run = resume(&run);
    panel(&run, &[("견인줄 회수", "Tow line recovered")]);
}

/// A tied tower sheds its own power cables and those of the vehicle behind it
/// in one drive, so its report may hold as many cables as there are vehicles.
/// The core test with three vehicles makes such a drive; here the console only
/// has to load it, and still refuse a count that no drive can give.
#[test]
fn vehicle_cables_ui_loads_a_tied_tower_that_dropped_more_cables() {
    let mut run = parked(
        CampaignRules::default(),
        6,
        &["jumper_cable", "hd_tow_cable"],
    );
    run.replay("$=1.").unwrap();
    run.replay("$=2.").unwrap();
    run.replay("$b$ew").unwrap();
    assert_eq!(run.mission.vehicle_report().unwrap().produced, 1);
    assert_eq!(run.mission.world.vehicle_tows().len(), 1);
    let (data, maps) = checkout();
    for (produced, loads) in [(2, true), (3, false)] {
        let campaign = run.mission.campaign.as_mut().unwrap();
        campaign.vehicle_report.as_mut().unwrap().produced = produced;
        let bytes = checkpoint::encode(data, &run).unwrap();
        let loaded = checkpoint::decode_with_maps(&bytes, data, maps);
        assert_eq!(loaded.is_ok(), loads, "{produced}");
    }
}
