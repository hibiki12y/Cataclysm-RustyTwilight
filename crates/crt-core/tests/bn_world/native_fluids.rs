//! BN keeps the liquids of a fluid grid and the pipes of a grid on its
//! overmaps. An import carries both on.
use super::*;

const WEST: Point = Point { x: 26, y: 62 };
const HERE: Point = Point { x: 62, y: 62 };
/// The absolute tiles of the two tanks.
const WEST_TILE: (i32, i32, i32) = (-2, -1, 0);
const HERE_TILE: (i32, i32, i32) = (-1, -1, 0);

/// Two connected tiles with one 300 L tank each and the given record.
fn grid_files(liquids: Value) -> Files {
    let files = powered_column(false);
    let mut top = map();
    top[0]["items"] = json!([]);
    top[0]["furniture"] = json!([[2, 2, "f_standing_tank_plumbed"], [3, 2, "f_sink"]]);
    files.map(&top);
    let west = json!([{"version":30,"coordinates":[-3,-1,0],"terrain":[["t_floor",144]],
        "furniture":[[2,2,"f_standing_tank_plumbed"]]}]);
    fs::write(files.0.join("maps/-1.-1.0/-2.-1.0.map"), west.to_string()).unwrap();
    edit_native(&files, "o.-1.-1", |o| {
        o["fluid_grid_connections"] =
            json!([[[178, 179, 0], [1, 0, 0]], [[179, 179, 0], [-1, 0, 0]]]);
        o["fluid_grid_storage"] = json!([
            {"pos": [178, 179, 0], "capacity_ml": 600000, "liquids": liquids}
        ]);
    });
    files
}

fn measured() -> Value {
    json!([["water", 7000], ["water_clean", 2000], ["gasoline", 500]])
}

fn stored(w: &World<'_>, tile: (i32, i32, i32)) -> Vec<(String, u64)> {
    w.fluid_storage_stats_at(tile)
        .stored_by_type
        .into_iter()
        .collect()
}

fn amounts(rows: &[(&str, u64)]) -> Vec<(String, u64)> {
    rows.iter().map(|&(id, ml)| (id.to_owned(), ml)).collect()
}

/// What: each liquid and millilitre of the record, mixed liquids too, and
/// the same store from both tiles. Why: BN shares one store in a grid. How:
/// import a two-tile grid, read both tiles, then drain from one of them.
#[test]
fn native_fluid_grid_is_one_store_for_its_tiles() {
    let save = grid_files(measured()).load().unwrap();
    let mut w = layered(&save);
    assert_eq!(w.fluid_omt_of(HERE), HERE_TILE);
    assert_eq!(w.fluid_omt_of(WEST), WEST_TILE);
    let all = amounts(&[("gasoline", 500), ("water", 7000), ("water_clean", 2000)]);
    assert_eq!(stored(&w, WEST_TILE), all);
    assert_eq!(stored(&w, HERE_TILE), all);
    assert_eq!(w.fluid_storage_stats_at(HERE_TILE).capacity_ml, 600_000);
    assert_eq!(
        w.fluid_drain_liquid_charges(HERE_TILE, "water", 12)
            .unwrap(),
        12
    );
    assert_eq!(
        stored(&w, WEST_TILE),
        amounts(&[("gasoline", 500), ("water", 4000), ("water_clean", 2000)])
    );
}

