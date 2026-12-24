//! Join native NPC and player spell books against the selected pack.
//! No list operation may change the saved book or charge for a lesson.
use super::style_training::bytes;
use super::*;
use crt_core::community::{TeacherSpell, TrainingRoute};

fn catalog() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let pack = root.join("mods/MagicalNights");
        let mut data = Catalog::load(&root.join("json")).unwrap();
        data.load_spells(&pack.join("Spells")).unwrap();
        data.enable_spell_effects(&pack).unwrap();
        data.enable_spell_teachers(&pack).unwrap();
        data.load_spellbooks(&pack.join("items/spellbooks.json"))
            .unwrap();
        data
    })
}

fn books(teacher: Value, student: Value) -> Files {
    let files = Files::new();
    edit_native(&files, "test.sav", |s| {
        s["active_monsters"] = json!([]);
        s["player"]["magic"] = json!({"mana":613,"spellbook":student});
    });
    edit_native(&files, "o.-1.-1", |o| {
        o["npcs"][0]["magic"] = json!({"mana":0,"spellbook":teacher});
    });
    files
}

fn read(files: &Files) -> anyhow::Result<BnSave> {
    BnSave::load_world(&files.0.join("test.sav"), catalog())
}

fn opening(save: &BnSave) -> anyhow::Result<World<'static>> {
    open_with(save, catalog())
}

fn open_with<'a>(save: &BnSave, data: &'a Catalog) -> anyhow::Result<World<'a>> {
    let mut w = save.build_nearby(data)?;
    w.import_bn_save(save)?;
    w.enable_vehicles(data.vehicle_catalog()?, save.calendar())?;
    save.populate_nearby(&mut w)?;
    w.enable_mission_events(Some(save))?;
    w.enable_martial_arts(
        w.skill("unarmed"),
        &save.martial_styles().collect::<Vec<_>>(),
    )?;
    w.set_martial_style(save.selected_style())?;
    w.enable_mission_rewards()?;
    w.enable_mission_payments(42)?;
    w.enable_mission_standing(42)?;
    w.enable_teacher_skills(42)?;
    w.enable_mission_training()?;
    w.enable_style_training()?;
    assert!(w.teachable_spells(1).is_none());
    w.enable_spell_training()?;
    Ok(w)
}

