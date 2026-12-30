use super::*;
use crate::{mods::ModIndex, GameOptions};
use std::path::Path;

fn index() -> ModIndex {
    ModIndex::discover(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods")).unwrap()
}

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|id| (*id).to_owned()).collect()
}

/// What: the option page is complete. Why: the texts, the defaults and the
/// ranges come from three places, and a gap would show only when a player
/// opens the page. How: build it and set every option to its own default,
/// which has to vanish, and to its bounds, which have to stay.
#[test]
fn every_option_has_texts_a_default_and_a_range() {
    let page = world_options(&GameOptions::default());
    assert_eq!(page.len(), options::ids().count());
    for option in &page {
        for text in [&option.name, &option.description] {
            assert!(!text.ko.is_empty() && !text.en.is_empty(), "{}", option.id);
            assert_ne!(text.ko, text.en, "{}", option.id);
        }
        let set = |value: OptionValue| {
            WorldSetup {
                options: [(option.id.to_owned(), value)].into(),
                ..Default::default()
            }
            .checked()
            .map(|setup| setup.options.len())
        };
        assert_eq!(set(option.default.clone()), Ok(0), "{}", option.id);
        let (inside, outside) = match option.kind {
            OptionKind::Bool => (
                vec![OptionValue::Bool(option.default != OptionValue::Bool(true))],
                vec![OptionValue::Int(1), OptionValue::Text("true".into())],
            ),
            OptionKind::Int { min, max, .. } => (
                [min, max].map(OptionValue::Int).to_vec(),
                vec![
                    OptionValue::Int(min - 1),
                    OptionValue::Int(max + 1),
                    OptionValue::Float(min as f64),
                    OptionValue::Bool(true),
                ],
            ),
            OptionKind::Float { min, max, step } => {
                assert!(step > 0.0);
                (
                    [min, max].map(OptionValue::Float).to_vec(),
                    vec![
                        OptionValue::Float(min - 0.001),
                        OptionValue::Float(max + 0.001),
                        OptionValue::Float(f64::NAN),
                        OptionValue::Float(f64::INFINITY),
                    ],
                )
            }
            OptionKind::Choice => {
                assert!(option.choices.iter().all(|c| !c.name.ko.is_empty()));
                let others = option
                    .choices
                    .iter()
                    .map(|c| OptionValue::Text(c.id.into()));
                (others.collect(), vec![OptionValue::Text("ANY".into())])
            }
        };
        for value in inside {
            let kept = usize::from(value != option.default);
            assert_eq!(set(value), Ok(kept), "{}", option.id);
        }
        for value in outside {
            let refusal = set(value).unwrap_err();
            assert!(refusal.ko.contains(option.id) && refusal.en.contains(option.id));
        }
    }
}

