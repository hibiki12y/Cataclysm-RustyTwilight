//! Reinforced melee weapons and the parts of a broken fragile weapon.
use super::*;
use crt_core::{GunModFailure, MapSpec, PartFate, Wave, WeaponWear, ZombieStats};

fn old_wave() -> Wave {
    Wave::of_release("0.209.0").unwrap()
}

/// A survivor with Dex 8, Str 8 and no melee skill, with the workshop.
fn smith(wave: Wave, seed: u64, skill: u8) -> World<'static> {
    smith_of_strength(wave, seed, skill, 8)
}

fn smith_of_strength(wave: Wave, seed: u64, skill: u8, strength: u8) -> World<'static> {
    let (data, _) = data();
    let mut w = fresh(data, "t_floor");
    w.enable_wave(wave).unwrap();
    let mut profile = CharacterProfile::valley(Survivor::new(data), 0);
    profile.skills.insert("fabrication".into(), skill);
    profile.stats.strength = strength;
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

/// A report that names another weapon or disagrees with its parts is refused.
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
/// keep their wear inside a craft: a reinforced stick that goes into a
/// halberd comes back into the hand with its reinforcement.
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

/// A BN save of a survivor with a backpack and the given wielded and packed
/// items, imported into a campaign that has tailoring and gun mods.
fn bn_import(weapon: Value, inv: Value) -> (World<'static>, World<'static>) {
    let save = bn_save(weapon, inv);
    let mut origin = import_origin();
    let mut w = origin.clone();
    w.import_bn_save(&save).unwrap();
    origin.import_bn_save(&save).unwrap();
    assert!(!save.warnings().iter().any(|w| w.contains("wear")));
    (origin, w)
}

fn bn_save(weapon: Value, inv: Value) -> crt_core::BnSave {
    let (data, _) = data();
    let mut raw = json!({"turn":90062,"player":{"name":"Smith","str_max":8,"dex_max":8,
        "int_max":8,"per_max":8,"stamina":7654,"weapon":weapon,
        "worn":[{"typeid":"backpack"}],"inv":inv}});
    for part in crt_core::BodyPart::MAIN {
        raw["player"]["body"][part.id()] = json!({"hp_cur":84,"hp_max":84});
    }
    crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap()
}

fn import_origin() -> World<'static> {
    let (data, _) = data();
    let mut w = fresh(data, "t_floor");
    w.enable_repair_outcomes(1).unwrap();
    w.enable_tailoring_adjustments().unwrap();
    w.enable_garment_sizing().unwrap();
    w.prepare_gun_mods().unwrap();
    w
}

fn all_of(w: &World, name: &str) -> Vec<u64> {
    let kind = w.map().catalog().item_kind(name).unwrap();
    w.instances()
        .filter(|i| i.kind == kind)
        .map(|i| i.id)
        .collect()
}

/// BN keeps one wear value for a whole stack of sticks, but CRT makes one
/// item per stick. Check that each of them gets the reinforcement or the
/// damage, and that a reload keeps it.
#[test]
fn every_stick_of_a_bn_stack_keeps_its_wear() {
    for damaged in [-1000, 2000] {
        let (origin, w) = bn_import(
            json!({"typeid":"bat"}),
            json!([{"typeid":"stick","charges":3,"damaged":damaged}]),
        );
        let sticks = all_of(&w, "stick");
        assert_eq!(sticks.len(), 3);
        for id in sticks {
            assert_eq!(w.reinforced(id), damaged < 0);
            let worn = w.weapon_condition(id).unwrap().damage;
            assert_eq!(worn, if damaged < 0 { 0 } else { 2 });
        }
        restore(&origin, &w);
    }
}

