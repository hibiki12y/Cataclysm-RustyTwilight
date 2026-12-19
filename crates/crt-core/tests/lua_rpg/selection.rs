//! Feed stable row numbers to the bundled Lua interface, then re-open it
//! against a fresh runtime and the saved physical device.
use super::*;
fn rows(w: &mut World) -> crt_core::mods::LuaMenu {
    let first = w.lua_use_device(1, &[]).unwrap().unwrap();
    let id = first
        .options
        .iter()
        .find(|(_, (label, _))| label.contains("Traits"))
        .unwrap()
        .0;
    w.lua_use_device(1, &[*id]).unwrap().unwrap()
}
pub(super) fn pick(w: &mut World, name: &str) {
    let index = rows(w)
        .options
        .into_iter()
        .find(|(_, (label, _))| label.contains(name))
        .unwrap()
        .0;
    let first = 2 + i32::from(w.lua_rpg().unwrap().points > 0);
    assert!(w.lua_use_device(1, &[first, index]).unwrap().is_none());
}
/// Confirm that the menu uses the original labels, rejects unavailable
/// rows at no cost and keeps a selected trait until a full reset.
#[test]
fn slot_and_reset_are_committed_only_by_the_original_menu() {
    let mut w = game();
    let first = rows(&mut w);
    assert_eq!(first.options.len(), 29);
    assert!(first.options[&1].0.contains("[Acrobat]"));
    assert!(first.options[&27].0.contains("[Vital Essence]"));
    assert!(first.options[&28].0.contains("No traits to reset"));
    assert!(first.options[&1].1.contains("dodge"));
    assert_eq!(first.options[&29].0, "← Back");
    let before = save(&w);
    pick(&mut w, "Vampiric");
    pick(&mut w, "Reset Traits");
    pick(&mut w, "← Back");
    assert_eq!(save(&w), before);
    pick(&mut w, "Efficient Metabolism");
    assert_eq!(w.elapsed_moves(), 100);
    assert!(w
        .lua_rpg()
        .unwrap()
        .has_rpg_trait("RPG_TRAIT_EFFICIENT_METABOLISM"));
    let menu = rows(&mut w);
    assert!(menu
        .options
        .values()
        .any(|(s, _)| s.contains("[Efficient Metabolism] (Owned)")));
    assert!(menu
        .options
        .values()
        .any(|(s, _)| s.contains("[Purifying Blood] (No slots available)")));
    let mut w = resume(&w);
    assert_eq!(rows(&mut w).options, menu.options);
    let before = save(&w);
    pick(&mut w, "Efficient Metabolism");
    pick(&mut w, "Purifying Blood");
    assert_eq!(save(&w), before);
    pick(&mut w, "Reset Traits");
    assert_eq!(w.lua_rpg().unwrap().selected_traits().count(), 0);
    assert_eq!(w.lua_rpg().unwrap().slots, 1);
    assert_eq!(w.damaged_soul_remaining(), 25_920_000 - 100);
    resume(&w);
}

use super::traits::{promote, refuse, restore, trained};
use crt_core::{BodyPart, InjuryKind};

pub(super) fn progress(save: &Value) -> Value {
    serde_json::from_str(save["lua_storage"][ID]["avatar"]["text"].as_str().unwrap()).unwrap()
}