/// What: the serialized form of a setup. Why: a web page and a save hold it,
/// and an unknown field or a hostile name must not pass. How: read good and
/// bad texts, and write back what the good ones mean.
#[test]
fn a_setup_from_outside_is_checked() {
    let read = |text: &str| -> Result<WorldSetup, String> {
        let setup: WorldSetup = serde_json::from_str(text).map_err(|e| e.to_string())?;
        setup.checked().map_err(|e| e.en)
    };
    assert!(read("{}").unwrap().is_default());
    let plain = r#"{"options":{"CITY_SIZE":8,"SPAWN_DENSITY":1,"STATIC_NPC":true}}"#;
    assert!(read(plain).unwrap().is_default());
    let setup = read(
        r#"{"name":"새 터전","mods":["bn"],"options":{"SPAWN_DENSITY":2,"STARTING_NPC":"never"}}"#,
    )
    .unwrap();
    assert_eq!(setup.options["SPAWN_DENSITY"], OptionValue::Float(2.0));
    let text = serde_json::to_string(&setup).unwrap();
    assert_eq!(read(&text).unwrap(), setup);
    assert!(text.contains(r#""SPAWN_DENSITY":2.0"#), "{text}");
    for bad in [
        r#"{"seed":1}"#,
        r#"{"options":{"NO_SUCH_OPTION":1}}"#,
        r#"{"options":{"CITY_SIZE":17}}"#,
        r#"{"options":{"CITY_SIZE":null}}"#,
        r#"{"options":{"CITY_SIZE":[8]}}"#,
        r#"{"mods":["bn","bn"]}"#,
        r#"{"name":""}"#,
        r#"{"name":" a"}"#,
        r#"{"name":"save"}"#,
        r#"{"name":"a\u001b[31mb"}"#,
        r#"{"name":"a\u202eb"}"#,
        r#"{"name":"123456789012345678901234567890123"}"#,
    ] {
        assert!(read(bad).is_err(), "{bad}");
    }
    let many = WorldSetup {
        mods: (0..=MAX_MODS).map(|n| n.to_string()).collect(),
        ..Default::default()
    };
    assert!(many.checked().is_err());
}

/// What: values as text. Why: the command line and the terminal type them.
/// How: one good and one bad text of each type.
#[test]
fn options_can_be_typed() {
    let mut setup = WorldSetup::default();
    for (name, text) in [
        ("CITY_SIZE", "12"),
        ("ANIMAL_LIFE_CYCLE_SCALING", "50%"),
        ("SPAWN_DENSITY", "0.5"),
        ("STATIC_NPC", "False"),
        ("STARTING_NPC", "always"),
    ] {
        setup.set_option(name, text).unwrap();
    }
    let kept = setup.clone().checked().unwrap();
    assert_eq!(kept, setup);
    for (name, text) in [
        ("CITY_SIZE", "12.5"),
        ("SPAWN_DENSITY", "nan"),
        ("STATIC_NPC", "maybe"),
        ("STARTING_NPC", ""),
        ("CITY SIZE", "1"),
    ] {
        assert!(setup.set_option(name, text).is_err(), "{name}={text}");
    }
    assert_eq!(setup, kept);
}

/// What: the mod page. Why: it has to look like the one of BN, in both
/// languages, and must name the mods that BN chooses by itself. How: compare
/// the order, the tabs and some known mods of the bundled directory.
#[test]
fn the_mod_page_follows_bright_nights() {
    let index = index();
    let page = mod_entries(&index);
    assert_eq!(page.len(), index.entries().len());
    assert!(page[0].core && page.iter().filter(|m| m.core).count() == 1);
    let get = |id: &str| page.iter().find(|m| m.id == id).unwrap();
    let chosen: Vec<_> = page.iter().filter(|m| m.preselected).collect();
    assert_eq!(chosen.len(), index.preselected().len());
    assert_eq!(index.preselected()[0], "bn");
    // BN names it, but it is not installed.
    assert!(!index.preselected().contains(&"bn_lua".to_owned()));
    assert!(get("tablet_ebook").obsolete && get("tablet_ebook").scripts);
    assert_eq!(get("No_Fungi").tab, ModTab::Blacklist);
    let arcana = get("Arcana");
    assert_eq!(arcana.name.ko, "아르카나와 마법 물품");
    assert_eq!(arcana.name.en, "Arcana and Magic Items");
    assert!(!arcana.authors.is_empty() && !arcana.description.ko.is_empty());
}

/// What: BN's rules for the list. Why: a wrong order or a missing dependency
/// breaks the data of the world. How: add, move and remove bundled mods and
/// look at the order and at each refusal.
#[test]
fn the_list_keeps_dependencies_conflicts_and_order() {
    let index = index();
    let list = add_mod(&index, &[], "No_Fungi").unwrap();
    assert_eq!(list, ids(&["bn", "No_Fungi"]));
    let clash = add_mod(&index, &list, "dangerous_fungi").unwrap_err();
    assert!(clash.en.contains("[dangerous_fungi]") && clash.ko.contains("[No_Fungi]"));
    let clash = add_mod(&index, &ids(&["bn", "dangerous_fungi"]), "No_Fungi");
    assert!(clash.is_err(), "conflicts count in both directions");
    assert!(add_mod(&index, &list, "No_Fungi").is_err());
    assert!(add_mod(&index, &list, "../bn").is_err());
    // Everything that a mod needs comes before it.
    for info in index.entries().values().filter(|info| !info.core) {
        let list = add_mod(&index, &[], &info.id).unwrap();
        assert_eq!((list[0].as_str(), list.last()), ("bn", Some(&info.id)));
        check_mods(&index, &list).unwrap();
        let plan: Vec<_> = list.iter().map(String::as_str).collect();
        let plan = index.resolve_existing(&plan).unwrap();
        assert!(
            plan.ids().eq(list.iter().map(String::as_str)),
            "{}",
            info.id
        );
    }
    let list = add_mod(&index, &list, "No_Rail_Stations").unwrap();
    let up = move_mod(&index, &list, "No_Rail_Stations", Move::Up).unwrap();
    assert_eq!(up, ids(&["bn", "No_Rail_Stations", "No_Fungi"]));
    assert_eq!(
        move_mod(&index, &up, "No_Rail_Stations", Move::Down),
        Ok(list)
    );
    assert!(move_mod(&index, &up, "No_Rail_Stations", Move::Up).is_err());
    assert!(move_mod(&index, &up, "bn", Move::Down).is_err());
    assert!(move_mod(&index, &up, "No_Fungi", Move::Down).is_err());
    // Without the core nothing that needs it can stay.
    assert_eq!(remove_mod(&index, &up, "bn"), Ok(vec![]));
    assert!(remove_mod(&index, &up, "Arcana").is_err());
    check_mods(&index, &[]).unwrap();
    for bad in [
        ids(&["No_Fungi", "bn"]),
        ids(&["bn", "No_Fungi", "dangerous_fungi"]),
        ids(&["bn", "nothing"]),
    ] {
        assert!(check_mods(&index, &bad).is_err(), "{bad:?}");
    }
}

/// What: options that a mod fixes, and those of one world over shared data.
/// Why: BN's external options lie above the world, and rooms of a server
/// share one catalog. How: the bundled mod that sets VEHICLE_LOCKS, and two
/// worlds of one catalog.
#[test]
fn a_world_has_its_own_options_under_those_of_the_mods() {
    let index = index();
    let plan = index.resolve_existing(&["bn", "gunchair"]).unwrap();
    let fixed = plan.options().unwrap();
    let locks = fixed.fixed("VEHICLE_LOCKS").unwrap();
    assert_eq!(locks.mod_id.as_deref(), Some("gunchair"));

    let data = Catalog::load(index.entries()["bn"].root_dir()).unwrap();
    assert!(data.world_setup().is_default());
    let mut setup = WorldSetup::default();
    setup.set_option("CITY_SIZE", "3").unwrap();
    let small = data.for_world(&setup).unwrap();
    assert_eq!(small.options().int("CITY_SIZE"), Some(3));
    assert_eq!(small.world_setup(), &setup);
    assert_eq!(small.options().without_effect(&[]).count(), 0);
    assert_eq!(data.options().int("CITY_SIZE"), None);
    // A world made from another one keeps nothing of it.
    let again = small.for_world(&WorldSetup::default()).unwrap();
    assert_eq!(again.options().int("CITY_SIZE"), None);
    setup.mods = ids(&["bn", "Arcana"]);
    assert!(data.for_world(&setup).is_err(), "a mod that is not loaded");
}

/// What: random names for a world. Why: the caller rolls, so every roll has
/// to give a name that the check accepts. How: rolls at both ends.
#[test]
fn random_names_are_valid() {
    for korean in [false, true] {
        for roll in [0, 1, 20901, u64::MAX] {
            check_name(random_world_name(korean, roll)).unwrap();
        }
    }
}
