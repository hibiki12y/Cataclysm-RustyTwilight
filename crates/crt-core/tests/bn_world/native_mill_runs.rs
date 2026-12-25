//! BN marks a running millstone or smoking rack with a fake item on its
//! square, and a cooking multicooker with variables. An import goes on with
//! each.
use super::*;

/// BN turns that had passed since the run began, of the six hours.
const DONE: i64 = 3 * 3600;

fn running() -> Files {
    let files = Files::new();
    // Clear the default zombie so advancing three hours tests the timers only.
    let mut player: Value = serde_json::from_str(
        std::fs::read_to_string(files.0.join("test.sav"))
            .unwrap()
            .lines()
            .nth(1)
            .unwrap(),
    )
    .unwrap();
    player["active_monsters"] = json!([]);
    files.write("test.sav", player);
    let mut top = map();
    top[0]["furniture"] = json!([
        [2, 2, "f_wind_mill_active"],
        [3, 2, "f_smoking_rack_active"]
    ]);
    let born = 123 - DONE;
    top[0]["items"] = json!([
        2, 2, [{"typeid":"wheat","charges":2,"bday":born},
               {"typeid":"fake_milling_item","active":true,"bday":born}],
        3, 2, [{"typeid":"meat","charges":2,"bday":born},
               {"typeid":"fake_smoke_plume","active":true,"bday":born}]
    ]);
    files.map(&top);
    files
}

fn square(w: &World<'_>, id: &str) -> Option<Point> {
    (40..90)
        .flat_map(|y| (40..90).map(move |x| Point { x, y }))
        .find(|&p| {
            w.map()
                .at(p)
                .and_then(|c| c.furniture)
                .is_some_and(|f| f.id == id)
        })
}

fn has(w: &World<'_>, at: Point, id: &str) -> bool {
    let kind = data().item_kind(id).unwrap();
    w.items_at(at).iter().any(|i| i.0 == kind)
}

/// Like `layered`, without weather so a naked survivor does not freeze over
/// the three-hour run.
fn warm(save: &BnSave) -> World<'static> {
    let mut w = save.build_nearby(data()).unwrap();
    w.import_bn_save(save).unwrap();
    w.enable_settlement(save.calendar()).unwrap();
    w.enable_lifecycle(81).unwrap();
    w.enable_senses(save.calendar()).unwrap();
    w.enable_layered_floors(None).unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    save.populate_nearby(&mut w).unwrap();
    w.populate_residents(None, 81).unwrap();
    w.finish_start_observation().unwrap();
    w
}

/// What: the runs end three hours after the import, the grain is flour and
/// the meat is smoked, also when the game is saved in between. Why: BN ends a
/// run six hours after its start. How: a BN-shaped square with the marker of
/// each device, three hours old.
#[test]
fn native_running_mill_and_rack_go_on() {
    let save = running().load().unwrap();
    let mut w = warm(&save);
    let mill = square(&w, "f_wind_mill_active").unwrap();
    let rack = square(&w, "f_smoking_rack_active").unwrap();
    assert!(!has(&w, mill, "fake_milling_item"));
    assert!(!has(&w, rack, "fake_smoke_plume"));
    w.advance_time(u32::try_from(DONE - 200).unwrap() * 100)
        .unwrap();
    assert!(square(&w, "f_wind_mill_active").is_some());

    let value = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let mut w = warm(&save);
    w.restore_snapshot(&serde_json::from_value(value).unwrap(), |_| unreachable!())
        .unwrap();
    w.advance_time(300 * 100).unwrap();
    assert_eq!(square(&w, "f_wind_mill"), Some(mill));
    assert_eq!(square(&w, "f_smoking_rack"), Some(rack));
    assert!(has(&w, mill, "flour") && !has(&w, mill, "wheat"));
    assert!(has(&w, rack, "meat_smoked") && !has(&w, rack, "meat"));

    // Negative age and closed-gate 0.209.0 saves with runs are rejected.
    let mut neg = serde_json::to_value(&save).unwrap();
    neg["nearby"]["runs"][0][1] = json!(-1);
    let tampered: BnSave = serde_json::from_value(neg).unwrap();
    assert!(tampered.validate().is_err());

    let mut old = serde_json::to_value(&save).unwrap();
    older::rewind(&mut old, "0.209.0");
    let gated: BnSave = serde_json::from_value(old.clone()).unwrap();
    assert!(gated.validate().is_err());
    old["nearby"]["runs"] = json!([]);
    let clean_old: BnSave = serde_json::from_value(old).unwrap();
    let w_old = warm(&clean_old);
    assert!(square(&w_old, "f_wind_mill_active").is_some());
    assert!(!serde_json::to_string(&w_old.snapshot().unwrap())
        .unwrap()
        .contains("mill_smoker"));
}