/// Choose magical traits through two different class menus. Their original
/// eligibility must survive abandoning the class, but forged history must fail.
#[test]
fn a_later_class_change_keeps_the_original_trait_requirements() {
    let mut w = trained(&[]);
    w.lua_use_device(1, &[1, 2]).unwrap();
    pick(&mut w, "Mana Font");
    assert_eq!(w.max_mana(), 4162);
    w.lua_use_device(1, &[2, 1]).unwrap();
    pick(&mut w, "Arcane Battery");
    assert_eq!(w.max_mana(), 10887);
    pick(&mut w, "Efficient Metabolism");
    let e = w.mutation_effects();
    assert_eq!((e.metabolism_modifier, e.fatigue_modifier), (-0.4, -0.3));
    w.lua_use_device(1, &[2, 1]).unwrap();
    let mut w = restore(&[], save(&w));
    assert_eq!(w.max_mana(), 7150);
    let good = save(&w);
    for (field, bad) in [
        ("class", Value::Null),
        ("class", json!("RPG_WARRIOR")),
        ("id", json!("RPG_TRAIT_MANA_FONT")),
        ("level", json!(4)),
        ("assigned", json!([0, 0, 1, 0])),
        ("id", json!("RPG_UNKNOWN")),
    ] {
        let mut state = good.clone();
        let mut r = progress(&state);
        r["traits"][1][field] = bad;
        state["lua_storage"][ID]["avatar"]["text"] = json!(r.to_string());
        refuse(&[], state);
    }
    for (key, bad) in [
        ("traits", Value::Null),
        ("health_fraction", json!(100)),
        ("trait_rules", json!(0)),
    ] {
        let mut state = good.clone();
        let mut r = progress(&state);
        r[key] = bad;
        state["lua_storage"][ID]["avatar"]["text"] = json!(r.to_string());
        refuse(&[], state);
    }
    pick(&mut w, "Reset Traits");
    assert_eq!(w.max_mana(), 800);
    let r = w.lua_rpg().unwrap();
    assert_eq!((r.slots, r.points, r.xp), (3, 5, 10200));
    assert_eq!(r.selected_traits().count(), 0);
    assert_eq!(w.mutation_effects().metabolism_modifier, 0.);
    restore(&[], save(&w));
}

/// Test both stamina modifiers on a trained warrior. Reload above the old
/// maximum, reject excess stamina and clamp again when resetting all traits.
#[test]
fn stamina_regeneration_uses_the_same_maximum_as_restore() {
    let mut w = trained(&[]);
    w.lua_use_device(1, &[1, 1]).unwrap();
    let base = w.stamina_max();
    pick(&mut w, "[Tireless]");
    pick(&mut w, "Rapid Metabolism");
    assert_eq!(w.stamina_max(), base * 3 / 2);
    assert_eq!(w.mutation_effects().metabolism_modifier, 0.4);
    let before = w.survivor().unwrap().stamina;
    w.advance_time(100).unwrap();
    assert_eq!(
        w.survivor().unwrap().stamina - before,
        data().stamina_rules().regen * 5 / 2
    );
    w.advance_time(24000).unwrap();
    assert_eq!(w.survivor().unwrap().stamina, w.stamina_max());
    let mut bad = save(&w);
    bad["survivor"]["stamina"] = json!(w.stamina_max() + 1);
    refuse(&[], bad);
    let mut w = restore(&[], save(&w));
    pick(&mut w, "Reset Traits");
    assert_eq!(
        (w.stamina_max(), w.survivor().unwrap().stamina),
        (base, base)
    );
    restore(&[], save(&w));
}

/// Combine class and ordinary trait effects. A selected physical trait
/// must neither replace a natural branch nor appear in the purifier.
#[test]
fn selected_passives_apply_to_real_skills_combat_and_movement() {
    let mut w = trained(&[]);
    promote(&mut w, 3, 1);
    let base = w.load().capacity_mg;
    pick(&mut w, "[Acrobat]");
    pick(&mut w, "Lightweight Frame");
    pick(&mut w, "Blink Step");
    assert_eq!(w.mutation_effects().dodge_modifier, 8.);
    assert_eq!(w.movement_cost(100, false, false), 51);
    assert_eq!(w.load().capacity_mg, (base as f64 * 0.75).round() as u64);
    assert_eq!(w.mutations().count(), 0);
    restore(&[], save(&w));
    let mut w = trained(&[]);
    promote(&mut w, 1, 1);
    let before = w.attack_damage_for(None);
    pick(&mut w, "Iron Fists");
    assert!(w.attack_damage_for(None) > before);
    pick(&mut w, "Clotting Factor");
    for part in [BodyPart::ArmL, BodyPart::ArmR] {
        w.injure_with(part, 30, InjuryKind::Cut).unwrap();
        assert_eq!(w.injuries().unwrap().part(part).bleeding, 0);
    }
    w.injure_with(BodyPart::ArmR, 1, InjuryKind::Bite).unwrap();
    assert!(w.injuries().unwrap().part(BodyPart::ArmR).bitten);
    pick(&mut w, "Creature Harvester");
    assert_eq!(w.mutation_modifiers().butchering_quality, 40);
}

