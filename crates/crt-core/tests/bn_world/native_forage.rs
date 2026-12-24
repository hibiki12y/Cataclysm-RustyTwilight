//! Picked plants, tapped maples and fertilized crops of a BN save go on by the
//! rules of CRT. The calendar of an import counts BN turns as seconds and has
//! seasons of 30 days.
use super::*;
use crt_core::{
    work::{Target, Worker},
    CropStage, Fertilizer, WorldSnapshot,
};

const SEASON: i64 = 2_592_000;
const APPLE: Point = Point { x: 66, y: 66 };
const TREE: Point = Point { x: 67, y: 66 };
const BED: Point = Point { x: 64, y: 65 };

fn edit_json(files: &Files, path: &str, edit: impl FnOnce(&mut Value)) {
    let path = files.0.join(path);
    let text = fs::read_to_string(&path).unwrap();
    let (head, body) = match text.split_once('\n') {
        Some((head, body)) if head.starts_with('#') => (format!("{head}\n"), body.to_owned()),
        _ => (String::new(), text),
    };
    let mut row: Value = serde_json::from_str(&body).unwrap();
    edit(&mut row);
    fs::write(path, format!("{head}{row}")).unwrap();
}

/// A harvested apple tree, a tapped maple with `jar` on it and a fertilized
/// zucchini near the survivor at (65, 65).
fn grove(turn: i64, jar: Value) -> Files {
    let files = native_column();
    edit_json(&files, "test.sav", |save| {
        save["turn"] = json!(turn);
        save["calendar_start"] = json!(100_000);
        save["active_monsters"] = json!([]);
    });
    edit_json(&files, MAP, |maps| {
        maps[0]["terrain"] = json!([
            ["t_floor", 64],
            "t_dirtmound",
            "t_stairs_down",
            ["t_floor", 12],
            "t_tree_apple_harvested",
            "t_tree_maple_tapped",
            ["t_floor", 64]
        ]);
        maps[0]["furniture"]
            .as_array_mut()
            .unwrap()
            .push(json!([4, 5, "f_plant_seed"]));
        maps[0]["items"].as_array_mut().unwrap().extend([
            json!(7),
            json!(6),
            json!([jar]),
            json!(4),
            json!(5),
            json!([
                {"typeid":"seed_zucchini","charges":1,"bday":turn,"item_tags":["HIDDEN_ITEM"]},
                {"typeid":"fertilizer","charges":1}
            ]),
        ]);
    });
    files
}

fn jar(poison: i32) -> Value {
    json!({"typeid":"jar_3l_glass","contents":{"items":[
        {"typeid":"maple_sap","charges":3,"poison":poison}
    ]}})
}

fn start_grove(save: &BnSave) -> World<'static> {
    let mut w = save.build_nearby(data()).unwrap();
    w.import_bn_save(save).unwrap();
    w.enable_settlement(save.calendar()).unwrap();
    w.enable_environment(save.calendar(), 7).unwrap();
    w.enable_food_temperature().unwrap();
    w.enable_water_sources(7).unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    save.populate_nearby(&mut w).unwrap();
    w
}

fn terrain<'a>(w: &'a World<'_>, at: Point) -> &'a str {
    &w.map().at(at).unwrap().terrain.id
}

fn sap(w: &World<'_>) -> u16 {
    let vessel = w
        .instances()
        .find(|i| i.position == Some(TREE) && w.item_id(i.kind) == "jar_3l_glass")
        .unwrap();
    w.contents(vessel.id).map_or(0, |stack| stack.charges)
}

fn reloaded(save: &BnSave, w: &World<'_>) -> World<'static> {
    let bytes = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    let snapshot: WorldSnapshot = serde_json::from_slice(&bytes).unwrap();
    let mut copy = start_grove(save);
    copy.restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(
        serde_json::to_vec(&copy.snapshot().unwrap()).unwrap(),
        bytes
    );
    copy
}

/// What: an imported tapped maple with a jar of sap goes on filling, also
/// poisoned sap. Why: BN's `produce_sap` gives one charge in each 8678 seconds
/// of early spring, three between day 2 and six hours later, and poisons one
/// fill in ten. How: import, wait six hours with a reload and count the jar.
#[test]
fn imported_sap_keeps_running() {
    for poison in [0, 1] {
        let files = grove(2 * 86_400, jar(poison));
        let save = files.load().unwrap();
        drop(files);
        let mut w = start_grove(&save);
        assert_eq!(terrain(&w, TREE), "t_tree_maple_tapped");
        assert_eq!(sap(&w), 3);
        w.advance_time(3 * 60 * 60 * 100).unwrap();
        let mut w = reloaded(&save, &w);
        w.advance_time(3 * 60 * 60 * 100).unwrap();
        assert!(w.hp() > 0);
        assert_eq!(sap(&w), 6, "poison {poison}");
        reloaded(&save, &w);
    }
}

/// Negative sap poison is refused. Since `b-tainted-food`, any positive
/// poison imports on food and drink as BN `item::io` stores it.
#[test]
fn stronger_sap_poison_is_refused() {
    let files = grove(2 * 86_400, jar(-1));
    assert!(files.load().is_err(), "-1");
    let files = grove(2 * 86_400, jar(2));
    let save = files.load().unwrap();
    drop(files);
    let w = start_grove(&save);
    let vessel = w
        .instances()
        .find(|i| i.position == Some(TREE) && w.item_id(i.kind) == "jar_3l_glass")
        .unwrap();
    assert_eq!(w.contents(vessel.id).unwrap().poison, 2);
    let copy = reloaded(&save, &w);
    assert_eq!(copy.contents(vessel.id).unwrap().poison, 2);
}

/// What: an imported harvested tree opens at the next season. Why: the rule of
/// CRT is the same for an imported tile. How: import one hour before summer.
#[test]
fn imported_harvested_tree_opens() {
    let files = grove(SEASON - 3600, jar(0));
    let save = files.load().unwrap();
    drop(files);
    let mut w = start_grove(&save);
    assert_eq!(terrain(&w, APPLE), "t_tree_apple_harvested");
    w.advance_time(3500 * 100).unwrap();
    assert_eq!(terrain(&w, APPLE), "t_tree_apple_harvested");
    let mut w = reloaded(&save, &w);
    w.advance_time(200 * 100).unwrap();
    assert_eq!(terrain(&w, APPLE), "t_tree_apple");
    reloaded(&save, &w);
}

/// What: a plant with BN's token cannot be fertilized again, and its age is not
/// counted twice. Why: BN moved the birthday of the seed already. How: import
/// a fresh seed with a token and ask for fertilizer.
#[test]
fn imported_fertilizer_counts_once() {
    let files = grove(2 * 86_400, jar(0));
    let save = files.load().unwrap();
    drop(files);
    let w = start_grove(&save);
    let crop = w.crop_at(BED).unwrap();
    assert_eq!(crop.stage, CropStage::Seed);
    assert_eq!(crop.fertilizer, Some(Fertilizer::Imported));
    let mut w = reloaded(&save, &w);
    let offers = w.work_offers(Worker::Survivor, &Target::Square(BED));
    let line = offers
        .iter()
        .find(|o| o.job.id == "crop_fertilize")
        .unwrap();
    let why = line.plan.as_ref().unwrap_err();
    assert_eq!(why.en, "This plant has already been fertilized.");
    let order = line.order.clone();
    assert!(w.start_work("crop_fertilize", order, u32::MAX).is_err());
}