/// What: a multicooker that BN had started finishes at the BN time and gives
/// its dish, also after a save. Invalid vars are skipped so reload never fails.
/// Why: BN keeps the job in the variables of the furniture. How: a BN-shaped
/// square with half an hour of cooking left, saved, reloaded, then finished.
#[test]
fn native_running_multicooker_goes_on() {
    let files = Files::new();
    let mut top = map();
    top[0]["items"] = json!([]);
    // Place the cooker adjacent to the player at local (5, 5).
    top[0]["furniture"] = json!([[5, 4, "f_multicooker"]]);
    top[0]["furniture_vars"] = json!([[5, 4], {
        "ACTIVE": "true", "RECIPE": "meat_cooked", "RESULT": "meat_cooked",
        "STARTTIME": "23", "COOKTIME": "1900", "BATCHCOUNT": "2", "PAID_PER_MIN": "10"
    }]);
    files.map(&top);
    let save = files.load().unwrap();
    let w = warm(&save);
    let at = square(&w, "f_multicooker").unwrap();
    let job = w.cooker_job(at).unwrap();
    // BN turn 123: 100 turns have passed of the 1900.
    assert_eq!(job.finishes_at - w.elapsed_moves(), 1800 * 100);
    assert_eq!((job.result.as_str(), job.count), ("meat_cooked", 2));
    let value = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let mut next = warm(&save);
    next.restore_snapshot(
        &serde_json::from_value(value.clone()).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(next.snapshot().unwrap()).unwrap(),
        value
    );
    next.advance_time(1800 * 100).unwrap();
    let offer = next
        .work_offers(
            crt_core::work::Worker::Survivor,
            &crt_core::work::Target::Square(at),
        )
        .into_iter()
        .find(|o| o.job.id == "multicooker_take")
        .unwrap();
    next.start_work("multicooker_take", offer.order, 1000)
        .unwrap();
    let cooked = data().item_kind("meat_cooked").unwrap();
    let total: u32 = next
        .instances()
        .filter(|it| it.kind == cooked)
        .map(|it| u32::from(it.count))
        .sum();
    assert_eq!(total, 2);

    // Invalid variables are ignored instead of producing an unloadable save.
    for (key, bad) in [("RECIPE", ""), ("BATCHCOUNT", "NaN"), ("COOKTIME", "inf")] {
        let mut bad_top = map();
        bad_top[0]["items"] = json!([]);
        bad_top[0]["furniture"] = json!([[5, 4, "f_multicooker"]]);
        let mut vars = serde_json::Map::from_iter([
            ("ACTIVE".into(), json!("true")),
            ("RECIPE".into(), json!("meat_cooked")),
            ("RESULT".into(), json!("meat_cooked")),
            ("STARTTIME".into(), json!("23")),
            ("COOKTIME".into(), json!("1900")),
            ("BATCHCOUNT".into(), json!("2")),
        ]);
        vars.insert(key.into(), json!(bad));
        bad_top[0]["furniture_vars"] = json!([[5, 4], Value::Object(vars)]);
        let bad_files = Files::new();
        bad_files.map(&bad_top);
        let bad_save = bad_files.load().unwrap();
        let bad_w = warm(&bad_save);
        assert!(bad_w.cooker_job(at).is_none(), "{key}={bad}");
        assert!(bad_w.snapshot().is_ok(), "{key}={bad}");
    }
}