pub(super) fn periodic_start() -> World<'static> {
    let mut w = roster(false);
    w.enable_bionics(&["bio_power_storage"], 0).unwrap();
    w.enable_environment(Calendar::default(), 42).unwrap();
    w.enable_radiation(14).unwrap();
    w
}
pub(super) fn load_periodic(value: Value) -> World<'static> {
    let mut w = periodic_start();
    w.restore_snapshot(
        &serde_json::from_value(value.clone()).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!(save(&w), value);
    w
}

/// Three periodic traits share an exact clock with the ranger. Split one
/// five-minute interval across a save, then check both resource limits.
#[test]
fn each_periodic_trait_fires_once_even_on_the_reload_boundary() {
    let mut initial = save(&periodic_start());
    for m in initial["zones"][0]["monsters"].as_array_mut().unwrap() {
        m["hp"] = json!(1);
    }
    let mut w = load_periodic(initial);
    for d in [Direction::West, Direction::NorthEast] {
        w.apply(Action::Step(d));
    }
    promote(&mut w, 4, 1);
    for name in ["Bionic Symbiote", "Vital Essence", "Purifying Blood"] {
        pick(&mut w, name);
    }
    assert_eq!(w.lua_rpg().unwrap().selected_traits().count(), 3);
    w.advance_time(29999 - w.elapsed_moves() as u32).unwrap();
    assert_eq!(w.bionic_power_j(), 0);
    let mut split = load_periodic(save(&w));
    split.advance_time(1).unwrap();
    assert_eq!(
        split.bionic_power_j(),
        20000,
        "{:?}",
        split.lua_messages().collect::<Vec<_>>()
    );
    assert_eq!(split.exposure().unwrap().radiation, 9);
    assert_eq!(progress(&save(&split))["health_fraction"], 20);
    let mut split = load_periodic(save(&split));
    split.advance_time(120000).unwrap();
    w.advance_time(120001).unwrap();
    assert_eq!(split.bionic_power_j(), 100000);
    assert_eq!(split.exposure().unwrap().radiation, 0);
    assert_eq!(split.needs().unwrap().health, 1);
    assert_eq!(split.lua_rpg(), w.lua_rpg());
    assert_eq!(w.bionic_power_j(), split.bionic_power_j());
    assert_eq!(w.needs(), split.needs());
    split.advance_time(30000).unwrap();
    assert_eq!(split.bionic_power_j(), 100000);
    assert_eq!(progress(&save(&split))["health_fraction"], 20);
}

/// Strike a fresh 100 HP target while injured. The direct killer recovers
/// five HP on each damaged body part once, even after additional time.
#[test]
fn vampiric_kill_heals_each_injured_part_once() {
    let mut w = trained(&[]);
    promote(&mut w, 4, 1);
    pick(&mut w, "Vampiric");
    assert!(w.lua_rpg().unwrap().has_rpg_trait("RPG_TRAIT_VAMPIRIC"));
    check_vampiric_kill(w, 5);
}

pub(super) fn check_vampiric_kill(mut w: World, heal: u16) {
    w.spawn_zombie(
        pos(2, 1),
        ZombieStats {
            hp: 100,
            speed: 1,
            vision_night: 1,
            melee_dice: 1,
            melee_dice_sides: 1,
            attack_cost: 100,
        },
    )
    .unwrap();
    for p in [BodyPart::ArmL, BodyPart::LegL] {
        w.injure(p, 10).unwrap();
    }
    w.injure(BodyPart::ArmR, 500).unwrap();
    for _ in 0..128 {
        w.apply(Action::Step(Direction::West));
        if w.kills() == 3 {
            break;
        }
    }
    assert_eq!(w.kills(), 3);
    assert_eq!(
        w.lua_rpg().unwrap().xp,
        10210,
        "{:?}",
        w.lua_messages().collect::<Vec<_>>()
    );
    w.advance_time(100).unwrap();
    assert_eq!(w.injuries().unwrap().part(BodyPart::ArmR).hp, heal);
    for p in [BodyPart::ArmL, BodyPart::LegL] {
        let part = w.injuries().unwrap().part(p);
        assert_eq!(part.max_hp - part.hp, 10 - heal);
    }
}

