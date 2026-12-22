//! Native activities are optional. Once stored in a CRT save they must
//! instead match the source instructor, spell rules and student exactly.
use super::*;
use crt_core::Action;

fn activity(total: u32, teacher: i32) -> Value {
    json!({
        "type":"ACT_TRAIN", "index":teacher, "name":"phase_door", "actor":null,
        "moves_total":total, "moves_left":21, "values":[1]
    })
}

/// A whole-second duration within the two-to-six hour range can still
/// be wrong. Preserve the actual skill, teacher and unrelated quest.
#[test]
fn native_spell_omits_only_the_mismatched_activity() {
    let files = books(json!([{"id":"phase_door","xp":0}]), json!([]));
    edit_native(&files, "test.sav", |s| {
        let p = &mut s["player"];
        p["int_max"] = json!(16);
        p["skills"] = json!({"spellcraft":{"level":5}});
        p["backlog"] = json!([activity(900_000, 2)]);
    });
    edit_native(&files, "o.-1.-1", |o| {
        o["npcs"][0]["abs_pos"] = json!([-10, -7, 0]);
    });
    for bad in [
        activity(899_900, 2),
        activity(900_100, 2),
        activity(900_000, 99),
    ] {
        edit_native(&files, "test.sav", |s| s["player"]["activity"] = bad);
        let save = read(&files).unwrap();
        assert!(save.native_lesson().is_none());
        assert!(save
            .warnings()
            .iter()
            .any(|w| w.contains("unsupported BN lesson")));
        let mut w = opening(&save).unwrap();
        w.enable_native_training(&save).unwrap();
        assert!(w.pending_lesson(1).is_none());
        assert_eq!(w.skill("spellcraft"), 5);
        assert_eq!(w.mana(), 613);
        assert_eq!(
            w.npc(1).unwrap().quests().next().unwrap().status,
            QuestStatus::Active
        );
    }
    edit_native(&files, "test.sav", |s| {
        s["player"]["activity"] = json!({"type":"ACT_NULL"});
    });
    let save = read(&files).unwrap();
    assert!(save.native_lesson().unwrap().paused);
    let mut w = opening(&save).unwrap();
    w.enable_native_training(&save).unwrap();
    assert_eq!(w.pending_lesson(1).unwrap().remaining(), 21);
    assert!(w.teachable_spells(1).is_none());
    let mut edited = serde_json::to_value(&save).unwrap();
    edited["native_lesson"]["total"] = json!(900_100);
    let forged: BnSave = serde_json::from_value(edited).unwrap();
    let mut fresh = opening(&forged).unwrap();
    let before = bytes(&fresh);
    assert!(fresh.enable_native_training(&forged).is_err());
    assert_eq!(bytes(&fresh), before);
}

fn custom_classes() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let pack = root.join("mods/MagicalNights");
        let mut data = Catalog::load_for_mission(&root.join("json")).unwrap();
        data.load_spells(&pack.join("Spells")).unwrap();
        data.enable_spell_effects(&pack).unwrap();
        let files = Files::new();
        let traits = files.0.join("traits");
        fs::create_dir(&traits).unwrap();
        fs::write(
            traits.join("classes.json"),
            json!([
                {"type":"mutation","id":"MAGUS","cancels":["ANIMIST","DEFT"]},
                {"type":"mutation","id":"ANIMIST"},
                {"type":"mutation","id":"KELVINIST","cancels":["MAGUS"]}
            ])
            .to_string(),
        )
        .unwrap();
        data.enable_spell_teachers(&files.0).unwrap();
        data
    })
}

/// A custom class can require confirmation or cancel an existing class
/// in either direction. Only an eligible known spell can resume unaided.
#[test]
fn native_spell_checks_the_same_class_conflicts_as_the_menu() {
    let data = custom_classes();
    let files = books(json!([{"id":"phase_door","xp":4881}]), json!([]));
    for (known, traits, allowed) in [
        (false, json!([]), false),
        (false, json!(["MAGUS"]), true),
        (true, json!(["ANIMIST"]), false),
        (true, json!(["DEFT"]), false),
        (true, json!(["KELVINIST"]), false),
        (true, json!([]), true),
    ] {
        edit_native(&files, "test.sav", |s| {
            let p = &mut s["player"];
            p["traits"] = traits;
            p["magic"]["spellbook"] = if known {
                json!([{"id":"phase_door","xp":0}])
            } else {
                json!([])
            };
            p["activity"] = activity(if known { 360_000 } else { 1_080_000 }, 2);
        });
        let save = BnSave::load_world(&files.0.join("test.sav"), data).unwrap();
        assert_eq!(save.native_lesson().is_some(), allowed);
        let mut w = open_with(&save, data).unwrap();
        assert_eq!(w.teachable_spells(1).unwrap().len(), usize::from(allowed));
        w.enable_native_training(&save).unwrap();
        assert_eq!(w.pending_lesson(1).is_some(), allowed);
    }
}