/// A liquid is imported as an item of its own that names its vessel, and a
/// gunmod as a part of its gun. Check that the reinforcement stays with the
/// pressure cooker and with the bayonet, through a reload.
#[test]
fn a_filled_vessel_and_a_fitted_bayonet_stay_reinforced() {
    let (origin, w) = bn_import(
        json!({"typeid":"remington_870",
            "contents":[{"typeid":"knife_combat","damaged":-1000}]}),
        json!([{"typeid":"pressure_cooker","damaged":-1000,
            "contents":[{"typeid":"water_clean","charges":1}]}]),
    );
    let pot = all_of(&w, "pressure_cooker");
    assert!(w.reinforced(pot[0]));
    let saved: Value = serde_json::from_slice(&bytes(&w)).unwrap();
    let reinforced = saved.to_string().matches("\"reinforced\":true").count();
    assert_eq!(reinforced, 2, "{saved}");
    restore(&origin, &w);
}

/// An older release never wrote a damaged stick. Check that a stored import
/// of its wave is still refused, as that release refused it.
#[test]
fn an_older_import_cannot_have_a_damaged_stick() {
    let save = bn_save(
        json!({"typeid":"bat"}),
        json!([{"typeid":"stick","damaged":2000}]),
    );
    import_origin().import_bn_save(&save).unwrap();
    let mut stored = serde_json::to_value(&save).unwrap();
    stored["wave"] = serde_json::to_value(old_wave()).unwrap();
    let old: crt_core::BnSave = serde_json::from_value(stored).unwrap();
    assert!(import_origin().import_bn_save(&old).is_err());
}

/// A glass shard pack has no damage: BN takes one shard for each wear event
/// and removes the pack with the last one. Check the count after each event.
#[test]
fn a_wear_event_takes_one_shard_of_a_pack() {
    let (origin, mut w) = bn_import(json!({"typeid":"glass_shard","charges":3}), json!([]));
    let id = w.weapon_instance().unwrap();
    for left in [2, 1] {
        assert_eq!(w.damage_weapon(id), Some(false));
        assert_eq!(w.loose_rounds(id), Some(left));
        w = restore(&origin, &w);
    }
    assert_eq!(w.damage_weapon(id), Some(true));
    assert!(w.instance(id).is_none());
}

