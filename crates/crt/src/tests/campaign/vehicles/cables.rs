//! Operate two imported electric bicycles through the vehicle console.
use super::*;
use crate::{compat, mission::CampaignRules};
use crt_core::BnSave;
use serde_json::json;
use std::{
    fs,
    sync::atomic::{AtomicUsize, Ordering},
};

fn parked(rules: CampaignRules, y: i32, inventory: &[&str]) -> Session<'static> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let (data, maps) = checkout();
    let root = std::env::temp_dir().join(format!(
        "crt-parked-bikes-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&root).unwrap();
    fs::create_dir_all(root.join("maps/-1.-1.0")).unwrap();
    let items = inventory
        .iter()
        .map(|id| json!({"typeid": id}))
        .collect::<Vec<_>>();
    let character = json!({"turn":43200,"player":{
        "id":1,"name":"Kai","abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,"int_max":8,
        "per_max":8,"stamina":8000,"worn":[{"typeid":"backpack"}],"inv":items
    }});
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
    let map = json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_pavement",144]],"vehicles":[bike("North",4,250),bike("South",y,30)]}]);
    let path = root.join("test.sav");
    fs::write(&path, format!("# version 30\n{character}")).unwrap();
    fs::write(root.join("maps/-1.-1.0/-1.-1.0.map"), map.to_string()).unwrap();
    let save = BnSave::load_world(&path, data).unwrap();
    fs::remove_dir_all(root).unwrap();
    let mut game = Start {
        campaign: true,
        seed: Some(42),
        campaign_rules: rules,
        bn_import: Some(&save),
        ..Default::default()
    }
    .build(data, Some(maps))
    .unwrap();
    let setup = compat::Options::default()
        .setup(data, None, Some(save))
        .unwrap();
    compat::activate(&mut game, data, setup, &[]).unwrap();
    Session::new(game)
}

fn panel(run: &Session, labels: &[(&str, &str)]) {
    for (cols, rows) in [(56, 21), (80, 24)] {
        for language in [Language::Ko, Language::En] {
            let frame = View {
                language,
                color: false,
            }
            .frame(run, cols, rows);
            assert!(frame.lines().count() <= usize::from(rows), "{frame}");
            assert!(
                frame.lines().all(|line| line.width() <= usize::from(cols)),
                "{frame}"
            );
            for (ko, en) in labels {
                assert!(frame.contains(language.text(ko, en)), "{frame}");
            }
        }
    }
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