/// Replay a paid lesson with an opposing class or inborn trait in every
/// copy of the starting character. Reject the enrollment without charging.
#[test]
fn paid_spell_rechecks_class_conflicts_during_replay() {
    let data = custom_classes();
    let files = books(
        json!([{"id":"phase_door","xp":4881}]),
        json!([{"id":"phase_door","xp":0}]),
    );
    edit_native(&files, "o.-1.-1", |o| {
        let npc = &mut o["npcs"][0];
        npc["chatbin"] = json!({"first_topic":"TALK_REFUGEE_Uyen_1","missions_assigned":[7]});
        npc["op_of_u"] = json!({"owed":5000});
    });
    let open = || {
        let save = BnSave::load_world(&files.0.join("test.sav"), data).unwrap();
        let mut w = open_with(&save, data).unwrap();
        w.enable_scripted_rewards().unwrap();
        w.enable_companion_rewards(Some(&save)).unwrap();
        w.enable_private_training().unwrap();
        w
    };
    let mut w = open();
    w.interact_npc(
        1,
        NpcAction::PrivateSpell {
            spell: "phase_door".into(),
        },
    )
    .unwrap();
    assert!(w.pending_lesson(1).is_some());
    let mut control = open();
    control
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&control), bytes(&w));

    for conflict in ["KELVINIST", "DEFT"] {
        edit_native(&files, "test.sav", |s| {
            s["player"]["traits"] = json!([conflict])
        });
        let mut opponent = open();
        assert!(opponent.teachable_spells(1).unwrap().is_empty());
        let before = bytes(&opponent);
        let source: Value = serde_json::from_slice(&before).unwrap();
        let mut forged: Value = serde_json::from_slice(&bytes(&w)).unwrap();
        forged["mutations"] = source["mutations"].clone();
        forged["training"]["traits"] = source["training"]["traits"].clone();
        forged["community"]["events"]["spell_training"]["classes"] =
            source["community"]["events"]["spell_training"]["classes"].clone();
        let error = opponent
            .restore_snapshot(&serde_json::from_value(forged).unwrap(), |_| unreachable!())
            .unwrap_err();
        assert!(
            format!("{error:#}").contains("unavailable spell class"),
            "{error:#}"
        );
        assert_eq!(bytes(&opponent), before);
    }
}

/// BN only grants the class spells when a new class is acquired. An
/// existing Magus who forgot both cantrips learns only the chosen spell.
#[test]
fn existing_class_does_not_reteach_missing_grants() {
    let files = books(json!([{"id":"phase_door","xp":0}]), json!([]));
    edit_native(&files, "test.sav", |s| {
        s["player"]["mutations"] = json!({"MAGUS":{}});
        s["player"]["activity"] = activity(1_080_000, 2);
    });
    let save = read(&files).unwrap();
    drop(files);
    let open = || {
        let mut w = opening(&save).unwrap();
        w.enable_native_training(&save).unwrap();
        w
    };
    let mut w = open();
    assert!(w.has_mutation("MAGUS"));
    assert_eq!(w.known_spells().count(), 0);
    w.interact_npc(1, NpcAction::ResumeLesson).unwrap();
    let mut resumed = open();
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&resumed), bytes(&w));
    assert_eq!(resumed.known_spells().count(), 1);
    assert_eq!(resumed.spell_progress("phase_door").unwrap().xp, 0);
    assert!(resumed.inactive_class_spells().is_none());
}

/// The spell that burns the eyes conjures a scar over them. BN saves the worn
/// scar with its remaining turns. Import one, and the survivor sees only the
/// next square until it disappears, also after a reload.
#[test]
fn an_imported_overcharge_burn_blinds_until_it_disappears() {
    let files = books(json!([]), json!([]));
    let open = |worn: Value| {
        edit_native(&files, "test.sav", |s| s["player"]["worn"] = worn);
        opening(&read(&files).unwrap()).unwrap()
    };
    let far = |w: &World| {
        let p = w.player();
        Point { x: p.x + 2, y: p.y }
    };
    let healthy = open(json!([{"typeid":"backpack"}]));
    assert!(healthy.can_see(far(&healthy)));
    let first = open(json!([
        {"typeid":"backpack"},
        {"typeid":"overcharge_burn_scar","item_tags":["ETHEREAL_ITEM"],"item_vars":{"ethereal":"4"}}
    ]));
    let mut w = first.clone();
    let mut items = w.instances();
    let scar = items.find(|it| w.item_id(it.kind) == "overcharge_burn_scar");
    let scar = scar.unwrap().id;
    drop(items);
    assert_eq!(w.conjured_seconds(scar), Some(4));
    for left in (1..=4).rev() {
        assert_eq!(w.conjured_seconds(scar), Some(left));
        assert!(!w.can_see(far(&w)), "{left}");
        let mut copy = first.clone();
        copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(bytes(&copy), bytes(&w));
        assert!(!copy.can_see(far(&copy)), "{left}");
        w = copy;
        w.advance_time(100).unwrap();
    }
    assert!(w.instance(scar).is_none());
    assert!(w.can_see(far(&w)));
}

