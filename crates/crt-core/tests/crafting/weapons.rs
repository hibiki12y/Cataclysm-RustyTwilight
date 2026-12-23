//! Reinforced melee weapons and the parts of a broken fragile weapon.
use super::*;
use crt_core::{MapSpec, PartFate, Wave, WeaponWear, ZombieStats};

fn old_wave() -> Wave {
    Wave::of_release("0.209.0").unwrap()
}

/// A survivor with Dex 8, Str 8 and no melee skill, with the workshop.
fn smith(wave: Wave, seed: u64, skill: u8) -> World<'static> {
    let (data, _) = data();
    let mut w = fresh(data, "t_floor");
    w.enable_wave(wave).unwrap();
    let mut profile = CharacterProfile::valley(Survivor::new(data), 0);
    profile.skills.insert("fabrication".into(), skill);
    w.set_survivor(profile.survivor(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_weapon_attacks().unwrap();
    w.enable_training(&profile).unwrap();
    w.enable_repair_outcomes(seed).unwrap();
    w.enable_tailoring_adjustments().unwrap();
    // The wear mode is a rule of a campaign, so a restore must share it.
    w.set_weapon_wear(WeaponWear::Always);
    w
}

fn kit(w: &mut World) {
    let id = w.place_single_by_id(pos(1), "misc_repairkit").unwrap();
    w.set_initial_charge(id, 50).unwrap();
    w.place_item_by_id(pos(1), "splinter", 6).unwrap();
}

/// Craft the makeshift halberd from placed inputs and return its id.
fn halberd(w: &mut World<'static>) -> u64 {
    let (_, recipes) = data();
    w.place_item_by_id(pos(1), "duct_tape", 100).unwrap();
    w.place_single_by_id(pos(1), "blade").unwrap();
    w.place_single_by_id(pos(1), "stick_long").unwrap();
    let report = w.craft(recipes, "makeshift_halberd", 1).unwrap();
    report.produced[0]
}

fn arm(w: &mut World, id: u64) {
    if w.instance(id).unwrap().position.is_some() {
        w.apply(Action::Pickup(id));
    }
    if w.weapon_instance() != Some(id) {
        w.apply(Action::ToggleInstance(id));
    }
    assert_eq!(w.weapon_instance(), Some(id));
}

fn dummy(w: &mut World) {
    w.spawn_zombie(
        pos(1),
        ZombieStats {
            hp: 500,
            speed: 1,
            vision_night: 2,
            melee_dice: 1,
            melee_dice_sides: 1,
            attack_cost: 100,
        },
    )
    .unwrap();
}

/// Attack until a blow lands. A miss wears nothing.
fn strike(w: &mut World) {
    let hit = (0..50).any(|_| {
        let outcome = w.apply(Action::Step(crt_core::Direction::East));
        assert!(
            matches!(outcome, Outcome::Hit | Outcome::Missed),
            "{outcome:?}"
        );
        outcome == Outcome::Hit
    });
    assert!(hit);
}

/// The fates of the parts in stored order: tape, blade, stick.
fn fates(w: &World) -> Vec<(String, u32, PartFate)> {
    w.last_weapon_parts()
        .iter()
        .map(|p| (p.kind.clone(), p.count, p.fate))
        .collect()
}

/// An untouched world with the same monster, to restore a fight into.
fn arena(wave: Wave) -> World<'static> {
    let mut w = smith(wave, 1, 0);
    dummy(&mut w);
    w
}

fn restore(start: &World<'static>, w: &World) -> World<'static> {
    let mut new = start.clone();
    new.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&new), bytes(w));
    new
}