/// Reverse the teacher's book order and put a known spell one XP below
/// level five. Check that preview and restore both use the exact saved XP.
#[test]
fn spells_are_ordered_and_repeatable_after_removing_the_native_files() {
    let files = books(
        json!([
            {"id":"phase_door","xp":0},
            {"id":"magic_missile","xp":13723},
            {"id":"gravity_well","xp":13723},
            {"id":"fireball","xp":13722},
            {"id":"dark_sight","xp":4881}
        ]),
        json!([
            {"id":"magic_missile","xp":6632},
            {"id":"fireball","xp":0},
            {"id":"dark_sight","xp":4880}
        ]),
    );
    let save = read(&files).unwrap();
    let stored = serde_json::to_vec(&save).unwrap();
    drop(files);
    let w = opening(&save).unwrap();
    let before = bytes(&w);
    let offers = w.teachable_spells(1).unwrap();
    assert_eq!(
        offers
            .iter()
            .map(|r| (
                r.id,
                r.student,
                r.teacher,
                r.expert,
                r.required,
                r.price(false)
            ))
            .collect::<Vec<_>>(),
        [
            ("dark_sight", Some(0), 1, 1, 360_000, 600),
            ("fireball", Some(0), 4, 4, 360_000, 1_600),
            ("gravity_well", None, 5, 1, 2_160_000, 8_000),
            ("magic_missile", Some(2), 5, 3, 360_000, 500),
            ("phase_door", None, 0, 1, 1_080_000, 400),
        ]
    );
    assert_eq!(offers[0].class, None);
    assert_eq!(offers[3].name, "Magic Missile");
    assert_eq!(offers[3].class, Some("MAGUS"));
    assert_eq!(offers[3].skill, "spellcraft");
    assert!(offers.iter().all(|r| r.price(true) == 0));
    assert!(w.teachable_spells(2).is_none());
    assert_eq!(w.mana(), 613);
    assert_eq!(w.spell_progress("dark_sight").unwrap().xp, 4880);
    assert_eq!(bytes(&w), before);
    let restored: BnSave = serde_json::from_slice(&stored).unwrap();
    let mut resumed = opening(&restored).unwrap();
    resumed
        .restore_snapshot(
            &serde_json::from_slice(&before).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(resumed.teachable_spells(1).unwrap(), offers);
    assert_eq!(bytes(&resumed), before);
}

/// A known zero-level spell, an equal-level teacher with slightly more
/// XP and a capped student must all disappear from the list.
#[test]
fn equal_levels_caps_and_unavailable_spells_never_grant_an_offer() {
    let files = books(
        json!([
            {"id":"phase_door","xp":0},
            {"id":"magic_missile","xp":8658},
            {"id":"dark_sight","xp":1000000},
            {"id":"unknown_spell","xp":500}
        ]),
        json!([
            {"id":"phase_door","xp":0},
            {"id":"magic_missile","xp":6632},
            {"id":"dark_sight","xp":80156}
        ]),
    );
    let save = read(&files).unwrap();
    assert!(save
        .warnings()
        .contains("Unavailable or unsupported spells were omitted."));
    assert!(save
        .warnings()
        .contains("Spell experience limited to the maximum level."));
    let raw = serde_json::to_value(&save).unwrap();
    assert_eq!(
        raw["nearby"]["actors"]["residents"][0]["state"]["instructor"]["spells"],
        json!({"phase_door":0,"magic_missile":8658,"dark_sight":80156})
    );
    assert_eq!(opening(&save).unwrap().teachable_spells(1), Some(vec![]));
    for (key, value) in [("attitude", json!(10)), ("abs_pos", json!([-10, -7, 0]))] {
        edit_native(&files, "o.-1.-1", |o| {
            let n = &mut o["npcs"][0];
            n["magic"]["spellbook"] = json!([{"id":"fireball","xp":4881}]);
            n["attitude"] = json!(1);
            n[key] = value;
        });
        assert!(opening(&read(&files).unwrap())
            .unwrap()
            .teachable_spells(1)
            .is_none());
    }
}

/// Wave 1 adds four spells that no book or scroll teaches, so a BN spell book
/// is the only way to them. Import all four, reopen the game, and check that
/// the rules of an earlier release refuse the same book. The neighbor cannot
/// teach them, because lessons cover only the older spells.
#[test]
fn spells_of_the_first_wave_come_from_a_native_book() {
    let book = json!([
        {"id":"AEA_STORM","xp":0},
        {"id":"magic_missile","xp":13723},
        {"id":"spell_shaman_base","xp":0},
        {"id":"spell_trap_tripwire_acid","xp":0},
        {"id":"spell_trap_tripwire_shock","xp":0}
    ]);
    let ids = |rows: &Value| -> Vec<String> {
        let rows = rows.as_array().unwrap().iter();
        rows.map(|row| row["id"].as_str().unwrap().to_owned())
            .collect()
    };
    let omitted = "Unavailable or unsupported spells were omitted.";
    let save = read(&books(json!([]), book.clone())).unwrap();
    assert!(!save.warnings().contains(omitted));
    let w = opening(&save).unwrap();
    let known =
        |w: &World| -> Vec<String> { w.known_spells().map(|(s, _)| s.id.clone()).collect() };
    assert_eq!(known(&w), ids(&book));
    let mut resumed = opening(&save).unwrap();
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(known(&resumed), ids(&book));
    assert_eq!(bytes(&resumed), bytes(&w));

    let mut raw = json!(save);
    rewind(&mut raw, "0.207.0");
    let old: BnSave = serde_json::from_value(raw).unwrap();
    let refused = opening(&old).err().unwrap();
    assert!(
        format!("{refused:#}").contains("unsupported"),
        "{refused:#}"
    );

    let save = read(&books(book, json!([]))).unwrap();
    assert!(save.warnings().contains(omitted));
    let w = opening(&save).unwrap();
    let offers = w.teachable_spells(1).unwrap();
    assert_eq!(
        offers.iter().map(|o| o.id).collect::<Vec<_>>(),
        ["magic_missile"]
    );
}

/// Previous imports ignored the NPC's entire magic field. Repeat the old
/// import byte for byte while a new campaign rejects malformed books.
#[test]
fn invalid_native_books_respect_the_campaign_version() {
    let files = Files::new();
    let legacy = serde_json::to_vec(&files.load().unwrap()).unwrap();
    for spells in [
        json!({}),
        json!([{"id":"magic_missile","xp":-1}]),
        json!([{"id":"magic_missile","xp":2_147_483_648_u32}]),
        json!([{"id":"magic_missile","xp":1},{"id":"magic_missile","xp":2}]),
        json!([{"id":"bad\nid","xp":0}]),
        json!([{"id":"magic_missile"}]),
    ] {
        edit_native(&files, "o.-1.-1", |o| {
            o["npcs"][0]["magic"] = json!({"spellbook":spells})
        });
        assert!(read(&files).is_err(), "{spells}");
        assert_eq!(serde_json::to_vec(&files.load().unwrap()).unwrap(), legacy);
    }
}

/// Edited normalized state bypasses the native reader. Check both the
/// record bounds and catalog lookup before allowing a teacher into play.
#[test]
fn normalized_books_reject_invalid_ids_levels_and_edited_snapshot_rules() {
    let files = books(json!([{"id":"magic_missile","xp":13723}]), json!([]));
    let save = read(&files).unwrap();
    let raw = serde_json::to_value(&save).unwrap();
    let original = opening(&save).unwrap().snapshot().unwrap();
    for (spells, valid) in [
        (json!({"":0}), false),
        (json!({"magic_missile":2_147_483_648_u32}), false),
        (json!({"missing":1}), true),
        (json!({"magic_missile":173589}), true),
        (json!({"magic_missile":13722}), true),
    ] {
        let mut edited = raw.clone();
        edited["nearby"]["actors"]["residents"][0]["state"]["instructor"]["spells"] =
            spells.clone();
        let altered: BnSave = serde_json::from_value(edited).unwrap();
        assert_eq!(altered.validate().is_ok(), valid, "{spells}");
        if spells["magic_missile"] == 13722 {
            let mut changed = opening(&altered).unwrap();
            assert!(changed
                .restore_snapshot(&original, |_| unreachable!())
                .is_err());
        } else {
            assert!(opening(&altered).is_err(), "{spells}");
        }
    }
}

/// ACT_TRAIN truncates the adjusted book cost to whole seconds before
/// its two-to-six-hour clamp. Practicing a known spell always takes one hour.
#[test]
fn tuition_uses_bn_integer_seconds_and_minimum_fee() {
    for (difficulty, intelligence, skill, expected) in [
        (0, 8, 0, 720_000),
        (2, 8, 0, 1_080_000),
        (2, 16, 5, 900_000),
        (2, 11, 3, 991_600),
        (8, 8, 0, 2_160_000),
    ] {
        assert_eq!(
            TeacherSpell::duration(difficulty, intelligence, skill, false),
            expected
        );
        assert_eq!(
            TeacherSpell::duration(difficulty, intelligence, skill, true),
            360_000
        );
    }
    assert_eq!(TrainingRoute::spell_price(false, 0, 0, false), 200);
    assert_eq!(TrainingRoute::spell_price(false, 0, 0, true), 100);
    assert_eq!(TrainingRoute::spell_price(false, 8, 5, true), 4000);
    assert_eq!(TrainingRoute::spell_price(true, 8, 5, false), 0);
}

/// Match a book from each school to the class a BN instructor reports.
/// Check raw grants separately from level caps, including the two mutations
/// which grant their own spell and have no physical teaching manual.
#[test]
fn class_grants_match_the_complete_magical_nights_pack() {
    let data = catalog();
    let cases = [
        (
            "ADVENTURER",
            "pocket_sand",
            Some("martial_note_pocket_sand"),
        ),
        ("BLADEMASTER", "iaido", Some("martial_note_iaido")),
        ("MAGUS", "magic_missile", Some("wizard_beginner")),
        ("ANIMIST", "bless", Some("priest_beginner")),
        ("BIOMANCER", "light_healing", Some("priest_beginner")),
        ("DRUID", "druid_rootstrike", Some("druid_spellbook")),
        ("EARTHSHAPER", "stonefist", Some("novice_earth_spellbook")),
        (
            "KELVINIST",
            "chilling_touch",
            Some("novice_kelvin_spellbook"),
        ),
        ("STORMSHAPER", "jolt", Some("novice_storm_spellbook")),
        ("TECHNOMANCER", "taze", Some("novice_techno_spellbook")),
        ("MANA_CRYST_MANA", "manatouched_crystal", None),
        ("MANA_SEEKER_BOLTS", "manatouched_seeker_bolts", None),
    ];
    let mut teacher = vec![json!({"id":"crystallize_mana","xp":0})];
    teacher.extend(cases.iter().map(|(_, id, _)| json!({"id":id,"xp":0})));
    let save = read(&books(Value::Array(teacher), json!([]))).unwrap();
    let w = opening(&save).unwrap();
    let offers = w.teachable_spells(1).unwrap();
    let class_of = |id: &str| offers.iter().find(|o| o.id == id).unwrap().class;
    assert_eq!(class_of("crystallize_mana"), None);
    assert!(data.spell_class_grants("NONE").is_none());
    for (class, subject, book) in cases {
        assert_eq!(class_of(subject), Some(class));
        let teaches = |id: &str| {
            data.item_definition(id)
                .is_some_and(|b| b.teaches_spells.iter().any(|s| s == subject))
        };
        if let Some(id) = book {
            assert!(teaches(id), "{id} should teach {subject}");
        } else {
            assert!(!data.item_ids().any(teaches), "{subject}");
        }
        assert!(data.spell_class_cancels(class).unwrap().is_empty());
        let grants = data.spell_class_grants(class).unwrap();
        let expected = match class {
            "ADVENTURER" | "BLADEMASTER" => vec![],
            "MANA_CRYST_MANA" => vec![(subject.into(), 5, 5)],
            "MANA_SEEKER_BOLTS" => vec![(subject.into(), 0, 18)],
            _ => vec![
                (format!("create_rune_{}", class.to_ascii_lowercase()), 1, 0),
                ("crystallize_mana".into(), 1, 0),
            ],
        };
        assert_eq!(grants.len(), expected.len(), "{class}");
        for (id, level, cap) in expected {
            assert_eq!(grants[&id], level, "{class} / {id}");
            let spell = data.spell(&id).unwrap();
            assert!(spell.supported() && spell.rules.is_some(), "{id}");
            assert_eq!(spell.level_cap, cap, "{id}");
        }
    }
}

/// Try broken grant pairs, duplicate entries and invalid cancellation
/// names before loading the same pack with a valid non-castable grant.
#[test]
fn class_data_is_checked_before_teacher_rules_become_visible() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods/MagicalNights");
    let mut data = Catalog::from_json(
        &json!([
            {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2},
            {"type":"SPELL","id":"taught","spell_class":"EXAMPLE","effect":"target_attack",
             "valid_targets":["hostile"],"min_damage":1},
            {"type":"SPELL","id":"ritual","effect":"unavailable"}
        ])
        .to_string(),
    )
    .unwrap();
    assert!(data.enable_spell_teachers(&root).is_err());
    data.enable_spell_progression(&root).unwrap();
    let files = Files::new();
    let traits = files.0.join("traits");
    fs::create_dir(&traits).unwrap();
    let write = |spells: Value, cancels: Value| {
        let row =
            json!({"type":"mutation","id":"EXAMPLE","spells_learned":spells,"cancels":cancels});
        fs::write(traits.join("classes.json"), row.to_string()).unwrap();
    };
    for (grants, cancels) in [
        (json!([["missing", 1]]), json!([])),
        (json!([["ritual", -1]]), json!([])),
        (json!([["ritual", 256]]), json!([])),
        (json!([["ritual", 1], ["ritual", 2]]), json!([])),
        (json!([]), json!(["bad\nname"])),
        (json!([]), json!(["OTHER", "OTHER"])),
    ] {
        write(grants, cancels);
        assert!(data.enable_spell_teachers(&files.0).is_err());
        assert!(!data.spell_teachers_enabled());
        assert!(data.spell_class_grants("EXAMPLE").is_none());
    }
    write(json!([["ritual", 1]]), json!(["OTHER"]));
    data.enable_spell_teachers(&files.0).unwrap();
    assert!(data.spell_teachers_enabled());
    assert!(!data.spell("ritual").unwrap().supported());
    assert_eq!(data.spell_class_grants("EXAMPLE").unwrap()["ritual"], 1);
    assert!(data
        .spell_class_cancels("EXAMPLE")
        .unwrap()
        .contains("OTHER"));
    assert!(data.enable_spell_teachers(&files.0).is_err());
}