/// A class-only campaign keeps its original rows and missing traits key.
/// Loading its snapshot into a new session must fail atomically.
#[test]
fn class_only_campaigns_do_not_gain_the_trait_menu() {
    let mut w = game();
    w.use_legacy_rpg_trait_selection().unwrap();
    let old = w.lua_use_device(1, &[]).unwrap().unwrap();
    assert_eq!(old.options.len(), 2);
    assert_eq!(old.options[&2].0, "Close");
    let state = save(&w);
    assert!(progress(&state).get("traits").is_none());
    let mut next = game();
    let before = save(&next);
    assert!(next
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(save(&next), before);
    next.use_legacy_rpg_trait_selection().unwrap();
    next.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(save(&next), state);
}

/// Sleep on a deployed mat with Tireless Worker after a reload. Both
/// sleepers recover fatigue at the trait rate, only the mat reduces more debt.
#[test]
fn tireless_workers_still_benefit_from_a_real_sleeping_mat() {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":[".....",".....","....."],"fill_ter":"t_dirt"}))
            .unwrap();
    let at = Point { x: 2, y: 1 };
    let mut w = World::new(spec.build(data()).unwrap(), at).unwrap();
    w.set_survivor(Survivor {
        strength: 10,
        ..Survivor::new(data())
    })
    .unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_needs().unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_traps(8).unwrap();
    w.enable_trap_deployment(data().recipe_catalog().unwrap())
        .unwrap();
    w.enable_trap_effects(8).unwrap();
    w.enable_lua(&data().start_lua(&[ID, "test_lua_hooks"]).unwrap())
        .unwrap();
    let mat = w
        .give_starting_item(data().item_kind("rollmat").unwrap())
        .unwrap();
    let mut resumed = w.clone();
    pick(&mut w, "Tireless Worker");
    assert!(w
        .lua_rpg()
        .unwrap()
        .has_rpg_trait("RPG_TRAIT_TIRELESS_WORKER"));
    assert_eq!(w.deploy_trap(at, mat, false).unwrap(), Some(at));
    w.advance_time(2 * 3600 * 100).unwrap();
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(save(&w), save(&resumed));
    let mut bare = w.clone();
    bare.disarm_trap(at).unwrap();
    let before = w.needs().unwrap().clone();
    assert!(before.fatigue >= 4 && before.sleep_deprivation > 33);
    for game in [&mut w, &mut resumed, &mut bare] {
        game.sleep(300 * 100).unwrap();
        let needs = game.needs().unwrap();
        let healed = before.fatigue - needs.fatigue;
        assert!((3..=4).contains(&healed));
        assert_eq!(
            before.sleep_deprivation - needs.sleep_deprivation,
            healed * 15 * (100 + game.bedding_bonus()) / 200
        );
    }
    assert_eq!(save(&w), save(&resumed));
    assert_eq!(w.needs().unwrap().fatigue, bare.needs().unwrap().fatigue);
    assert!(w.needs().unwrap().sleep_deprivation < bare.needs().unwrap().sleep_deprivation);
}

fn workshop() -> World<'static> {
    let mut w = traits::equipped(&[]);
    for item in [data().item_kind("still").unwrap(), crt_core::Item::Bandage] {
        w.give_starting_item(item).unwrap();
    }
    w
}
fn workshop_restore(value: Value) -> World<'static> {
    let mut w = workshop();
    w.restore_snapshot(
        &serde_json::from_value(value.clone()).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!(save(&w), value);
    w
}
fn workshop_veteran() -> World<'static> {
    let mut state = save(&workshop());
    for m in state["zones"][0]["monsters"].as_array_mut().unwrap() {
        m["hp"] = json!(1);
    }
    let mut w = workshop_restore(state);
    for d in [Direction::West, Direction::NorthEast] {
        let before = w.kills();
        for _ in 0..10 {
            w.apply(Action::Step(d));
            if w.kills() > before {
                break;
            }
        }
    }
    assert_eq!(w.lua_rpg().unwrap().level, 10);
    w
}