/// BN reinforces an intact weapon with the repair kit: recipe 3 + 6, skill 6
/// with tool quality 5 gives 10%, one splinter and 5 charges. Seed 61 draws
/// below that, seed 42 does not. A second reinforcement is refused.
#[test]
fn a_bat_is_reinforced_like_a_garment() {
    let (_, recipes) = data();
    for (seed, outcome) in [
        (61, RepairOutcome::Reinforced),
        (42, RepairOutcome::Unchanged),
    ] {
        let mut start = smith(Wave::CURRENT, seed, 6);
        let bat = start.give_starting_item(Item::Bat).unwrap();
        kit(&mut start);
        let mut w = start.clone();
        let preview = w.repair_preview(recipes, bat, &Default::default()).unwrap();
        assert_eq!(
            preview.tailoring.unwrap().action,
            crt_core::crafting::Adjustment::Reinforce
        );
        assert_eq!(
            (preview.success, preview.damage, preview.needed),
            (1000, 0, 1)
        );
        let report = w.item_work(recipes, bat, ItemWork::Repair).unwrap();
        assert_eq!(report.repair.unwrap().outcome, outcome);
        assert_eq!(w.reinforced(bat), outcome == RepairOutcome::Reinforced);
        assert_eq!(w.weapon_condition(bat).unwrap().damage, 0);
        assert_eq!(
            report.consumption.components.len(),
            usize::from(outcome == RepairOutcome::Reinforced)
        );
        let w = restore(&start, &w);
        assert_eq!(
            w.repair_preview(recipes, bat, &Default::default()).is_err(),
            outcome == RepairOutcome::Reinforced
        );
    }
}

/// The reinforcement is one wear step before the first damage: the sixth
/// event destroys a reinforced bat, the fifth a plain one.
#[test]
fn reinforcement_wears_off_first() {
    let (_, recipes) = data();
    let mut w = smith(Wave::CURRENT, 61, 6);
    let bat = w.give_starting_item(Item::Bat).unwrap();
    let plain = w.give_starting_item(Item::Bat).unwrap();
    kit(&mut w);
    w.item_work(recipes, bat, ItemWork::Repair).unwrap();
    assert!(w.reinforced(bat));
    for damage in 0..5 {
        assert_eq!(w.damage_weapon(bat), Some(false));
        assert_eq!(w.weapon_condition(bat).unwrap().damage, damage);
        assert!(!w.reinforced(bat));
    }
    assert_eq!(w.damage_weapon(bat), Some(true));
    for _ in 0..4 {
        assert_eq!(w.damage_weapon(plain), Some(false));
    }
    assert_eq!(w.damage_weapon(plain), Some(true));
}

/// The released rules keep refusing to reinforce a weapon.
#[test]
fn an_older_campaign_cannot_reinforce_a_weapon() {
    let (_, recipes) = data();
    let mut w = smith(old_wave(), 61, 6);
    let bat = w.give_starting_item(Item::Bat).unwrap();
    kit(&mut w);
    assert!(w.repair_preview(recipes, bat, &Default::default()).is_err());
}

/// BN loses the weakest part with 1/2 and the others with 1/8. The draws of
/// the combat seed decide. The largest survivor, the stick, goes into the
/// empty hand. The report survives a save directly after the break.
#[test]
fn a_crafted_halberd_breaks_into_its_parts() {
    use PartFate::{Destroyed, Dropped, Held};
    for (seed, tape, blade, stick) in [
        (1, Dropped, Dropped, Held),
        (0, Dropped, Destroyed, Held),
        (2, Destroyed, Dropped, Held),
        (10, Dropped, Dropped, Destroyed),
        (63, Destroyed, Destroyed, Destroyed),
    ] {
        let origin = arena(Wave::CURRENT);
        let mut start = smith(Wave::CURRENT, 1, 0);
        let id = halberd(&mut start);
        arm(&mut start, id);
        dummy(&mut start);
        start.seed_combat(seed);
        let mut w = start.clone();
        for n in 1..=4 {
            strike(&mut w);
            assert_eq!(w.weapon_condition(id).unwrap().damage, n, "seed {seed}");
            assert!(w.last_weapon_parts().is_empty());
        }
        let mut w = restore(&origin, &w);
        strike(&mut w);
        assert!(w.last_weapon_wear().unwrap().destroyed);
        assert!(w.instance(id).is_none());
        assert_eq!(
            fates(&w),
            [
                ("duct_tape".into(), 100, tape),
                ("blade".into(), 1, blade),
                ("stick_long".into(), 1, stick)
            ],
            "seed {seed}"
        );
        assert_eq!(
            w.weapon().map(|k| w.item_id(k)),
            (stick == Held).then_some("stick_long")
        );
        let mut w = restore(&origin, &w);
        w.apply(Action::Wait);
        assert!(w.last_weapon_parts().is_empty() && w.last_weapon_wear().is_none());
    }
}