fn class_source() -> Files {
    let files = books(json!([{"id":"phase_door","xp":0}]), json!([]));
    edit_native(&files, "test.sav", |row| {
        let player = &mut row["player"];
        player["traits"] = json!(["MAGUS", "ANIMIST"]);
        player["mutations"] = json!({"MAGUS":{}, "KELVINIST":{}});
    });
    files
}

fn check_classes(world: &World<'_>) {
    let classes = world.spell_classes().unwrap();
    assert_eq!(classes.len(), 3);
    for id in ["MAGUS", "ANIMIST", "KELVINIST"] {
        assert!(world.has_mutation(id) && classes.contains(id), "{id}");
    }
    assert_eq!(world.known_spells().count(), 0);
    assert_eq!(world.teachable_spells(1).unwrap()[0].id, "phase_door");
}

/// An existing class must be visible before enrollment. Reload without
/// the BN files, then try forging an additional class in either saved copy.
#[test]
fn standalone_classes_survive_without_enabling_extra_mutation_branches() {
    let files = class_source();
    assert!(catalog().mutation("MAGUS").is_none());
    let save = read(&files).unwrap();
    let mut source = serde_json::to_value(&save).unwrap();
    assert_eq!(
        source["progress"]["spell_classes"],
        json!(["ANIMIST", "KELVINIST", "MAGUS"])
    );
    let legacy = serde_json::to_value(files.load().unwrap()).unwrap();
    assert!(legacy["progress"].get("spell_classes").is_none());
    drop(files);
    let first = opening(&save).unwrap();
    check_classes(&first);
    let mut stored: Value = serde_json::from_slice(&bytes(&first)).unwrap();
    let mut restored = opening(&save).unwrap();
    restored
        .restore_snapshot(
            &serde_json::from_value(stored.clone()).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    check_classes(&restored);
    assert_eq!(bytes(&first), bytes(&restored));
    stored["mutations"]["spell_classes"] = json!(["ANIMIST", "DRUID", "KELVINIST", "MAGUS"]);
    let mut fresh = opening(&save).unwrap();
    assert!(fresh
        .restore_snapshot(&serde_json::from_value(stored).unwrap(), |_| unreachable!())
        .is_err());
    source["progress"]["spell_classes"] = json!(["STRONGBACK"]);
    assert!(opening(&serde_json::from_value(source).unwrap()).is_err());
}

/// A full mod overlay already contains the class branches. Preserve the
/// normal base and acquired records without adding a second class record.
#[test]
fn explicit_mod_keeps_native_class_mutations_in_the_normal_index() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods");
    let index = crt_core::mods::ModIndex::discover(&root).unwrap();
    let mut data = index
        .resolve(&["MagicalNights"])
        .unwrap()
        .load_for_mission()
        .unwrap();
    let pack = root.join("MagicalNights");
    data.enable_spell_effects(&pack).unwrap();
    let total = data.mutations().len();
    assert!(data.mutation("MAGUS").is_some());
    data.enable_spell_teachers(&pack).unwrap();
    assert_eq!(data.mutations().len(), total);
    let files = class_source();
    let save = BnSave::load_world(&files.0.join("test.sav"), &data).unwrap();
    let stored = serde_json::to_value(&save).unwrap();
    assert!(stored["progress"].get("spell_classes").is_none());
    assert_eq!(stored["progress"]["mutations"], json!(["KELVINIST"]));
    assert!(save.profile().traits.contains("MAGUS"));
    let w = open_with(&save, &data).unwrap();
    check_classes(&w);
    let mut copy = open_with(&save, &data).unwrap();
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&copy), bytes(&w));
}

#[path = "class_lessons.rs"]
mod class_lessons;
#[path = "spell_import.rs"]
mod spell_import;
#[path = "spell_lessons.rs"]
mod spell_lessons;