/// Install an actual still in partial intervals. Previously credited work
/// survives both reloading and resetting traits while the job is paused.
#[test]
fn construction_carried_work_is_not_a_permanent_speed_bonus() {
    let mut w = workshop_veteran();
    promote(&mut w, 3, 1);
    pick(&mut w, "Master Craftsman");
    let p = pos(3, 0);
    let id = "constr_still";
    let skills = w.training().unwrap().skills.clone();
    let recipes = crt_core::crafting::RecipeCatalog::from_json("[]").unwrap();
    let plan = w.construction_preview(p, id, &skills, &recipes).unwrap();
    assert_eq!(plan.moves, 5000);
    let mut whole = w.clone();
    assert_eq!(
        whole.construct(p, id, &skills, &recipes).unwrap().moves,
        5000
    );
    for n in [1, 1, 1, 507] {
        assert_eq!(
            w.construct_for(p, id, &skills, &recipes, n).unwrap().moves,
            n
        );
    }
    let mut w = workshop_restore(save(&w));
    assert_eq!(w.construction_remaining(w.current_build().unwrap()), 4490);
    let mut bad = save(&w);
    bad["mobility"]["job"]["bonus"] = json!(10201);
    assert!(workshop()
        .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
        .is_err());
    pick(&mut w, "Reset Traits");
    let mut w = workshop_restore(save(&w));
    assert_eq!(w.construction_remaining(w.current_build().unwrap()), 5388);
    assert_eq!(w.construct(p, id, &skills, &recipes).unwrap().moves, 5388);
    assert_eq!(w.map().at(p).unwrap().furniture.unwrap().id, "f_still");
}

/// BN caps the mending modifier at full healing for an unsplinted limb.
/// Verify the current dressing's rate rather than granting instant healing.
#[test]
fn regenerator_applies_to_the_existing_bandage_on_a_fracture() {
    let mut w = workshop_veteran();
    promote(&mut w, 1, 2);
    w.injure(BodyPart::LegL, 500).unwrap();
    assert_eq!(
        w.apply(Action::Treat(BodyPart::LegL)),
        crt_core::Outcome::Bandaged
    );
    let normal = w.bandage_rate(BodyPart::LegL);
    assert!(normal > 0);
    pick(&mut w, "Regenerator");
    assert_eq!(w.bandage_rate(BodyPart::LegL), 4 * normal);
    assert_eq!(w.injuries().unwrap().part(BodyPart::LegL).hp, 0);
    let mut w = workshop_restore(save(&w));
    assert_eq!(w.bandage_rate(BodyPart::LegL), 4 * normal);
    pick(&mut w, "Reset Traits");
    assert_eq!(w.bandage_rate(BodyPart::LegL), normal);
}

/// An unqualified row can look identical to another row until it is picked.
/// Meet every shipped requirement on a real promoted survivor and verify the
/// Lua row-to-id mapping one entry at a time without sharing occupied slots.
#[test]
fn all_bundled_trait_ids_are_reachable_through_the_original_menu() {
    let initial = trained(&[]);
    let mut seen = std::collections::BTreeSet::new();
    for (class, names) in [
        (
            1,
            &[
                "IRON_HIDE",
                "PACK_MULE",
                "TIRELESS",
                "JUGGERNAUT",
                "IRON_FISTS",
                "TIRELESS_WORKER",
                "RAPID_METABOLISM",
                "CLOTTING_FACTOR",
                "REGENERATOR",
                "PACK_RAT",
            ][..],
        ),
        (2, &["MANA_FONT", "ARCANE_BATTERY", "BIONIC_SYMBIOTE"][..]),
        (
            3,
            &[
                "LIGHTWEIGHT",
                "BLINK_STEP",
                "GLASS_CANNON",
                "ACROBAT",
                "COMBAT_REFLEXES",
                "MASTER_CRAFTSMAN",
            ][..],
        ),
        (
            4,
            &[
                "VITAL_ESSENCE",
                "RADIOACTIVE_BLOOD",
                "NATURAL_HEALER",
                "ADAPTIVE_BIOLOGY",
                "EFFICIENT_METABOLISM",
                "SCENTLESS",
                "NATURAL_BUTCHER",
                "VAMPIRIC",
            ][..],
        ),
    ] {
        let mut base = initial.clone();
        promote(&mut base, class, if class == 1 { 2 } else { 1 });
        if class == 1 {
            for _ in 0..4 {
                base.lua_use_device(1, &[1, 1]).unwrap();
            }
        }
        let list = rows(&mut base);
        let ids: Vec<_> = data()
            .mutations()
            .filter(|m| m.id.starts_with("RPG_TRAIT_"))
            .map(|m| m.id.as_str())
            .collect();
        assert_eq!(ids.len() + 2, list.options.len());
        for &name in names {
            let id = format!("RPG_TRAIT_{name}");
            let row = ids.iter().position(|&s| s == id).unwrap() as i32 + 1;
            let mut w = base.clone();
            w.lua_use_device(1, &[3, row]).unwrap();
            assert!(
                w.lua_rpg().unwrap().has_rpg_trait(&id),
                "{:?}",
                list.options[&row]
            );
            assert!(seen.insert(id));
        }
    }
    assert_eq!(seen.len(), 27);
}