/// A found halberd has no stored inputs, so it vanishes, and BN wears it at
/// its own materials: 1 in 40. A crafted one is as weak as its duct tape.
#[test]
fn only_crafted_weapons_break_into_parts() {
    let mut w = smith(Wave::CURRENT, 1, 0);
    w.set_weapon_wear(WeaponWear::Normal);
    let made = halberd(&mut w);
    let found = w.place_single_by_id(pos(1), "makeshift_halberd").unwrap();
    assert_eq!(w.instance_wear_chance(made), Some(12));
    assert_eq!(w.instance_wear_chance(found), Some(40));
    arm(&mut w, found);
    dummy(&mut w);
    w.set_weapon_wear(WeaponWear::Always);
    for _ in 0..5 {
        strike(&mut w);
    }
    assert!(w.instance(found).is_none());
    assert!(w.last_weapon_parts().is_empty());
    assert_eq!(w.weapon_instance(), None);
}

/// A campaign of the released rules keeps its crafted halberd whole until it
/// breaks without parts, and its snapshot has no new field.
#[test]
fn an_older_campaign_breaks_the_weapon_whole() {
    let origin = arena(old_wave());
    let mut w = smith(old_wave(), 1, 0);
    let id = halberd(&mut w);
    let mut normal = w.clone();
    normal.set_weapon_wear(WeaponWear::Normal);
    assert_eq!(normal.instance_wear_chance(id), Some(40));
    arm(&mut w, id);
    dummy(&mut w);
    w.seed_combat(1);
    for _ in 0..5 {
        strike(&mut w);
    }
    assert!(w.instance(id).is_none() && w.weapon_instance().is_none());
    assert!(w.last_weapon_parts().is_empty());
    let saved: Value = serde_json::from_slice(&bytes(&w)).unwrap();
    assert!(!saved.to_string().contains("broken_weapon"));
    restore(&origin, &w);
}

/// glass_shiv: the shard is weakest (1/2) and largest, so it survives into the
/// hand, although it has no weapon profile. Its next wear event removes it.
#[test]
fn a_glass_shiv_leaves_the_shard_in_hand() {
    let (_, recipes) = data();
    let origin = arena(Wave::CURRENT);
    let mut start = smith(Wave::CURRENT, 1, 0);
    start.place_item_by_id(pos(1), "glass_shard", 1).unwrap();
    start.place_item_by_id(pos(1), "string_6", 2).unwrap();
    let id = start.craft(recipes, "glass_shiv", 1).unwrap().produced[0];
    let mut normal = start.clone();
    normal.set_weapon_wear(WeaponWear::Normal);
    assert_eq!(normal.instance_wear_chance(id), Some(1));
    arm(&mut start, id);
    dummy(&mut start);
    start.seed_combat(1);
    let mut w = start.clone();
    for _ in 0..5 {
        strike(&mut w);
    }
    let held = w.weapon_instance().expect("shard in hand");
    assert_eq!(w.item_id(w.instance(held).unwrap().kind), "glass_shard");
    assert_eq!(
        fates(&w),
        [
            ("glass_shard".into(), 1, PartFate::Held),
            ("string_6".into(), 2, PartFate::Dropped)
        ]
    );
    let mut w = restore(&origin, &w);
    strike(&mut w);
    assert!(w.instance(held).is_none() && w.last_weapon_parts().is_empty());
}

