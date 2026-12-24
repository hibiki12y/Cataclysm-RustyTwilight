//! BN has no world-wide limits. These worlds are larger than the old caps of
//! an import; a few are larger than the new ones and must be refused.
use super::*;
use crt_core::{ImportLimit, Item, LimitExceeded};

fn try_start(save: &BnSave) -> anyhow::Result<World<'static>> {
    let mut w = save.build_nearby(data())?;
    w.import_bn_save(save)?;
    w.enable_vehicles(data().vehicle_catalog()?, save.calendar())?;
    save.populate_nearby(&mut w)?;
    Ok(w)
}

/// Save, restore into a second import of the same files and compare.
fn reload(save: &BnSave, w: &World<'_>) -> World<'static> {
    let snapshot = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let mut other = try_start(save).unwrap();
    other
        .restore_snapshot(
            &serde_json::from_value(snapshot.clone()).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(
        serde_json::to_value(other.snapshot().unwrap()).unwrap(),
        snapshot
    );
    other
}

fn limit(error: anyhow::Error) -> ImportLimit {
    error
        .downcast_ref::<LimitExceeded>()
        .unwrap_or_else(|| panic!("{error:#}"))
        .limit
}

fn at(x: u16, y: u16) -> Point {
    Point {
        x: 60 + x,
        y: 60 + y,
    }
}

fn floor(sx: i32, sy: i32) -> Value {
    json!({"version":30,"coordinates":[sx,sy,0],"terrain":[["t_floor",144]]})
}

/// The four submaps of the start tile, all floor, without the usual contents.
fn bare() -> Value {
    json!([floor(-1, -1), floor(-2, -1), floor(-1, -2), floor(-2, -2)])
}

/// Ground rows of the start submap, on an otherwise bare floor.
fn ground(rows: Value) -> Files {
    let files = Files::new();
    let mut map = bare();
    map[0]["items"] = rows;
    files.map(&map);
    files
}

fn kind(id: &str) -> Item {
    data().item_kind(id).unwrap()
}

fn pile(w: &World<'_>, p: Point, id: &str) -> u32 {
    w.items_at(p)
        .iter()
        .find(|(item, _)| *item == kind(id))
        .map_or(0, |&(_, n)| n)
}

fn held(w: &World<'_>, id: &str) -> u32 {
    w.count(kind(id))
}

/// Write the omt files that hold a row of floor submaps from west to east.
fn row(files: &Files, from: i32, to: i32, edit: impl Fn(i32, &mut Value)) {
    for omt in from.div_euclid(2)..=to.div_euclid(2) {
        let chunks = (omt * 2..omt * 2 + 2)
            .map(|sx| {
                let mut chunk = floor(sx, -1);
                edit(sx, &mut chunk);
                chunk
            })
            .collect::<Vec<_>>();
        let dir = files.0.join(format!("maps/{}.-1.0", omt.div_euclid(32)));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(format!("{omt}.-1.0.map")),
            Value::from(chunks).to_string(),
        )
        .unwrap();
    }
}

/// What: 20,000 ground items load and survive a reload. Why: the old cap was
/// 16,384. How: five squares of 4000 hammers, BN's own limit of one tile.
#[test]
fn imports_more_than_16384_ground_items() {
    let hammers = vec![json!({"typeid":"hammer"}); 4000];
    let rows = (0..5).flat_map(|x| [json!(x), json!(0), json!(hammers)]);
    let files = ground(Value::from(rows.collect::<Vec<_>>()));
    let save = files.load().unwrap();
    let w = try_start(&save).unwrap();
    for x in 0..5 {
        assert_eq!(pile(&w, at(x, 0), "hammer"), 4000);
    }
    let again = reload(&save, &w);
    assert_eq!(pile(&again, at(4, 0), "hammer"), 4000);
}

/// What: a survivor with 5000 items. Why: the old cap was 4096. How: hammers
/// in the BN inventory; what the body cannot hold falls on the start square.
#[test]
fn imports_more_than_4096_carried_items() {
    let files = ground(json!([]));
    edit_native(&files, "test.sav", |s| {
        s["player"]["inv"] = json!(vec![json!({"typeid":"hammer"}); 5000]);
    });
    let save = files.load().unwrap();
    let w = try_start(&save).unwrap();
    assert_eq!(held(&w, "hammer") + pile(&w, w.player(), "hammer"), 5000);
    reload(&save, &w);
}

/// What: 300 vehicles and 300 residents. Why: both were capped at 256. How:
/// one frame and one NPC on 300 squares each, across the start tile.
#[test]
fn imports_more_than_256_vehicles_and_residents() {
    let files = Files::new();
    let mut map = bare();
    for n in 0..300u16 {
        // Not the start submap, where the player stands.
        let chunk = &mut map[usize::from(1 + n / 100)];
        if chunk.get("vehicles").is_none() {
            chunk["vehicles"] = json!([]);
        }
        let (x, y) = (n % 100 % 12, n % 100 / 12);
        chunk["vehicles"].as_array_mut().unwrap().push(json!(
            {"type":"bicycle","posx":x,"posy":y,"faceDir":0,"parts":[
                {"id":"xlframe_vertical_2","base":{"typeid":"xlframe"},"mount_dx":0,"mount_dy":0}]}
        ));
    }
    files.map(&map);
    edit_native(&files, "test.sav", |s| s["active_monsters"] = json!([]));
    edit_native(&files, "o.-1.-1", |o| {
        let one = o["npcs"][0].clone();
        let many = (0..300).map(|n| {
            let mut npc = one.clone();
            npc["id"] = json!(2 + n);
            // East of the start tile, so no vehicle stands there.
            npc["abs_pos"] = json!([n % 48, -12 + n / 48, 0]);
            npc
        });
        o["npcs"] = many.collect::<Vec<_>>().into();
    });
    row(&files, 0, 3, |_, _| {});
    let save = files.load().unwrap();
    let w = try_start(&save).unwrap();
    assert_eq!(save.world_info().unwrap()["vehicles"], 300);
    assert!(w.vehicle(300).is_some() && w.npc(300).is_some());
    let again = reload(&save, &w);
    assert!(again.vehicle(300).is_some() && again.npc(300).is_some());
}

/// What: 4200 monsters. Why: the old cap was 4096. How: one zombie on every
/// square of thirty submaps of the start area.
#[test]
fn imports_more_than_4096_monsters() {
    let files = Files::new();
    let mut monsters = Vec::new();
    for omt_x in -3..=1 {
        for omt_y in -2..=-1 {
            let mut chunks = Vec::new();
            for sx in omt_x * 2..omt_x * 2 + 2 {
                // Only rows -3 to -1 of the second tile hold creatures.
                for sy in (omt_y * 2..omt_y * 2 + 2).filter(|&sy| sy >= -3) {
                    chunks.push(floor(sx, sy));
                }
            }
            let segment = if omt_x < 0 { -1 } else { 0 };
            let dir = files.0.join(format!("maps/{segment}.-1.0"));
            fs::create_dir_all(&dir).unwrap();
            fs::write(
                dir.join(format!("{omt_x}.{omt_y}.0.map")),
                Value::from(chunks).to_string(),
            )
            .unwrap();
        }
    }
    for y in -36..0 {
        for x in -72..48 {
            if (x, y) != (-7, -7) && (x, y) != (-8, -7) && monsters.len() < 4200 {
                monsters.push(json!({"typeid":"mon_zombie","pos_abs":[x,y,0],"hp":41}));
            }
        }
    }
    edit_native(&files, "test.sav", |s| {
        s["active_monsters"] = monsters.clone().into();
    });
    let save = files.load().unwrap();
    let w = try_start(&save).unwrap();
    assert_eq!(w.monsters().len(), 4200);
    assert_eq!(reload(&save, &w).monsters().len(), 4200);
}

/// What: 66 connected areas. Why: the old cap was 64. How: a one-submap
/// corridor of floor eastwards, with a hammer in the last area.
#[test]
fn imports_more_than_64_connected_areas() {
    let files = Files::new();
    row(&files, -6, 653, |sx, chunk| {
        if sx == 653 {
            chunk["items"] = json!([0, 0, [{"typeid":"hammer"}]]);
        }
    });
    let save = files.load().unwrap();
    let w = try_start(&save).unwrap();
    assert_eq!(w.visited_zones().count(), 66);
    assert!(!save
        .warnings()
        .iter()
        .any(|s| s.contains("connected BN areas")));
    let again = reload(&save, &w);
    assert_eq!(again.visited_zones().count(), 66);
    assert!(serde_json::to_string(&again.snapshot().unwrap())
        .unwrap()
        .contains("hammer"));
}

/// What: the 257th area is left out with a warning. Why: 256 is the new cap.
/// How: the same corridor, one area longer.
#[test]
#[ignore = "extended: 1285 map files and 256 areas"]
fn imports_at_most_256_areas() {
    let files = Files::new();
    row(&files, -6, 2563, |_, _| {});
    let save = files.load().unwrap();
    assert_eq!(try_start(&save).unwrap().visited_zones().count(), 256);
    assert!(warned(
        &save,
        "Only the first 256 connected BN areas were imported."
    ));
}

fn charged(id: &str, charges: i64) -> Value {
    json!({"typeid":id,"charges":charges})
}

/// What: a kind passes 65,535 packs. Why: the total was 16 bits. How: two
/// squares of 600,000 antibiotics, 15 to a pack, are 40,000 packs each.
#[test]
fn keeps_more_than_65535_packs_of_one_kind() {
    let stack = json!([charged("antibiotics", 600_000)]);
    let files = ground(json!([0, 0, stack, 1, 0, stack]));
    let save = files.load().unwrap();
    let w = try_start(&save).unwrap();
    assert_eq!(pile(&w, at(0, 0), "antibiotics"), 40_000);
    assert_eq!(pile(&w, at(1, 0), "antibiotics"), 40_000);
    reload(&save, &w);

    // An older campaign keeps its limit, also with this import.
    let mut old = serde_json::to_value(&save).unwrap();
    rewind(&mut old, "0.209.0");
    let old: BnSave = serde_json::from_value(old).unwrap();
    let error = format!("{:#}", try_start(&old).unwrap_err());
    assert!(error.contains("too many"), "{error}");
}

/// What: one large stack splits into whole packs and one rest. Why: the
/// square held at most 65,535 candidates. How: 1,000,000 charges.
#[test]
fn splits_a_huge_stack_into_packs() {
    let files = ground(json!([0, 0, [charged("antibiotics", 1_000_000)]]));
    let save = files.load().unwrap();
    let w = try_start(&save).unwrap();
    assert_eq!(pile(&w, at(0, 0), "antibiotics"), 66_667);
    let last = w.instances().map(|it| it.id).max().unwrap();
    assert_eq!(w.pack_charges(last), Some(10));
}

/// What: 70,000 bandage uses stay two batches that both keep the label. Why:
/// a batch counts 16 bits, and each batch needs its own state. How: import,
/// reload and compare the label; a large text is kept for two copies only.
#[test]
fn splits_bandages_into_batches_that_keep_their_variables() {
    let label = "x".repeat(900_000);
    let files = ground(json!([0, 0, [
        {"typeid":"bandages","charges":70_000,"item_vars":{"note":label}}
    ]]));
    let save = files.load().unwrap();
    let w = try_start(&save).unwrap();
    assert_eq!(pile(&w, at(0, 0), "bandages"), 70_000);
    let batches = w
        .instances()
        .map(|it| (it.id, it.count))
        .collect::<Vec<_>>();
    assert_eq!(
        batches.iter().map(|b| b.1).collect::<Vec<_>>(),
        [u16::MAX, 4465]
    );
    let again = reload(&save, &w);
    for (id, _) in batches {
        let state = again.item_state(id).expect("kept state");
        assert_eq!(state.vars["note"].len(), 900_000);
    }
}

fn warned(save: &BnSave, text: &str) -> bool {
    save.warnings().contains(text)
}

/// What: where 100,000 charges of gasoline go. Why: BN keeps them as one
/// record, CRT packs them. How: a bathtub keeps 400 loose packs of 250, the
/// floor gets 10 jerrycans, and a named drum keeps 65,535 and warns.
#[test]
fn places_a_large_load_of_liquid() {
    let gas = json!([charged("gasoline", 100_000)]);
    let drum = json!([{"typeid":"55gal_drum","contents":{"items":[charged("gasoline", 100_000)]}}]);
    let files = ground(json!([0, 0, gas, 1, 0, gas, 2, 0, drum]));
    let mut map: Value =
        serde_json::from_str(&fs::read_to_string(files.0.join(MAP)).unwrap()).unwrap();
    map[0]["furniture"] = json!([[0, 0, "f_bathtub"]]);
    files.map(&map);
    let save = files.load().unwrap();
    let w = try_start(&save).unwrap();
    assert_eq!(pile(&w, at(0, 0), "gasoline"), 400);
    assert_eq!(pile(&w, at(1, 0), "jerrycan"), 10);
    let held = |p| {
        w.instances()
            .filter(|it| it.position == Some(p))
            .filter_map(|it| w.contents(it.id))
            .map(|s| u32::from(s.charges))
            .collect::<Vec<_>>()
    };
    assert_eq!(held(at(1, 0)), [10_000; 10]);
    assert_eq!(held(at(2, 0)), [65_535]);
    assert!(warned(
        &save,
        "Liquid beyond 65535 charges in one vessel was omitted."
    ));
    reload(&save, &w);
}

fn tank(charges: u32) -> Files {
    let files = Files::new();
    let mut map = bare();
    map[0]["vehicles"] = json!([{"type":"bicycle","faceDir":0,"posx":6,"posy":5,"parts":[
        {"id":"frame_vertical","mount_dx":0,"mount_dy":0,"base":{"typeid":"frame"}},
        {"id":"tank_55gal_drum","mount_dx":0,"mount_dy":0,"base":{"typeid":"55gal_drum",
            "contents":{"items":[{"typeid":"gasoline","charges":charges}]}}}]}]);
    files.map(&map);
    files
}

/// What: a vehicle tank keeps all its fuel. Why: only a portable vessel is
/// capped at 65,535. How: the drum tank takes 200,000 charges, not one more.
#[test]
fn a_vehicle_tank_is_never_cut() {
    for charges in [100_000, 200_000] {
        let save = tank(charges).load().unwrap();
        let w = try_start(&save).unwrap();
        assert_eq!(w.vehicle(1).unwrap().parts[1].charges, charges);
        assert!(!warned(
            &save,
            "Liquid beyond 65535 charges in one vessel was omitted."
        ));
        assert_eq!(
            reload(&save, &w).vehicle(1).unwrap().parts[1].charges,
            charges
        );
    }
    assert!(tank(200_001).load().is_err());
}

/// What: missing, zero and negative charges. Why: BN raises a negative value
/// to zero and gives a counted item its default, at most what a holder takes.
/// How: load each shape and read the result.
#[test]
fn charges_follow_bn_while_an_item_loads() {
    let cell = |child: Value| json!({"typeid":"light_battery_cell","contents":{"items":[child]}});
    let magazine = json!({"typeid":"glockmag","contents":{"items":[{"typeid":"9mm"}]}});
    let drum = json!({"typeid":"55gal_drum","contents":{"items":[charged("gasoline", -1)]}});
    let files = ground(json!([
        0, 0, [{"typeid":"antibiotics"}, charged("antibiotics", 0), charged("antibiotics", -1)],
        1, 0, [cell(json!({"typeid":"battery"}))],
        2, 0, [magazine],
        3, 0, [drum],
        4, 0, [charged("flashlight", -5)],
        5, 0, [charged("frisbee", 5)],
        6, 0, [charged("glass_shard", 3), charged("glass_shard", 4)]
    ]));
    let save = files.load().unwrap();
    let w = try_start(&save).unwrap();
    assert_eq!(pile(&w, at(0, 0), "antibiotics"), 3);
    let on = |p| {
        w.instances()
            .find(move |it| it.position == Some(p))
            .unwrap()
            .id
    };
    assert_eq!(w.battery(on(at(1, 0))).unwrap().charges, 100);
    assert_eq!(w.magazine_load(on(at(2, 0))).map(|load| load.1), Some(15));
    assert_eq!(w.contents(on(at(3, 0))).unwrap().charges, 250);
    assert_eq!(pile(&w, at(4, 0), "flashlight"), 1);
    assert_eq!(pile(&w, at(5, 0), "frisbee"), 1);
    // BN turns an old charged shard into that many shards. CRT has no such
    // migration, so each record stays one shard.
    assert_eq!(pile(&w, at(6, 0), "glass_shard"), 2);
    reload(&save, &w);

    // A number that the save names must still fit the holder.
    let full = ground(json!([0, 0, [cell(charged("battery", 101))]]));
    assert!(full.load().is_err());
}

/// What: the packs that an import may need. Why: one record can name two
/// billion charges. How: 2,000,000,000 and BN's endless value are refused,
/// 9mm fits, and only the endless value warns.
#[test]
fn refuses_more_packs_than_a_save_may_hold() {
    for charges in [2_000_000_000, i64::from(i32::MAX) - 1, i64::from(i32::MAX)] {
        let files = ground(json!([0, 0, [charged("antibiotics", charges)]]));
        assert_eq!(limit(files.load().unwrap_err()), ImportLimit::Objects);
    }
    let warning = "An endless BN stack was imported as a finite one.";
    for (charges, endless) in [(i32::MAX - 1, false), (i32::MAX, true)] {
        let files = ground(json!([0, 0, [charged("9mm", charges.into())]]));
        let save = files.load().unwrap();
        assert_eq!(warned(&save, warning), endless);
        assert_eq!(pile(&try_start(&save).unwrap(), at(0, 0), "9mm"), 32_769);
    }
    for bad in [
        json!(2_147_483_648_i64),
        json!(-2_147_483_649_i64),
        json!(1.5),
        json!(1e3),
    ] {
        let files = ground(json!([0, 0, [{"typeid":"antibiotics","charges":bad}]]));
        let error = format!("{:#}", files.load().unwrap_err());
        assert!(error.contains("invalid BN item charges"), "{error}");
    }
    let files = ground(json!([0, 0, [charged("antibiotics", i32::MIN.into())]]));
    let w = try_start(&files.load().unwrap()).unwrap();
    assert_eq!(pile(&w, at(0, 0), "antibiotics"), 1);
}

/// What: a stored import that was edited is checked before anything is built.
/// Why: `validate` has no catalog and cannot count packs or copied text. How:
/// raise the charges and add a variable after the load.
#[test]
fn refuses_an_edited_import_before_it_expands() {
    let files = ground(json!([0, 0, [charged("antibiotics", 600_000)]]));
    let stored = serde_json::to_value(files.load().unwrap()).unwrap();
    let record = "/nearby/ground/0/1/0";
    let edited = |change: &dyn Fn(&mut Value)| {
        let mut value = stored.clone();
        change(value.pointer_mut(record).unwrap());
        let save: BnSave = serde_json::from_value(value).unwrap();
        limit(try_start(&save).unwrap_err())
    };
    assert_eq!(
        edited(&|item| item["charges"] = json!(2_000_000_000)),
        ImportLimit::Objects
    );
    // 40,000 packs fit, but 40,000 copies of 16 KiB do not.
    assert_eq!(
        edited(&|item| item["native"] = json!({"vars":{"note":"x".repeat(16_384)}})),
        ImportLimit::ItemState
    );
}

/// What: the sum of several areas. Why: each area fits alone. How: three
/// linked areas of 200,000 packs each.
#[test]
fn refuses_packs_that_only_several_areas_exceed() {
    let files = Files::new();
    row(&files, -6, 23, |sx, chunk| {
        if [-1, 4, 14].contains(&sx) {
            chunk["items"] = json!([0, 0, [charged("antibiotics", 3_000_000)]]);
        }
    });
    assert_eq!(limit(files.load().unwrap_err()), ImportLimit::Objects);
}

/// What: merchant goods beyond the stock. Why: BN sells any number; the stock
/// holds 65,535 of a kind and 256 kinds. How: one hammer too many is carried.
#[test]
fn a_merchant_carries_what_the_stock_cannot_hold() {
    for goods in [65_535, 65_536] {
        let files = ground(json!([]));
        edit_native(&files, "o.-1.-1", |o| {
            o["npcs"][0]["mission"] = json!(3);
            o["npcs"][0]["inv"] = json!(vec![json!({"typeid":"hammer"}); goods]);
        });
        let save = files.load().unwrap();
        let w = try_start(&save).unwrap();
        assert_eq!(w.npc(1).unwrap().stock.get("hammer"), Some(&u16::MAX));
        assert_eq!(
            w.npc(1).unwrap().equipment_ids().count(),
            goods - usize::from(u16::MAX)
        );
        reload(&save, &w);
    }
}

/// What: byte and value caps of damaged or hostile files. Why: they bound
/// memory before anything is decoded. How: one file over each cap.
#[test]
fn refuses_oversized_files() {
    let pad = |files: &Files, name: &str, size: usize| {
        let path = files.0.join(name);
        let mut text = fs::read(&path).unwrap();
        text.resize(size, b' ');
        fs::write(path, text).unwrap();
    };
    let sizes = |error: anyhow::Error| {
        let refused = error.downcast_ref::<LimitExceeded>().cloned();
        refused.unwrap_or_else(|| panic!("{error:#}"))
    };
    let files = Files::new();
    pad(&files, "test.sav", (32 << 20) + 1);
    assert_eq!(
        sizes(files.load().unwrap_err()).to_string(),
        "BN save exceeds 32 MiB"
    );
    let files = Files::new();
    pad(&files, MAP, (8 << 20) + 1);
    assert_eq!(
        sizes(files.load().unwrap_err()).to_string(),
        "A BN world record exceeds 8 MiB"
    );
    // An overmap may be four times as large.
    let files = Files::new();
    pad(&files, "o.-1.-1", (8 << 20) + 1);
    files.load().unwrap();
    pad(&files, "o.-1.-1", (32 << 20) + 1);
    assert_eq!(
        sizes(files.load().unwrap_err()).to_string(),
        "A BN world record exceeds 32 MiB"
    );
    let zeros = format!("[{}0]", "0,".repeat(9_000_000));
    let files = Files::new();
    fs::write(
        files.0.join("o.-1.-1"),
        format!("# version 30\n{{\"monster_map\":{zeros}}}"),
    )
    .unwrap();
    assert_eq!(limit(files.load().unwrap_err()), ImportLimit::RecordValues);
    fs::write(
        files.0.join("test.sav"),
        format!("# version 30\n{{\"turn\":1,\"x\":{zeros}}}"),
    )
    .unwrap();
    assert_eq!(limit(files.load().unwrap_err()), ImportLimit::RecordValues);
}

/// What: the carried items at the cap. Why: the exact number matters. How:
/// 32,768 records load and one more is refused.
#[test]
fn refuses_one_carried_item_above_the_cap() {
    let files = ground(json!([]));
    let carry = |n: usize| {
        edit_native(&files, "test.sav", |s| {
            s["player"]["inv"] = json!(vec![json!({"typeid":"rock"}); n]);
        });
        BnSave::load(&files.0.join("test.sav"), data())
    };
    carry(32_768).unwrap();
    assert_eq!(limit(carry(32_769).unwrap_err()), ImportLimit::CarriedItems);
}

/// A folded bicycle is one BN item that keeps its parts in a variable. CRT
/// has no vehicle for it, so the check of vehicles must not take it for a
/// package whose vehicle is lost. Import with the rules of a new campaign,
/// which include vehicle assembly, and reload.
#[test]
fn folded_vehicles_of_a_bn_world_import_and_reload() {
    let parts = r#"[{"id":"frame_wood_light","mount_dx":0,"mount_dy":0,"hp":10}]"#;
    let bike = |parts: &str| {
        json!({"typeid":"generic_folded_vehicle","item_vars":{
            "name":"folded bicycle","vehicle_name":"Bicycle","vehicle_id":"bicycle",
            "weight":"9000000","volume":"20","folding_bicycle_parts":parts}})
    };
    let bare_item = json!({"typeid":"generic_folded_vehicle"});
    for (pack, floor) in [
        (json!([bike("[]")]), json!([])),
        (json!([]), json!([bike(parts)])),
        (
            json!([bike(parts), bike(parts)]),
            json!([bike(parts), bike(parts)]),
        ),
        (json!([bare_item]), json!([bare_item, bare_item])),
        (
            json!([{"typeid":"backpack","contents":{"items":[bike(parts)]}}]),
            json!([]),
        ),
    ] {
        let files = ground(if floor == json!([]) {
            json!([])
        } else {
            json!([6, 5, floor])
        });
        edit_native(&files, "test.sav", |s| {
            s["player"]["worn"] = json!([{"typeid":"backpack"}]);
            s["player"]["inv"] = pack.clone();
        });
        let save = files.load().unwrap();
        assert!(save
            .warnings()
            .iter()
            .any(|w| w.contains("cannot be unfolded")));
        let start = || {
            let mut w = save.build_nearby(data())?;
            w.import_bn_save(&save)?;
            w.enable_vehicles(data().vehicle_catalog()?, save.calendar())?;
            w.enable_vehicle_assembly()?;
            save.populate_nearby(&mut w)?;
            anyhow::Ok(w)
        };
        let w = start().unwrap();
        let total = pack.as_array().unwrap().len() + floor.as_array().unwrap().len();
        let count = |w: &World| {
            // One in a backpack stays there.
            let inside = w.instances().flat_map(|it| w.nested(it.id));
            w.instances()
                .map(|it| (it.kind, it.count))
                .chain(inside.map(|it| (it.kind, it.count)))
                .filter(|&(kind, _)| w.item_id(kind) == "generic_folded_vehicle")
                .map(|(_, count)| usize::from(count))
                .sum::<usize>()
        };
        assert_eq!(count(&w), total);
        assert_eq!(w.folded_vehicles().count(), 0);
        let snapshot = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let mut other = start().unwrap();
        other
            .restore_snapshot(
                &serde_json::from_value(snapshot.clone()).unwrap(),
                |_| unreachable!(),
            )
            .unwrap();
        assert_eq!(
            serde_json::to_value(other.snapshot().unwrap()).unwrap(),
            snapshot
        );
    }
}