/// A monster can carry a conjured shield in a BN save. It has no id until the
/// monster dies and drops it. Let a zombie bleed to death, put its shield on
/// and block a self-hit in the shield's last turns. The game must load, but
/// not over an import where the shield has turns left.
#[test]
fn a_dropped_conjured_shield_can_vanish_after_its_block() {
    let files = books(json!([]), json!([{"id":"gravity_well","xp":200_000}]));
    let import = |turns: u32| {
        edit_native(&files, "test.sav", |s| {
            s["player"]["worn"] = json!([{"typeid":"backpack"}]);
            s["player"]["magic"]["mana"] = json!(1000);
            s["active_monsters"] = json!([{
                "typeid":"mon_zombie", "pos_abs":[-7,-6,0], "hp":1, "speed":73,
                "effects":{
                    "stunned":{"12":{"bp":"num_bp","eff_type":"stunned","duration":1000,"intensity":1}},
                    "bleed":{"12":{"bp":"num_bp","eff_type":"bleed","duration":1000,"intensity":3}}
                },
                "inv":[{"typeid":"shield_riot","item_tags":["ETHEREAL_ITEM"],
                    "item_vars":{"ethereal":turns.to_string()}}],
                "no_extra_death_drops":true
            }]);
        });
        let save = read(&files).unwrap();
        let data = catalog();
        let mut w = save.build_nearby(data).unwrap();
        w.import_bn_save(&save).unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        w.enable_weapon_attacks().unwrap();
        w.enable_lifecycle(81).unwrap();
        w.enable_vehicles(data.vehicle_catalog().unwrap(), save.calendar())
            .unwrap();
        save.populate_nearby(&mut w).unwrap();
        w.enable_martial_arts(0, &[]).unwrap();
        w.enable_martial_techniques().unwrap();
        w.enable_martial_selection().unwrap();
        w.enable_equipment_blocks().unwrap();
        w
    };
    let (fresh, longer) = (import(60), import(900));
    let mut w = fresh.clone();
    while !w.monsters().is_empty() {
        assert!(
            w.elapsed_moves() < 2000,
            "the zombie did not bleed to death"
        );
        w.advance_time(100).unwrap();
    }
    let mut items = w.instances();
    let shield = items.find(|it| w.item_id(it.kind) == "shield_riot");
    let shield = shield.unwrap().id;
    drop(items);
    w.apply(Action::Pickup(shield));
    if w.shield_instance().is_none() {
        w.apply(Action::ToggleInstance(shield));
    }
    assert_eq!(w.shield_instance(), Some(shield));
    let left = 60 * 100 - 1 - w.elapsed_moves();
    w.advance_time(u32::try_from(left).unwrap()).unwrap();
    assert_eq!(w.conjured_seconds(shield), Some(1));
    // The shield is on one arm, so only some of the hits meet it.
    let blocked = (0..60).find_map(|seed| {
        let mut w = w.clone();
        w.seed_combat(seed);
        let me = w.player();
        let cast = w.cast_spell("gravity_well", me).unwrap();
        let mut blocks = w.combat_report()?.attacks.iter().flat_map(|a| &a.block);
        let hit = cast.success && blocks.any(|b| b.id == shield);
        hit.then_some(w)
    });
    let w = blocked.expect("no cast met the shield");
    assert!(w.instance(shield).is_none());
    let saved = w.snapshot().unwrap();
    let mut copy = fresh;
    copy.restore_snapshot(&saved, |_| unreachable!()).unwrap();
    assert_eq!(bytes(&copy), bytes(&w));
    let mut copy = longer;
    let error = copy.restore_snapshot(&saved, |_| unreachable!());
    let error = format!("{:#}", error.unwrap_err());
    assert!(error.contains("invalid shield identity"), "{error}");
}

#[path = "spell_books.rs"]
mod spell_books;

#[path = "spell_study.rs"]
mod spell_study;