/// What: a changed grid survives a CRT save. Why: the imported records must
/// not come back after the player used them. How: drain, snapshot, restore
/// into a fresh import and compare the stores and the bytes.
#[test]
fn native_fluid_grid_resumes_after_use() {
    let save = grid_files(measured()).load().unwrap();
    let mut w = layered(&save);
    w.fluid_drain_liquid_charges(WEST_TILE, "gasoline", 500)
        .unwrap();
    let value = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let mut next = layered(&save);
    next.restore_snapshot(
        &serde_json::from_value(value.clone()).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!(stored(&next, HERE_TILE), stored(&w, HERE_TILE));
    assert_eq!(
        serde_json::to_value(next.snapshot().unwrap()).unwrap(),
        value
    );
    let resumed: BnSave = serde_json::from_value(serde_json::to_value(&save).unwrap()).unwrap();
    assert_eq!(
        stored(&layered(&resumed), HERE_TILE),
        stored(&layered(&save), HERE_TILE)
    );
}

/// What: a record above the capacity is cut as BN cuts it, water first. Why:
/// BN reduces the store when it builds the grid. How: 900 L of diesel and
/// some water in 600 L of tanks, with the order measured in BN.
#[test]
fn native_fluid_record_above_capacity_is_cut_as_bn_does() {
    let liquids = json!([
        ["water", 10000],
        ["water_clean", 2000],
        ["diesel", 900000],
        ["gasoline", 100500]
    ]);
    let save = grid_files(liquids).load().unwrap();
    let w = layered(&save);
    assert_eq!(
        stored(&w, HERE_TILE),
        amounts(&[("diesel", 499_500), ("gasoline", 100_500)])
    );
}

/// What: records that BN cannot write are refused. Why: a wrong save must
/// not become a grid. How: a negative capacity, a fraction of a millilitre,
/// a tile outside the overmap and two records of one tile.
#[test]
fn native_fluid_records_that_bn_cannot_write_are_refused() {
    let record = |pos: Value, capacity: Value, ml: Value| {
        json!({"pos": pos,
        "capacity_ml": capacity, "liquids": [["water", ml]]})
    };
    let good = record(json!([178, 179, 0]), json!(0), json!(1));
    for rows in [
        json!([record(json!([178, 179, 0]), json!(-1), json!(1))]),
        json!([record(json!([178, 179, 0]), json!(0), json!(1.5))]),
        json!([record(json!([180, 179, 0]), json!(0), json!(1))]),
        json!([good.clone(), good]),
    ] {
        let files = grid_files(measured());
        edit_native(&files, "o.-1.-1", |o| o["fluid_grid_storage"] = rows);
        assert!(files.load().is_err());
    }
}

/// What: a pipe that leaves the imported map is cut and the liquid stays.
/// Why: CRT cannot count tanks that it did not read. How: the record stands on
/// a tile outside the map that a pipe joins to the western tank.
#[test]
fn native_fluid_pipe_beyond_the_map_keeps_its_liquid_inside() {
    let files = grid_files(measured());
    edit_native(&files, "o.-1.-1", |o| {
        o["fluid_grid_connections"] = json!([
            [[177, 179, 0], [1, 0, 0]],
            [[178, 179, 0], [-1, 0, 0], [1, 0, 0]],
            [[179, 179, 0], [-1, 0, 0]]
        ]);
        o["fluid_grid_storage"][0]["pos"] = json!([177, 179, 0]);
    });
    let save = files.load().unwrap();
    assert!(save
        .warnings()
        .iter()
        .any(|text| text.contains("Fluid pipes outside")));
    let w = layered(&save);
    assert_eq!(stored(&w, HERE_TILE).len(), 3);
    assert_eq!(w.fluid_grid_at(HERE_TILE).len(), 2);
}

/// What: an import of an older release has no grids and the same bytes, and
/// cannot carry them. Why: released saves must replay unchanged. How: give the
/// import the marks of 0.209.0.
#[test]
fn older_campaign_has_no_fluid_grid() {
    let save = grid_files(measured()).load().unwrap();
    let mut raw = serde_json::to_value(&save).unwrap();
    older::rewind(&mut raw, "0.209.0");
    let tampered: BnSave = serde_json::from_value(raw.clone()).unwrap();
    assert!(tampered.validate().is_err());
    raw.as_object_mut().unwrap().remove("fluids");
    let old: BnSave = serde_json::from_value(raw).unwrap();
    let w = layered(&old);
    assert!(stored(&w, HERE_TILE).is_empty());
    assert!(!serde_json::to_string(&w.snapshot().unwrap())
        .unwrap()
        .contains("fluid_networks"));
}

/// What: the liquid that BN had assigned to a tank and to a sink is there
/// after the import and after a CRT save. Why: BN keeps it in the furniture
/// variables, and without it the player would have to plumb them again. How:
/// write the variables into the map of a BN-shaped save.
#[test]
fn native_fluid_names_of_tanks_and_fixtures_are_kept() {
    let files = grid_files(measured());
    let mut top = map();
    top[0]["items"] = json!([]);
    top[0]["furniture"] = json!([[2, 2, "f_standing_tank_plumbed"], [3, 2, "f_sink"]]);
    top[0]["furniture_vars"] = json!([
        [2, 2], {"fluid_grid_assigned_liquid": "water_clean"},
        [3, 2], {"fluid_grid_assigned_liquid": "water"}
    ]);
    files.map(&top);
    let save = files.load().unwrap();
    let w = layered(&save);
    let find = |id: &str| {
        (40..90)
            .flat_map(|y| (40..90).map(move |x| Point { x, y }))
            .find(|&p| {
                w.map()
                    .at(p)
                    .and_then(|c| c.furniture)
                    .is_some_and(|f| f.id == id)
            })
            .unwrap()
    };
    let (tank, sink) = (find("f_standing_tank_plumbed"), find("f_sink"));
    assert_eq!(w.fluid_assigned_tank_liquid(tank), Some("water_clean"));
    assert_eq!(w.fixture_assigned_liquid(sink), Some("water"));
    let value = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let mut next = layered(&save);
    next.restore_snapshot(
        &serde_json::from_value(value.clone()).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(next.snapshot().unwrap()).unwrap(),
        value
    );
    assert_eq!(next.fluid_assigned_tank_liquid(tank), Some("water_clean"));

    // Closed gate: an older import keeps neither the tank nor fixture name.
    let mut raw = serde_json::to_value(&save).unwrap();
    older::rewind(&mut raw, "0.209.0");
    raw.as_object_mut().unwrap().remove("fluids");
    let old: BnSave = serde_json::from_value(raw).unwrap();
    let old_world = layered(&old);
    assert_eq!(old_world.fluid_assigned_tank_liquid(tank), None);
    assert_eq!(old_world.fixture_assigned_liquid(sink), None);
}