/// A survivor with the gun rules of BN, under which guns wear.
fn gunsmith(wave: Wave) -> World<'static> {
    let (data, _) = data();
    let mut w = fresh(data, "t_floor");
    w.enable_wave(wave).unwrap();
    w.prepare_gun_mods().unwrap();
    let profile = CharacterProfile::valley(Survivor::new(data), 0);
    w.set_survivor(profile.survivor(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_weapon_attacks().unwrap();
    w.prepare_advanced_gun_mods().unwrap();
    w
}

/// BN spills the contents of a broken gun. The magazine of a Glock is one, so
/// check that it lies on the floor. The shells in an integral gun are a charge
/// count and no content: they are lost with the shotgun, as in BN. The
/// released rules remove both with the gun.
#[test]
fn a_broken_gun_drops_its_magazine_and_rounds() {
    let (data, _) = data();
    for (gun, magazine, round) in [
        ("glock_19", Some("glockmag"), "9mm"),
        ("remington_870", None, "shot_00"),
    ] {
        for wave in [Wave::CURRENT, old_wave()] {
            let origin = gunsmith(wave);
            let mut w = origin.clone();
            let id = w.give_starting_item(data.item_kind(gun).unwrap()).unwrap();
            for name in magazine.into_iter().chain([round]) {
                w.give_starting_item(data.item_kind(name).unwrap()).unwrap();
            }
            w.wield_starting_item(id).unwrap();
            w.apply(Action::Reload);
            assert!(w.ranged_weapon(id).unwrap().rounds > 0, "{gun}");
            let loose = all_of(&w, round).len();
            let held = |w: &World| {
                w.instances()
                    .filter(|i| i.position == Some(w.player()) && w.item_id(i.kind) == round)
                    .count()
            };
            let before = held(&w);
            let events = (1..20).find(|_| w.damage_weapon(id) == Some(true)).unwrap();
            assert!(events > 1);
            if let Some(magazine) = magazine {
                let on_floor = w
                    .instances()
                    .filter(|i| i.position == Some(w.player()) && w.item_id(i.kind) == magazine)
                    .count();
                assert_eq!(on_floor, usize::from(wave == Wave::CURRENT), "{gun}");
            } else {
                assert_eq!(held(&w), before, "{gun}");
                assert_eq!(all_of(&w, round).len(), loose, "{gun}");
            }
            restore(&origin, &w);
        }
    }
}

/// BN destroys a gun that a failed gunmod installation breaks, with all that
/// is in it (gunmod_add_finish). Break a loaded Glock at its last damage step
/// this way and check that no magazine or round is left, under both rules.
#[test]
fn a_failed_installation_destroys_the_magazine_with_the_gun() {
    let (data, _) = data();
    for wave in [Wave::CURRENT, old_wave()] {
        let mut origin = gunsmith(wave);
        // A glock switch adds firing modes.
        origin.prepare_burst_fire().unwrap();
        let mut profile = CharacterProfile::valley(origin.survivor().unwrap(), 15);
        profile.skills.insert("pistol".into(), 2);
        profile.skills.insert("mechanics".into(), 2);
        origin.enable_training(&profile).unwrap();
        let start = origin.clone();
        let [gun, _, _, part] = ["glock_19", "glockmag", "9mm", "glockswitch"].map(|name| {
            origin
                .give_starting_item(data.item_kind(name).unwrap())
                .unwrap()
        });
        origin.wield_starting_item(gun).unwrap();
        origin.apply(Action::Reload);
        assert!(origin.ranged_weapon(gun).unwrap().rounds > 0);
        while origin
            .weapon_condition(gun)
            .is_some_and(|c| c.damage < c.max_damage)
        {
            assert_eq!(origin.damage_weapon(gun), Some(false));
        }
        let broken = (0..200).find_map(|seed| {
            let mut w = origin.clone();
            w.seed_combat(seed);
            let outcome = w.apply(Action::InstallGunMod(part));
            (outcome == Outcome::GunModFailed(GunModFailure::Destroyed)).then_some(w)
        });
        let w = broken.expect("a seed that breaks the gun");
        assert!(w.instance(gun).is_none());
        assert!(all_of(&w, "glockmag").is_empty());
        assert!(w
            .instances()
            .filter(|i| i.position == Some(w.player()))
            .all(|i| w.item_id(i.kind) != "9mm"));
        restore(&start, &w);
    }
}

/// BN makes each built-in gunmod an irremovable content of the gun, so a
/// broken gun leaves it. The grip of the breaching shotgun is such a mod. Check
/// that it lies on the floor, but not under the released rules.
#[test]
fn a_broken_gun_drops_its_built_in_mod() {
    let (data, _) = data();
    for wave in [Wave::CURRENT, old_wave()] {
        let origin = gunsmith(wave);
        let mut w = origin.clone();
        let gun = data.item_kind("remington_870_breacher").unwrap();
        let id = w.give_starting_item(gun).unwrap();
        w.wield_starting_item(id).unwrap();
        assert!((1..20).any(|_| w.damage_weapon(id) == Some(true)));
        let grips = all_of(&w, "breacher_grip").len();
        assert_eq!(grips, usize::from(wave == Wave::CURRENT));
        restore(&origin, &w);
    }
}

/// BN cannot wield a two-handed part with one arm, and the part is lost. A
/// long stick needs two hands at Strength 7.
#[test]
fn a_two_handed_part_is_lost_with_one_arm() {
    let mut start = smith_of_strength(Wave::CURRENT, 1, 0, 7);
    let id = halberd(&mut start);
    arm(&mut start, id);
    start.injure(crt_core::BodyPart::ArmL, u16::MAX).unwrap();
    // The first seed of the fates in which the stick survives.
    start.seed_combat(1);
    for _ in 0..4 {
        assert_eq!(start.damage_weapon(id), Some(false));
    }
    dummy(&mut start);
    start.set_weapon_wear(WeaponWear::Always);
    strike(&mut start);
    assert!(start.instance(id).is_none());
    let stick = fates(&start).pop().unwrap();
    assert_eq!(stick, ("stick_long".into(), 1, PartFate::Destroyed));
    assert!(all_of(&start, "stick_long").is_empty());
    assert_eq!(start.weapon_instance(), None);
}

/// The war scythe and the resin knife break by the same rule as the halberd.
/// Check that each part in the report is where the report says it is.
#[test]
fn other_crafted_weapons_leave_their_parts_on_the_floor() {
    let (_, recipes) = data();
    for name in ["makeshift_scythe_war", "resin_knife"] {
        let recipe = recipes.get(name).unwrap();
        let mut seen = [false; 2];
        for seed in 0..12 {
            let mut w = smith(Wave::CURRENT, 1, 10);
            // The war scythe needs a hammer.
            w.place_single_by_id(pos(1), "hammer").unwrap();
            for group in &recipe.requirements.components {
                let part = &group[0];
                w.place_item_by_id(pos(1), &part.id, u32::try_from(part.count).unwrap())
                    .unwrap();
            }
            let id = w.craft(recipes, name, 1).unwrap().produced[0];
            arm(&mut w, id);
            dummy(&mut w);
            w.seed_combat(seed);
            for _ in 0..6 {
                if w.instance(id).is_some() {
                    strike(&mut w);
                }
            }
            assert!(w.instance(id).is_none(), "{name}");
            for part in w.last_weapon_parts() {
                let there = w.instances().any(|i| {
                    w.item_id(i.kind) == part.kind
                        && match part.fate {
                            PartFate::Dropped => i.position.is_some(),
                            PartFate::Held => w.weapon_instance() == Some(i.id),
                            PartFate::Destroyed => false,
                        }
                });
                assert_eq!(there, part.fate != PartFate::Destroyed, "{name} {seed}");
                seen[usize::from(there)] = true;
            }
        }
        assert_eq!(seen, [true; 2], "{name}");
    }
}

/// A report of parts needs a broken weapon that can break into parts, and a
/// saved reinforcement job needs a target that can be reinforced.
#[test]
fn forged_reports_and_jobs_on_other_items_are_refused() {
    let (_, recipes) = data();
    let origin = arena(Wave::CURRENT);
    let mut w = smith(Wave::CURRENT, 1, 0);
    let bat = w.give_starting_item(Item::Bat).unwrap();
    arm(&mut w, bat);
    dummy(&mut w);
    for _ in 0..5 {
        strike(&mut w);
    }
    assert!(w.instance(bat).is_none());
    let mut saved: Value = serde_json::from_slice(&bytes(&w)).unwrap();
    restore(&origin, &w);
    saved["features"]["broken_weapon"] =
        json!({"weapon":bat,"parts":[{"kind":"blade","count":1,"fate":"destroyed"}]});
    let mut new = origin.clone();
    let old = bytes(&new);
    assert!(new
        .restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(bytes(&new), old);

    let start = smith(Wave::CURRENT, 61, 6);
    let mut w = start.clone();
    let id = w.give_starting_item(Item::Bat).unwrap();
    kit(&mut w);
    let part = w
        .item_work_for(recipes, id, ItemWork::Repair, 999, &Default::default())
        .unwrap();
    assert_eq!(part.remaining, Some(1));
    restore(&start, &w);
    let text = String::from_utf8(bytes(&w)).unwrap();
    assert!(text.contains("\"bat\""));
    let forged = serde_json::from_str(&text.replace("\"bat\"", "\"rock\"")).unwrap();
    assert!(start
        .clone()
        .restore_snapshot(&forged, |_| unreachable!())
        .is_err());
}

/// BN takes the wielded item as a material too, after everything else, and
/// leaves the hands empty. CRT refused the craft. Make a nailboard from the
/// stick in hand, then with another stick on the floor, and reload.
#[test]
fn a_wielded_stick_becomes_a_nailboard() {
    let (_, recipes) = data();
    let start = |wave: Wave, spare: bool| {
        let mut w = smith(wave, 1, 3);
        w.place_single_by_id(pos(1), "hammer").unwrap();
        w.place_item_by_id(pos(1), "nail", 6).unwrap();
        let held = w.place_single_by_id(pos(1), "stick").unwrap();
        let other = spare.then(|| w.place_single_by_id(pos(1), "stick").unwrap());
        (w, held, other)
    };
    for spare in [false, true] {
        let (mut w, held, other) = start(Wave::CURRENT, spare);
        arm(&mut w, held);
        let made = w.craft(recipes, "nailboard", 1).unwrap();
        assert!(made.completed, "spare {spare}");
        assert_eq!(w.instance(held).is_some(), spare);
        assert_eq!(w.weapon_instance(), spare.then_some(held));
        assert!(other.map_or(true, |id| w.instance(id).is_none()));
        let (mut again, ..) = start(Wave::CURRENT, spare);
        again
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(bytes(&again), bytes(&w));
    }
    let (mut old, held, _) = start(Wave::of_release("0.210.0").unwrap(), false);
    arm(&mut old, held);
    assert!(old.craft(recipes, "nailboard", 1).is_err());
    assert_eq!(old.weapon_instance(), Some(held));
}

/// What: a worn leather jacket becomes a vest, and what was in its pockets falls
/// down. Why: BN `crafting_inventory` counts worn clothes and takes them after
/// those in the pack; CRT refused the craft. How: craft with only the worn jacket,
/// then with a second one on the floor, which goes first, and reload; a game of
/// release 0.211.0 still refuses.
#[test]
fn a_worn_jacket_becomes_a_vest() {
    let (_, recipes) = data();
    let start = |wave: Wave, spare: bool| {
        let mut w = smith(wave, 1, 3);
        w.set_manual_pickup(true);
        w.place_single_by_id(pos(1), "scissors").unwrap();
        let worn = w.place_single_by_id(pos(1), "jacket_leather").unwrap();
        let other = spare.then(|| w.place_single_by_id(pos(1), "jacket_leather").unwrap());
        (w, worn, other)
    };
    let dress = |w: &mut World<'static>, id: u64| {
        let action = Action::EquipPickup(id, crt_core::PickupGear::Wear);
        let worn = w.apply(action);
        assert!(matches!(worn, Outcome::Worn(_)), "{worn:?}");
        let bandage = w.place_single_by_id(pos(1), "bandages").unwrap();
        let taken = w.apply(Action::Pickup(bandage));
        assert!(matches!(taken, Outcome::PickedUp(_)), "{taken:?}");
        w.take_news();
        bandage
    };
    for spare in [false, true] {
        let (mut w, worn, other) = start(Wave::CURRENT, spare);
        let bandage = dress(&mut w, worn);
        let made = w.craft(recipes, "vest_leather", 1).unwrap();
        assert!(made.completed, "spare {spare}");
        assert_eq!(w.instance(worn).is_some(), spare);
        assert!(other.map_or(true, |id| w.instance(id).is_none()));
        let fell = w.instance(bandage).unwrap().position.is_some();
        assert_eq!(fell, !spare, "the pockets went with the jacket");
        assert_eq!(w.take_news().contains(&crt_core::WorldNews::Tumbled), fell);
        let (mut again, ..) = start(Wave::CURRENT, spare);
        again
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(bytes(&again), bytes(&w));
    }
    let (mut old, worn, _) = start(Wave::of_release("0.211.0").unwrap(), false);
    dress(&mut old, worn);
    assert!(old.craft(recipes, "vest_leather", 1).is_err());
    assert!(old.instance(worn).is_some());
}