/// Apply body-temperature adaptation to the regional weather tick and
/// compare contact damage against a control on the same burning square.
#[test]
fn regional_climate_and_contact_protection_use_distinct_traits() {
    use crt_core::FieldKind;
    let start = || {
        let mut w = periodic_start();
        w.enable_thermoregulation().unwrap();
        w
    };
    let mut state = save(&start());
    for m in state["zones"][0]["monsters"].as_array_mut().unwrap() {
        m["hp"] = json!(1);
    }
    let mut w = start();
    w.restore_snapshot(&serde_json::from_value(state).unwrap(), |_| unreachable!())
        .unwrap();
    for d in [Direction::West, Direction::NorthEast] {
        w.apply(Action::Step(d));
    }
    w.lua_use_device(1, &[1, 1]).unwrap();
    let mut control = w.clone();
    pick(&mut w, "Adaptive Biology");
    pick(&mut w, "Resistant Skin");
    control
        .advance_time((w.elapsed_moves() - control.elapsed_moves()) as u32)
        .unwrap();
    for candidate in [&mut w, &mut control] {
        candidate
            .advance_time(6000 - candidate.elapsed_moves() as u32)
            .unwrap();
    }
    assert!(
        w.exposure().unwrap().body_temp_centi_c.abs_diff(3700)
            < control.exposure().unwrap().body_temp_centi_c.abs_diff(3700)
    );
    for candidate in [&mut w, &mut control] {
        candidate
            .add_field(candidate.player(), FieldKind::Fire, 1)
            .unwrap();
        candidate.advance_time(100).unwrap();
    }
    assert_eq!(w.hp(), 100);
    assert!(control.hp() < w.hp());
    let mut restored = start();
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(save(&restored), save(&w));
}

/// A level-two fire hits the torso once. Compare identical rolls to
/// measure the four points of protection, then check each foot in acid.
#[test]
fn resistant_skin_mitigates_each_field_contact_once() {
    use crt_core::FieldKind;
    let start = || {
        let mut w = traits::equipped(&[]);
        w.enable_environment(Calendar::default(), 42).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        w
    };
    let mut state = save(&start());
    for m in state["zones"][0]["monsters"].as_array_mut().unwrap() {
        m["hp"] = json!(1);
    }
    let mut fresh = start();
    fresh
        .restore_snapshot(&serde_json::from_value(state).unwrap(), |_| unreachable!())
        .unwrap();
    let mut survivor = traits::train_against_pair(fresh);
    survivor.lua_use_device(1, &[1, 1]).unwrap();
    let mut control = survivor.clone();
    pick(&mut survivor, "Resistant Skin");
    assert!(survivor
        .lua_rpg()
        .unwrap()
        .has_rpg_trait("RPG_TRAIT_IRON_HIDE"));
    control
        .advance_time((survivor.elapsed_moves() - control.elapsed_moves()) as u32)
        .unwrap();
    let mut next = start();
    next.restore_snapshot(&survivor.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    let damage = |w: &World, part, kind, level| {
        let mut test = w.clone();
        let health = |world: &World| world.injuries().unwrap().part(part).hp;
        let before = health(&test);
        test.add_field(test.player(), kind, level).unwrap();
        test.advance_time(100).unwrap();
        before - health(&test)
    };
    for leg in [BodyPart::LegL, BodyPart::LegR] {
        assert_eq!(damage(&control, leg, FieldKind::Acid, 1), 1);
        assert_eq!(damage(&next, leg, FieldKind::Acid, 1), 0);
    }
    let mut penetrated = false;
    for _ in 0..10 {
        let raw = damage(&control, BodyPart::Torso, FieldKind::Fire, 2);
        let protected = damage(&next, BodyPart::Torso, FieldKind::Fire, 2);
        assert_eq!(protected, raw.saturating_sub(4));
        penetrated |= protected > 0;
        control.advance_time(100).unwrap();
        next.advance_time(100).unwrap();
    }
    assert!(penetrated);
}
