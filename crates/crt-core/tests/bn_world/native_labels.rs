//! Names, notes and other item variables of BN, and the recipes that are
//! stored on a digital reader.
use super::*;
use crt_core::{character::CharacterProfile, crafting::RecipeCatalog, Action, MapSpec, Survivor};

fn recipes() -> &'static RecipeCatalog {
    static RECIPES: OnceLock<RecipeCatalog> = OnceLock::new();
    RECIPES.get_or_init(|| {
        RecipeCatalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn file(kind: &str, list: &str) -> Value {
    json!({"typeid":kind,"item_vars":{"DIGITAL_RECIPES":list,"DIGITAL_FILE_ID":kind}})
}

/// The items that the BN capture `item_vars` holds, with the values that BN
/// wrote into its save.
fn pack() -> Value {
    json!([
        {"typeid":"knife_combat","item_vars":{"item_label":"Old Faithful",
            "item_note":"Taken from the armory","item_note_tool":"permanent_marker",
            "crt_probe_text":"keep \"me\" \\ 그대로","crt_probe_number":"42",
            "crt_probe_fraction":"2.500000000000000"}},
        {"typeid":"eink_tablet_pc","charges":100,"contents":{"items":[
            file("digital_3d_printing_guide", r#"[{"id":"3d_printer_basic","skill_level":7}]"#),
            file("digital_science_recipe_archive", r#"[{"id":"alloy_plate","skill_level":6}]"#),
            {"typeid":"digital_3d_printing_guide"}
        ]}},
        {"typeid":"eink_tablet_pc","charges":100,"item_vars":{"EIPC_RECIPES":",brew_mead,"}},
        {"typeid":"usb_drive","contents":{"items":[
            file("digital_science_recipe_archive", r#"[{"id":"alloy_plate","skill_level":6}]"#)
        ]}}
    ])
}

fn source() -> BnSave {
    let files = native_column();
    edit_native(&files, "test.sav", |s| {
        s["active_monsters"] = json!([]);
        s["player"]["worn"] = json!([{"typeid":"backpack"}]);
        s["player"]["inv"] = pack();
    });
    files.load().unwrap()
}

fn all(w: &World, kind: &str) -> Vec<u64> {
    w.instances()
        .filter(|it| w.item_id(it.kind) == kind)
        .map(|it| it.id)
        .collect()
}

fn state(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// Import the items of the BN capture. Every variable must have the text that
/// BN wrote, and the reader with files must name their recipes: the listed
/// level, or none for a file that BN has not filled yet. A drive is no
/// reader. All of it must survive a checkpoint.
#[test]
fn native_labels_import_keeps_variables_and_the_recipes_of_a_reader() {
    let save = source();
    let w = layered(&save);
    let knife = all(&w, "knife_combat")[0];
    let kept = json!(w.item_state(knife).unwrap().vars);
    assert_eq!(kept, pack()[0]["item_vars"]);
    assert_eq!(w.item_state(knife).unwrap().label(), Some("Old Faithful"));
    let tablets = all(&w, "eink_tablet_pc");
    let listed: Vec<_> = tablets
        .iter()
        .map(|&id| w.item_state(id).map(|s| json!(s.recipes)))
        .collect();
    assert_eq!(
        listed,
        [
            Some(json!({"3d_printer_basic":7,"alloy_plate":6})),
            Some(json!({}))
        ]
    );
    let drive = all(&w, "usb_drive")[0];
    assert!(w.item_state(drive).is_none());
    let mut next = layered(&save);
    next.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(state(&next), state(&w));
}

/// An import of the last release has no list on any device, and its
/// checkpoint has no new field.
#[test]
fn native_labels_leave_an_earlier_import_unchanged() {
    let mut raw = serde_json::to_value(source()).unwrap();
    rewind(&mut raw, "0.209.0");
    let old: BnSave = serde_json::from_value(raw).unwrap();
    let w = layered(&old);
    for id in all(&w, "eink_tablet_pc") {
        assert!(w.item_state(id).map_or(true, |s| s.recipes.is_empty()));
    }
    let text = state(&w).to_string();
    assert!(!text.contains("\"recipes\":{\"") && !text.contains("\"books\":[\""));
}

fn pos(x: u16) -> Point {
    Point { x, y: 0 }
}

/// A survivor with these skills between two free squares, and one more.
fn student(skills: &[(&str, u8)], wave: Wave) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), pos(1)).unwrap();
    let mut profile = CharacterProfile::valley(Survivor::new(data()), 0);
    for &(id, level) in skills {
        profile.skills.insert(id.into(), level);
    }
    w.set_survivor(profile.survivor(data())).unwrap();
    w.enable_training(&profile).unwrap();
    w.enable_wave(wave).unwrap();
    w.enable_repair_outcomes(1).unwrap();
    w
}

fn level(w: &World, id: &str) -> Option<u8> {
    w.recipe_guide(recipes(), id).map(|g| g.level)
}

/// BN shows the recipes of a file only while a charged reader is in reach and
/// the survivor has the level that the file names (7 here, the difficulty).
/// Two steps away nothing is offered; on the next square and in the hands it
/// is. A checkpoint between must give the same answer.
#[test]
fn native_labels_offer_recipes_only_with_the_reader_in_reach() {
    let id = "3d_printer_basic";
    let tablet = |w: &mut World<'static>, at: u16| {
        let n = w.place_single_by_id(pos(at), "eink_tablet_pc").unwrap();
        w.update_item_state(n, |s| {
            s.recipes.insert(id.into(), Some(7));
        })
        .unwrap();
        n
    };
    let mut w = student(&[("electronics", 7)], Wave::CURRENT);
    tablet(&mut w, 3);
    assert_eq!(level(&w, id), None);
    let near = tablet(&mut w, 2);
    assert_eq!(level(&w, id), Some(7));
    let guide = w.recipe_guide(recipes(), id).unwrap();
    assert_eq!(guide.book, "eink_tablet_pc");
    assert!(w.guided_recipes(recipes()).contains(id));
    w.apply(Action::Pickup(near));
    assert!(w.instance(near).unwrap().position.is_none());
    let mut next = student(&[("electronics", 7)], Wave::CURRENT);
    next.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(state(&next), state(&w));
    assert_eq!(level(&next, id), Some(7));

    let mut low = student(&[("electronics", 6)], Wave::CURRENT);
    tablet(&mut low, 2);
    assert_eq!(level(&low, id), None);
}

/// The old variable of a tablet needs no file and no power, only the skill in
/// the difficulty, cooking 3 for mead. A digital book offers nothing as an
/// item of its own, only through the reader that names it. An earlier game
/// keeps its rules.
#[test]
fn native_labels_offer_old_tablets_and_digital_books() {
    let mut w = student(&[("cooking", 3)], Wave::CURRENT);
    let n = w.place_single_by_id(pos(2), "eink_tablet_pc").unwrap();
    w.update_item_state(n, |s| {
        s.vars.insert("EIPC_RECIPES".into(), ",brew_mead,".into());
    })
    .unwrap();
    assert_eq!(level(&w, "brew_mead"), Some(3));
    let book = data()
        .item_ids()
        .find(|id| {
            let def = data().item_definition(id).unwrap();
            def.kind == "BOOK"
                && def.flags.contains("DIGITAL")
                && recipes()
                    .recipes
                    .values()
                    .any(|r| r.book_learn.contains_key(*id))
        })
        .expect("a digital book with recipes")
        .to_owned();
    let taught = recipes()
        .recipes
        .values()
        .find(|r| r.book_learn.contains_key(&book))
        .unwrap();
    let expert: Vec<_> = taught.skill_used.iter().map(|s| (s.as_str(), 10)).collect();
    let mut w = student(&expert, Wave::CURRENT);
    w.place_single_by_id(pos(2), &book).unwrap();
    assert!(w.books_in_reach(recipes()).is_empty());
    assert_eq!(level(&w, &taught.id), None);
    let n = w.place_single_by_id(pos(2), "eink_tablet_pc").unwrap();
    w.update_item_state(n, |s| {
        s.books.insert(book.clone());
    })
    .unwrap();
    assert!(level(&w, &taught.id).is_some());

    let mut old = student(&[("cooking", 3)], Wave::of_release("0.209.0").unwrap());
    let n = old.place_single_by_id(pos(2), "eink_tablet_pc").unwrap();
    old.update_item_state(n, |s| {
        s.vars.insert("EIPC_RECIPES".into(), ",brew_mead,".into());
    })
    .unwrap();
    assert_eq!(level(&old, "brew_mead"), None);
}

/// BN looks into containers for a reader, on the floor and carried. Put a
/// tablet with a recipe into a box that lies within reach: the recipe stays,
/// also after a checkpoint, and leaves with the box out of reach.
#[test]
fn native_labels_offer_the_recipes_of_a_reader_in_a_container() {
    let id = "3d_printer_basic";
    let boxed = |at: u16| {
        let mut w = student(&[("electronics", 7)], Wave::CURRENT);
        let holder = w.place_single_by_id(pos(at), "box_medium").unwrap();
        let tablet = w.place_single_by_id(pos(at), "eink_tablet_pc").unwrap();
        w.update_item_state(tablet, |s| {
            s.recipes.insert(id.into(), Some(7));
        })
        .unwrap();
        w.put_in(tablet, holder).unwrap();
        assert!(w.instance(tablet).is_none(), "the tablet is inside");
        w
    };
    let w = boxed(2);
    assert_eq!(level(&w, id), Some(7));
    let mut next = student(&[("electronics", 7)], Wave::CURRENT);
    next.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(level(&next, id), Some(7));
    let mut far = boxed(2);
    for _ in 0..2 {
        far.apply(Action::Step(crt_core::Direction::West));
    }
    assert_eq!(level(&far, id), None);
}
