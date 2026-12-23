//! Run the approved module on a survivor with real combat, magic, gear,
//! mutation progression and interruptible activities enabled together.
use super::*;
use crt_core::{
    crafting::{ItemWork, RecipeCatalog},
    DamageType, Posture,
};

pub(super) fn equipped(traits: &[&str]) -> World<'static> {
    let mut w = roster(false);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_magic(10, &[]).unwrap();
    w.enable_mutations(traits).unwrap();
    w.enable_mutation_progression().unwrap();
    w.enable_mobility(0).unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_martial_arts(0, &[]).unwrap();
    for name in ["manual_karate", "rock"] {
        w.give_starting_item(data().item_kind(name).unwrap())
            .unwrap();
    }
    w
}

pub(super) fn restore(traits: &[&str], value: Value) -> World<'static> {
    let mut w = equipped(traits);
    w.restore_snapshot(
        &serde_json::from_value(value.clone()).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!(save(&w), value);
    w
}
pub(super) fn refuse(traits: &[&str], value: Value) {
    let mut w = equipped(traits);
    let before = save(&w);
    assert!(w
        .restore_snapshot(&serde_json::from_value(value).unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(save(&w), before);
}

pub(super) fn trained(traits: &[&str]) -> World<'static> {
    let mut state = save(&equipped(traits));
    for m in state["zones"][0]["monsters"].as_array_mut().unwrap() {
        m["hp"] = json!(1);
    }
    train_against_pair(restore(traits, state))
}

pub(super) fn train_against_pair(mut w: World<'static>) -> World<'static> {
    for d in [Direction::West, Direction::NorthEast] {
        let kills = w.kills();
        for _ in 0..10 {
            w.apply(Action::Step(d));
            if w.kills() > kills {
                break;
            }
        }
    }
    assert_eq!(w.lua_rpg().unwrap().level, 10);
    w
}
pub(super) fn promote(w: &mut World, base: i32, row: i32) {
    w.lua_use_device(1, &[1, base]).unwrap();
    w.lua_use_device(1, &[2, row]).unwrap();
}

/// Promote a mage, replenish mana and reload above the original ceiling.
/// A forged cap, remainder or trait rule must fail before replacing the world.
#[test]
fn mana_tracks_stats_and_class_including_abandonment() {
    let mut w = trained(&[]);
    assert_eq!((w.mana(), w.max_mana()), (1200, 1200));
    w.lua_use_device(1, &[1, 2]).unwrap();
    assert_eq!((w.mana(), w.max_mana()), (1200, 2700));
    let before_light = w.light_at(w.player());
    w.lua_use_device(1, &[2, 1]).unwrap();
    assert_eq!(w.lua_rpg().unwrap().class.as_deref(), Some("RPG_MYSTIC"));
    assert_eq!((w.mana(), w.max_mana()), (1200, 4400));
    // Both arm entries require powered=true in Character::active_light.
    assert_eq!(w.light_at(w.player()), before_light);
    let mut split = w.clone();
    w.advance_time(48_000).unwrap();
    split.advance_time(5333).unwrap();
    let mut split = restore(&[], save(&split));
    split.advance_time(42_667).unwrap();
    assert_eq!(w.mana(), 1310);
    assert_eq!(save(&split)["magic"], save(&w)["magic"]);
    let good = save(&w);
    let mut w = restore(&[], good.clone());
    for (field, bad) in [("mana", json!(4401)), ("remainder", json!(28_800_000))] {
        let mut tampered = good.clone();
        tampered["magic"][field] = bad;
        refuse(&[], tampered);
    }
    let mut bad = good.clone();
    let text = &mut bad["lua_storage"][ID]["avatar"]["text"];
    let mut progress: Value = serde_json::from_str(text.as_str().unwrap()).unwrap();
    progress.as_object_mut().unwrap().remove("trait_rules");
    *text = json!(progress.to_string());
    refuse(&[], bad);
    w.lua_use_device(1, &[2, 1]).unwrap();
    assert_eq!((w.mana(), w.max_mana()), (800, 800));
    assert_eq!(save(&w)["magic"]["remainder"], 0);
    restore(&[], save(&w));
}

/// Time a real item read and a martial chapter. FASTREADER and Scholar
/// multiply, while a complexity deficit is charged after both modifiers.
#[test]
fn scholar_reads_shorter_chapters_without_changing_skill_gates() {
    let traits = ["FASTREADER"];
    let mut w = trained(&traits);
    promote(&mut w, 2, 2);
    assert_eq!(w.max_mana(), 2800);
    assert_eq!(w.reading_minute(0), 1200);
    assert_eq!(w.reading_minute(20), 1400);
    let recipes = RecipeCatalog::from_json(
        &json!([
            {"type":"GENERIC","id":"manual_karate","book_data":{"time":2,"intelligence":20}}
        ])
        .to_string(),
    )
    .unwrap();
    let report = w.item_work(&recipes, 2, ItemWork::Study).unwrap();
    assert_eq!(report.moves, 2800);
    assert!(report.completed);
    let before = w.elapsed_moves();
    let minutes = data()
        .item_definition("manual_karate")
        .unwrap()
        .study_minutes
        .unwrap_or(10);
    assert!(w.study_martial_manual(2).unwrap());
    assert_eq!(w.elapsed_moves() - before, u64::from(minutes) * 1200);
    w.lua_use_device(1, &[2, 1]).unwrap();
    let mut bad = save(&w);
    bad["arts"]["study_moves"]["manual_karate"] = json!(1);
    refuse(&traits, bad);
    restore(&traits, save(&w));
}

/// An interrupted project keeps raw work and fractional progress at the
/// previous rate. Check both split intervals and abandoning mid-recipe.
#[test]
fn craftsman_saves_fractional_work_and_spends_each_input_once() {
    let traits = ["PAWS"];
    let mut w = trained(&traits);
    promote(&mut w, 4, 2);
    assert_eq!(w.skill("fabrication"), 5);
    assert_eq!(w.craft_bonus_dice("fabrication"), 4);
    assert_eq!(w.craft_bonus_dice("electronics"), 2);
    assert_eq!(w.craft_bonus_dice("melee"), 0);
    let recipes=RecipeCatalog::from_json(&json!([
        {"type":"recipe","result":"rag","time":140,"skill_used":"fabrication","components":[[["rock",1]]]}
    ]).to_string()).unwrap();
    assert_eq!(w.craft_preview(&recipes, "rag", 1).unwrap().moves, 100);
    let mut whole = w.clone();
    let report = whole.craft(&recipes, "rag", 1).unwrap();
    assert!(report.completed);
    assert_eq!(report.moves, 100);
    for _ in 0..3 {
        assert!(!w.craft_for(&recipes, "rag", 1, 1).unwrap().completed);
    }
    assert!(w.instance(3).is_some());
    let mut bad = save(&w);
    bad["inventory"]["craft"]["adjustment"] = json!(999999);
    refuse(&traits, bad);
    let mut split = restore(&traits, save(&w));
    assert_eq!(split.craft_remaining(split.current_craft().unwrap()), 97);
    let report = split.craft(&recipes, "rag", 1).unwrap();
    assert_eq!(report.moves, 97);
    assert!(report.completed);
    assert!(split.instance(3).is_none());
    assert_eq!(whole.elapsed_moves(), split.elapsed_moves());
    w.lua_use_device(1, &[2, 1]).unwrap();
    let mut w = restore(&traits, save(&w));
    assert_eq!(w.craft_remaining(w.current_craft().unwrap()), 136);
    assert_eq!(w.craft(&recipes, "rag", 1).unwrap().moves, 136);
    assert!(w.current_craft().is_none());
}

/// Compare local hearing and visibility after promotion and removal. Noise
/// strength elsewhere is independent of the avatar's two hearing bonuses.
#[test]
fn assassin_hearing_and_posture_are_local_to_the_avatar() {
    let traits = ["GOODHEARING"];
    let mut w = trained(&traits);
    promote(&mut w, 3, 2);
    assert_eq!(w.survivor_visibility(), 99);
    w.set_posture(Posture::Crouching).unwrap();
    assert_eq!(w.survivor_visibility(), 69);
    w.set_posture(Posture::Prone).unwrap();
    assert_eq!(w.survivor_visibility(), 49);
    let player = w.player();
    w.emit_sound(player, 100).unwrap();
    assert_eq!(w.sound_at(player), 195);
    assert!(w.sound_at(pos(3, 0)) < 100);
    let mut w = restore(&traits, save(&w));
    w.lua_use_device(1, &[2, 1]).unwrap();
    assert_eq!(w.survivor_visibility(), 50);
    assert_eq!(w.mutation_modifiers().hearing_modifier, 1.5);
}

/// Exercise all four physical channels and an actual incoming swing. Class
/// armor does not shield corrosive damage or survive class removal.
#[test]
fn guardian_uses_only_physical_armor_in_real_combat() {
    let mut w = trained(&[]);
    promote(&mut w, 1, 2);
    for kind in [
        DamageType::Bash,
        DamageType::Cut,
        DamageType::Stab,
        DamageType::Bullet,
    ] {
        assert_eq!(w.mutation_physical_armor(kind), 4);
    }
    assert_eq!(w.mutation_physical_armor(DamageType::Acid), 0);
    let mut plain = w.clone();
    plain.lua_use_device(1, &[2, 1]).unwrap();
    assert_eq!(plain.mutation_physical_armor(DamageType::Bash), 0);
    w.spawn_zombie(
        pos(2, 1),
        ZombieStats {
            hp: 100,
            speed: 100,
            vision_night: 5,
            melee_dice: 6,
            melee_dice_sides: 2,
            attack_cost: 100,
        },
    )
    .unwrap();
    for _ in 0..20 {
        w.apply(Action::Wait);
        if let Some(damage) = w.combat_report().and_then(|r| {
            r.attacks
                .iter()
                .flat_map(|a| &a.damage)
                .find(|d| d.kind == DamageType::Bash)
        }) {
            assert_eq!(damage.blocked, 4);
            assert_eq!(damage.dealt, damage.raw - 4);
            return;
        }
    }
    panic!("expected a physical attack");
}

/// A recruit's first kill shares an exact half and raises the avatar's
/// intelligence. Only the avatar gets the class reserve, including on load.
#[test]
fn companion_xp_changes_the_mages_ceiling_without_refilling_it() {
    let setup = || {
        let mut w = roster(true);
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_magic(10, &[]).unwrap();
        w
    };
    let mut state = save(&setup());
    state["zones"][0]["monsters"][0]["hp"] = json!(100);
    let mut w = setup();
    w.restore_snapshot(&serde_json::from_value(state).unwrap(), |_| unreachable!())
        .unwrap();
    w.lua_use_device(1, &[1, 2]).unwrap();
    assert_eq!((w.max_mana(), w.mana()), (2200, 1200));
    w.interact_npc(1, crt_core::community::NpcAction::Follow)
        .unwrap();
    w.advance_time(2000).unwrap();
    let avatar = w.lua_rpg().unwrap();
    assert_eq!((avatar.xp, avatar.half_xp, avatar.level), (30, true, 2));
    assert_eq!(w.npc(1).unwrap().rpg.unwrap().xp, 61);
    assert_eq!(w.max_mana(), 2300);
    assert!(w.mana() < 1205);
    let mut loaded = setup();
    loaded
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(loaded.max_mana(), 2300);
    assert_eq!(save(&loaded), save(&w));
}

/// A negative initial mutation reduces the reserve before turn one. The
/// legacy rule retains the unmodified starting mana and the previous menu.
#[test]
fn old_prestige_sessions_and_reduced_starting_caps_are_distinct() {
    let mut w = equipped(&["PRED3"]);
    assert_eq!((w.mana(), w.max_mana()), (1100, 1100));
    let mut fresh = restore(&["PRED3"], save(&w));
    fresh.lua_use_device(1, &[1, 2]).unwrap();
    assert_eq!((fresh.mana(), fresh.max_mana()), (1100, 2100));
    w.use_legacy_rpg_traits().unwrap();
    assert_eq!((w.mana(), w.max_mana()), (1200, 1200));
    w.lua_use_device(1, &[1, 2]).unwrap();
    assert_eq!(w.max_mana(), 1200);
    let menu = w.lua_use_device(1, &[1]).unwrap().unwrap();
    assert!(menu.options[&1].0.contains("Mystic"));
    assert!(w.lua_rpg().unwrap().trait_rules.is_none());
    refuse(&["PRED3"], save(&w));
    let mut legacy = equipped(&["PRED3"]);
    legacy.use_legacy_rpg_traits().unwrap();
    legacy
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(save(&legacy), save(&w));
}

/// Verify a real garment still absorbs damage above Guardian's four points.
/// Keep individual covered and uncovered blows visible in the combat log.
#[test]
fn guardian_keeps_the_worn_armor_layer() {
    let mut w = trained(&[]);
    promote(&mut w, 1, 2);
    let jacket = w.place_single_by_id(pos(2, 1), "hoodie").unwrap();
    w.apply(Action::Pickup(jacket));
    w.apply(Action::ToggleInstance(jacket));
    assert_eq!(w.armor_instance(), Some(jacket));
    let mut w = restore(&[], save(&w));
    w.spawn_zombie(
        pos(2, 1),
        ZombieStats {
            hp: 100,
            speed: 100,
            vision_night: 5,
            melee_dice: 9,
            melee_dice_sides: 1,
            attack_cost: 100,
        },
    )
    .unwrap();
    for _ in 0..40 {
        w.apply(Action::Wait);
        if let Some(row) = w.combat_report().and_then(|r| {
            r.attacks
                .iter()
                .flat_map(|a| &a.damage)
                .find(|d| d.kind == DamageType::Bash && d.blocked > 4)
        }) {
            assert_eq!((row.raw, row.blocked, row.dealt), (9, 7, 2));
            return;
        }
    }
    panic!("the covered torso or arms should block a hit");
}

/// A permanent mutation and its menu entry describe one trait in BN.
/// Selecting that same class must leave hearing and footstep volume unchanged.
#[test]
fn a_class_already_in_the_mutation_set_is_applied_only_once() {
    let mut w = trained(&["RPG_ASSASSIN"]);
    let before = w.mutation_effects();
    let hearing = w.mutation_modifiers().hearing_modifier;
    promote(&mut w, 3, 2);
    assert_eq!(w.lua_rpg().unwrap().class.as_deref(), Some("RPG_ASSASSIN"));
    assert_eq!(w.mutation_effects(), before);
    assert_eq!(w.mutation_modifiers().hearing_modifier, hearing);
}

/// Combine positive, negative and per-type whole-body resistances with
/// Guardian. An explicit bash entry replaces the fallback on its own layer.
#[test]
fn guardian_adds_natural_resistances_before_clamping() {
    for (trait_id, bash, cut) in [
        ("THICKSKIN", 6, 6),
        ("THINSKIN", 2, 2),
        ("CHITIN_FUR2", 14, 11),
    ] {
        let mut w = trained(&[trait_id]);
        promote(&mut w, 1, 2);
        assert_eq!(w.mutation_physical_armor(DamageType::Bash), bash);
        assert_eq!(w.mutation_physical_armor(DamageType::Cut), cut);
        assert_eq!(w.mutation_physical_armor(DamageType::Acid), 0);
    }
}

/// What: the class armor in a game with the natural body. Why: the RPG rules
/// and the mutation armor read the same record, so one hit must not lose the
/// four points twice. How: a Guardian takes a bashing blow.
#[test]
fn rpg_rules_do_not_add_armor_twice() {
    let new = || {
        let mut w = roster(false);
        w.enable_wave(crt_core::Wave::CURRENT).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_magic(10, &[]).unwrap();
        w.enable_mutations(&[]).unwrap();
        w.enable_mutation_progression().unwrap();
        w.enable_mobility(0).unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w.enable_martial_arts(0, &[]).unwrap();
        w
    };
    let mut state = save(&new());
    for m in state["zones"][0]["monsters"].as_array_mut().unwrap() {
        m["hp"] = json!(1);
    }
    let mut w = new();
    w.restore_snapshot(
        &serde_json::from_value(state).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    let mut w = train_against_pair(w);
    promote(&mut w, 1, 2);
    assert!(w.natural_body());
    assert_eq!(
        w.mutation_resistance(crt_core::BodySite::Torso, DamageType::Bash),
        4.
    );
    w.spawn_zombie(
        pos(2, 1),
        ZombieStats {
            hp: 100,
            speed: 100,
            vision_night: 5,
            melee_dice: 9,
            melee_dice_sides: 1,
            attack_cost: 100,
        },
    )
    .unwrap();
    for _ in 0..40 {
        w.apply(Action::Wait);
        if let Some(row) = w.combat_report().and_then(|r| {
            r.attacks
                .iter()
                .flat_map(|a| &a.damage)
                .find(|d| d.kind == DamageType::Bash)
        }) {
            assert_eq!((row.raw, row.blocked, row.dealt), (9, 4, 5));
            return;
        }
    }
    panic!("expected a physical attack");
}