/// A report that names another weapon, or one in an older campaign, is refused.
#[test]
fn forged_breakage_reports_are_refused() {
    let origin = arena(Wave::CURRENT);
    let mut start = smith(Wave::CURRENT, 1, 0);
    let id = halberd(&mut start);
    arm(&mut start, id);
    dummy(&mut start);
    start.seed_combat(1);
    let mut w = start.clone();
    for _ in 0..5 {
        strike(&mut w);
    }
    let saved: Value = serde_json::from_slice(&bytes(&w)).unwrap();
    let text = saved.to_string();
    assert!(text.contains("broken_weapon"));
    let path = "/features/broken_weapon";
    for (field, bad) in [
        ("weapon", json!(999)),
        ("parts", json!([])),
        ("parts/0/kind", json!("gold")),
        ("parts/0/fate", json!("held")),
        ("parts/1/count", json!(7)),
    ] {
        refuse(&origin, saved.clone(), &format!("{path}/{field}"), bad);
    }
}

/// Damage -1000 is BN's reinforcement. An import keeps it on a bat, on a
/// profiled tool and on a stick, without a warning, and it saves and reloads.
/// The same stored import is refused under the rules of an older release.
#[test]
fn bn_reinforced_weapons_keep_their_step() {
    let (data, _) = data();
    let mut raw = json!({"turn":90062,"player":{"name":"Smith","str_max":8,"dex_max":8,
        "int_max":8,"per_max":8,"stamina":7654,
        "weapon":{"typeid":"bat","damaged":-1000},
        "worn":[{"typeid":"backpack"}],
        "inv":[{"typeid":"switchblade","damaged":-1000},{"typeid":"stick","damaged":-1000}]}});
    for part in crt_core::BodyPart::MAIN {
        raw["player"]["body"][part.id()] = json!({"hp_cur":84,"hp_max":84});
    }
    let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
    assert!(
        !save.warnings().iter().any(|w| w.contains("wear")),
        "{:?}",
        save.warnings()
    );
    let mut origin = fresh(data, "t_floor");
    origin.enable_repair_outcomes(1).unwrap();
    origin.enable_tailoring_adjustments().unwrap();
    origin.enable_garment_sizing().unwrap();
    let mut w = origin.clone();
    w.import_bn_save(&save).unwrap();
    for name in ["bat", "switchblade", "stick"] {
        let kind = data.item_kind(name).unwrap();
        let id = w
            .instances()
            .find(|i| i.kind == kind)
            .unwrap_or_else(|| panic!("{name}"))
            .id;
        assert!(w.reinforced(id), "{name}");
    }
    let mut new = origin.clone();
    new.import_bn_save(&save).unwrap();
    new.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&new), bytes(&w));
}

/// A reinforced warhammer (iron and wood, mended with splinters) next to salt
/// water. Gun wear enables BN's rust.
fn rusting() -> (World<'static>, World<'static>, u64) {
    let (data, recipes) = data();
    let spec: MapSpec = serde_json::from_value(
        json!({"rows":["...www...."],"fill_ter":"t_floor","terrain":{"w":"t_swater_dp"}}),
    )
    .unwrap();
    let mut origin = World::new(spec.build(data).unwrap(), pos(2)).unwrap();
    origin.enable_wave(Wave::CURRENT).unwrap();
    origin.prepare_gun_mods().unwrap();
    // The rules that BN rust needs, as for the guns.
    let mut profile = CharacterProfile::valley(Survivor::new(data), 0);
    profile.skills.insert("fabrication".into(), 10);
    origin.set_survivor(profile.survivor(data)).unwrap();
    origin.enable_injuries().unwrap();
    origin.enable_combat().unwrap();
    origin.enable_ranged().unwrap();
    origin.enable_monster_tactics().unwrap();
    origin.enable_advanced_tactics().unwrap();
    origin.enable_combat_effects().unwrap();
    origin.enable_weapon_attacks().unwrap();
    origin.prepare_advanced_gun_mods().unwrap();
    origin.prepare_burst_fire().unwrap();
    origin.prepare_gun_reliability().unwrap();
    origin.enable_training(&profile).unwrap();
    origin.enable_repair_outcomes(61).unwrap();
    origin.enable_tailoring_adjustments().unwrap();
    origin.prepare_gun_maintenance().unwrap();
    origin.prepare_gun_wear().unwrap();
    let mut w = origin.clone();
    let id = w
        .give_starting_item(data.item_kind("warhammer").unwrap())
        .unwrap();
    let kit = w.place_single_by_id(pos(1), "misc_repairkit").unwrap();
    w.set_initial_charge(kit, 50).unwrap();
    w.place_item_by_id(pos(1), "splinter", 6).unwrap();
    w.enable_mobility(5).unwrap();
    origin.enable_mobility(5).unwrap();
    for _ in 0..20 {
        if w.reinforced(id) {
            break;
        }
        w.item_work(recipes, id, ItemWork::Repair).unwrap();
    }
    assert!(w.reinforced(id));
    (origin, w, id)
}

/// BN's salt water rust is a wear step like any other: it takes the
/// reinforcement first. The save directly after that has a rusted item with no
/// damage yet, and the next rust damages it.
#[test]
fn rust_takes_the_reinforcement_first() {
    let (origin, start, id) = rusting();
    let step = |w: &mut World| w.apply(Action::Step(crt_core::Direction::East));
    // The first combat seed whose draws rust the only loose iron item.
    let seed = 10374;
    let mut w = start.clone();
    w.seed_combat(seed);
    assert_eq!(step(&mut w), Outcome::Moved);
    assert!(!w.reinforced(id));
    assert_eq!(w.weapon_condition(id).unwrap().damage, 0);
    let mut w = restore(&origin, &w);
    w.seed_combat(seed);
    w.apply(Action::Step(crt_core::Direction::East));
    assert_eq!(w.last_rust(), [id]);
    assert_eq!(w.weapon_condition(id).unwrap().damage, 1);
}

/// A job half done on a weapon resumes to the same result, and BN's stacks
/// keep their wear inside a craft: a reinforced, then damaged stick that goes
/// into a halberd comes back into the hand with both.
#[test]
fn a_stick_keeps_its_wear_inside_a_halberd() {
    let (_, recipes) = data();
    let mut origin = smith(Wave::CURRENT, 61, 8);
    dummy(&mut origin);
    let mut w = smith(Wave::CURRENT, 61, 8);
    let stick = w.place_single_by_id(pos(1), "stick_long").unwrap();
    kit(&mut w);
    let part = w
        .item_work_for(recipes, stick, ItemWork::Repair, 999, &Default::default())
        .unwrap();
    assert_eq!(part.remaining, Some(1));
    w = restore(&smith(Wave::CURRENT, 61, 8), &w);
    w.item_work(recipes, stick, ItemWork::Repair).unwrap();
    assert!(w.reinforced(stick));
    w.place_item_by_id(pos(1), "duct_tape", 100).unwrap();
    w.place_single_by_id(pos(1), "blade").unwrap();
    let id = w.craft(recipes, "makeshift_halberd", 1).unwrap().produced[0];
    arm(&mut w, id);
    dummy(&mut w);
    w.seed_combat(1);
    let mut w = restore(&origin, &w);
    for _ in 0..5 {
        strike(&mut w);
    }
    let held = w.weapon_instance().expect("stick in hand");
    assert_eq!(w.item_id(w.instance(held).unwrap().kind), "stick_long");
    assert!(w.reinforced(held));
}
