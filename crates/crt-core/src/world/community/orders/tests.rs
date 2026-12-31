//! Tests for companion rules, orders, walking, sleep, gear handover and
//! snapshot validation (N09).

mod layers;

use super::*;
use crate::{
    community::{CommunityCatalog, Handover, KitRefusal, NpcGear},
    vehicles::VehicleCatalog,
    Action, Calendar, Catalog, MapSpec, Survivor, Wave, WorldSnapshot, MOVES_PER_TURN,
};
use serde_json::{json, Value};
use std::sync::{Arc, OnceLock};

fn data() -> &'static (Catalog, CommunityCatalog) {
    static DATA: OnceLock<(Catalog, CommunityCatalog)> = OnceLock::new();
    DATA.get_or_init(|| {
        let weapon = |id: &str, bash: u16, hit: i32, ml: u32, g: u32, flags: &[&str]| {
            json!({
                "type": "GENERIC", "id": id, "name": id, "symbol": "/",
                "bashing": bash, "to_hit": hit,
                "volume": format!("{ml} ml"), "weight": format!("{g} g"),
                "flags": flags,
            })
        };
        let coat = |id: &str, storage: u32, ml: u32, g: u32, enc: u16, flags: &[&str]| {
            json!({
                "type": "ARMOR", "id": id, "name": id, "symbol": "[",
                "volume": format!("{ml} ml"), "weight": format!("{g} g"),
                "material": ["cotton"], "material_thickness": 1,
                "coverage": 100, "encumbrance": enc, "storage": format!("{storage} ml"),
                "covers": ["torso"], "flags": flags,
            })
        };
        let things = json!([
            {"type":"material","id":"cotton","name":"cotton","bash_resist":1,"cut_resist":1,"stab_resist":1,"bullet_resist":1,"acid_resist":0,"fire_resist":0,"chip_resist":1,"density":1},
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT","FLAT"]},
            {"type":"terrain","id":"t_wall","name":"wall","symbol":"#","move_cost":0},
            {"type":"terrain","id":"t_door_c","name":"closed door","symbol":"+","move_cost":0,"open":"t_door_o","flags":["DOOR"]},
            {"type":"terrain","id":"t_door_o","name":"open door","symbol":"'","move_cost":2,"close":"t_door_c","flags":["TRANSPARENT","DOOR"]},
            {"type":"terrain","id":"t_stairs_down","name":"stairs","symbol":">","move_cost":2,"flags":["TRANSPARENT","GOES_DOWN"]},
            weapon("bat", 26, 3, 1750, 1133, &[]),
            {"type":"GENERIC","id":"mug","name":"mug","symbol":")","bashing":3,
                "volume":"250 ml","weight":"200 g","price":100,"price_postapoc":100,
                "container_data":{"contains":"500 ml","watertight":true}},
            {"type":"COMESTIBLE","comestible_type":"DRINK","id":"broth","name":"broth","symbol":"~",
                "phase":"liquid","volume":"250 ml","weight":"250 g","charges":1,"price":50,"price_postapoc":50,
                "stack_size":1,"calories":10},
            weapon("glued", 12, 1, 500, 1250, &["NO_UNWIELD"]),
            weapon("bomb", 5, 0, 250, 500, &["DANGEROUS"]),
            weapon("box_small", 0, 0, 400, 500, &[]),
            weapon("box_med", 0, 0, 600, 500, &[]),
            weapon("box_over", 0, 0, 401, 500, &[]),
            weapon("lead_ok", 0, 0, 100, 500, &[]),
            weapon("lead_bad", 0, 0, 100, 501, &[]),
            weapon("lead_base", 0, 0, 100, 44000, &[]),
            coat("coat_a", 1000, 1000, 500, 10, &[]),
            coat("coat_b", 1000, 1000, 500, 10, &[]),
            coat("coat_inner", 1000, 1000, 500, 4, &["SKINTIGHT"]),
            coat("coat_outer", 1000, 1000, 500, 17, &["OUTER"]),
            coat("locked_coat", 500, 500, 500, 10, &["NO_TAKEOFF"]),
            coat("pack", 20000, 100, 100, 0, &[]),
            coat("suit_frame", 0, 500, 500, 10, &["POWERARMOR_EXO"]),
            coat("suit_part", 0, 500, 500, 0, &["POWERARMOR_MOD"]),
            {"type":"MONSTER","id":"ogre","name":"ogre","hp":40,"speed":100,"attack_cost":100,
                "aggression":100,"vision_night":9,"diff":40,"flags":["SEES","IMMOBILE"]},
            {"type":"MONSTER","id":"cub","name":"cub","hp":40,"speed":100,"attack_cost":100,
                "aggression":100,"vision_night":9,"diff":5,"flags":["SEES","IMMOBILE"]},
        ]);
        let people = json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":9,"respects_u":5},
            {"type":"faction","id":"gang","name":"gang","likes_u":0,"respects_u":0,
                "relations":{"your_followers":{"kill on sight":true}}},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"guard","name_suffix":"guard","class":"helper","faction":"camp"},
            {"type":"npc","id":"thug","name_suffix":"thug","class":"helper","faction":"gang"},
        ]);
        (
            Catalog::from_json(&things.to_string()).unwrap(),
            CommunityCatalog::from_json(&people.to_string()).unwrap(),
        )
    })
}

fn at(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn world_with(rows: &[&str], player: Point, wave: Wave) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_floor",
        "terrain": {
            "#": "t_wall",
            "+": "t_door_c",
            "'": "t_door_o",
            ">": "t_stairs_down",
        }
    }))
    .unwrap();
    let mut w = World::new(spec.build(&data().0).unwrap(), player).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(&data().0)).unwrap();
    w.seed_combat(1);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    let cars = VehicleCatalog::from_json("[]").unwrap();
    w.enable_vehicles(&cars, Calendar::default()).unwrap();
    w.enable_community(&data().1).unwrap();
    let rules = Arc::make_mut(&mut w.community.as_mut().unwrap().data.0);
    for class in rules.classes.values_mut() {
        class.dexterity = super::super::defense::Dexterity::Saved(8);
        class.bravery = Some(0);
    }
    w
}

fn camp(wave: Wave) -> (World<'static>, u32) {
    let rows = ["..............", "..............", ".............."];
    let mut w = world_with(&rows, at(0, 1), wave);
    let id = w.spawn_npc("guard", at(2, 1)).unwrap();
    let npc = w.npc_mut(id);
    npc.strength = 8;
    npc.hp = npc.max_hp();
    npc.duty = Duty::Follow;
    (w, id)
}

fn give_stored(w: &mut World<'_>, npc_id: u32, name: &str, slot: &str) -> u64 {
    let kind = w.map.catalog().item_kind(name).unwrap();
    w.place_ground_stack(w.player, kind, 1).unwrap();
    let item = w.items.last_id;
    w.store_cargo(item).unwrap();
    let gear = w.npc_mut(npc_id).gear.get_or_insert_with(NpcGear::default);
    match slot {
        "weapon" => gear.weapon = Some(item),
        "worn" => gear.worn.push(item),
        _ => gear.carried.push(item),
    }
    item
}

/// Collect the empty pack before wearing it. A survivor with no pockets
/// would leave a normal supply on the ground, outside the saved inventory.
fn wear_pack(w: &mut World<'_>) {
    let kind = w.map.catalog().item_kind("pack").unwrap();
    w.place_ground_stack(w.player, kind, 1).unwrap();
    let pack = w.items.last_id;
    w.collect(w.instance(pack).unwrap());
    w.items.worn = w.wearing(pack, w.armor_stats(kind).unwrap());
    let item = w.instance(pack).unwrap();
    assert!(item.equipped && item.position.is_none());
}

fn carry_item(w: &mut World<'_>, name: &str) -> u64 {
    if !w.worn_armor_ids().any(|_| true) {
        wear_pack(w);
    }
    let kind = w.map.catalog().item_kind(name).unwrap();
    w.place_ground_stack(at(1, 0), kind, 1).unwrap();
    let item = w.items.last_id;
    w.receive_native_supply(item).unwrap();
    assert!(w.instance(item).unwrap().position.is_none());
    item
}

fn wait(w: &mut World<'_>, seconds: u32) {
    for _ in 0..seconds {
        let _ = w.apply(Action::Wait);
    }
}

fn snap_json(w: &World<'_>) -> String {
    serde_json::to_string(&w.snapshot().unwrap()).unwrap()
}

fn round_trip(w: &World<'_>) -> World<'static> {
    let snap = w.snapshot().unwrap();
    let json = serde_json::to_string(&snap).unwrap();
    let snap: WorldSnapshot = serde_json::from_str(&json).unwrap();
    let mut restored = camp(Wave::CURRENT).0;
    restored
        .restore_snapshot(&snap, |_| anyhow::bail!("no other zone"))
        .unwrap();
    restored
}

/// Checks BN rule toggle, temporary override, danger, and clear_forced semantics.
/// Ensures toggle reads effective value (with override) and writes only `on`.
#[test]
fn rules_toggle_override_and_danger_match_bn() {
    let mut rules = Rules::default();
    assert!(rules.allows(AllyRule::UseGuns));
    rules.force_toggle(AllyRule::UseGuns, false);
    assert!(!rules.allows(AllyRule::UseGuns));
    // Toggle reads effective false -> sets underlying `on` (already set).
    rules.toggle(AllyRule::UseGuns);
    assert!(rules.on.contains(&AllyRule::UseGuns));
    assert!(!rules.allows(AllyRule::UseGuns));
    // Forcing the same state again removes the override.
    rules.force_toggle(AllyRule::UseGuns, false);
    assert!(rules.forced.is_empty());
    assert!(rules.allows(AllyRule::UseGuns));

    // Danger clears unrelated overrides and sets the five emergency ones.
    rules.force_toggle(AllyRule::UseGuns, false);
    rules.danger();
    assert!(!rules.forced.contains_key(&AllyRule::UseGuns));
    assert_eq!(rules.forced.get(&AllyRule::FollowClose), Some(&true));
    assert_eq!(rules.forced.get(&AllyRule::AvoidDoors), Some(&true));
    assert_eq!(rules.forced.get(&AllyRule::HoldTheLine), Some(&true));
    assert_eq!(rules.forced.get(&AllyRule::AllowSleep), Some(&false));
    assert_eq!(rules.forced.get(&AllyRule::CloseDoors), Some(&false));
    rules.clear_forced();
    assert!(rules.forced.is_empty());
}

/// Checks pure sleep readiness table and thresholds from BN `rate_sleep_spot`.
#[test]
fn sleep_readiness_matches_bn_table() {
    let hits = |score| (-8..=8).filter(|&roll| rest::ready(score, roll)).count();
    assert_eq!(hits(0), 8);
    assert_eq!(hits(rest::score(0, 160, 0)), 0);
    assert_eq!(hits(rest::score(0, 161, 0)), 1);
    assert_eq!(hits(rest::score(0, 383, 0)), 17);
}

/// Checks that allow_sleep controls when a tired companion sleeps and recovers,
/// wakes at fatigue <= 25 (zeroed), and wakes on damage or `Order::Awake`.
#[test]
fn companion_sleep_obeys_allow_sleep_damage_and_awake_order() {
    let (mut w, id) = camp(Wave::CURRENT);
    w.npc_mut(id).needs.fatigue = 382;
    w.edit_companion_rules(Who::One(id), RuleEdit::Toggle(AllyRule::AllowSleep))
        .unwrap();
    // First 5-minute tick brings fatigue to 383 -> score 12 -> asleep immediately.
    w.advance_time(300 * MOVES_PER_TURN).unwrap();
    assert_eq!(w.companion_rest(id), Some(RestView::Asleep));
    assert_eq!(w.npc(id).unwrap().needs.fatigue, 383);
    // 179 more ticks reduce fatigue by 2 per tick to 25 -> wakes and zeroes fatigue.
    w.advance_time(179 * 300 * MOVES_PER_TURN).unwrap();
    assert_eq!(w.companion_rest(id), None);
    assert_eq!(w.npc(id).unwrap().needs.fatigue, 0);

    // With allow_sleep off, stays awake past 383 and sleeps only above 1000.
    let (mut w, id) = camp(Wave::CURRENT);
    w.npc_mut(id).needs.fatigue = 382;
    w.advance_time(600 * MOVES_PER_TURN).unwrap();
    assert_eq!(w.companion_rest(id), None);
    assert!(w.npc(id).unwrap().needs.fatigue >= 384);
    w.npc_mut(id).needs.fatigue = 1000;
    w.advance_time(300 * MOVES_PER_TURN).unwrap();
    assert_eq!(w.companion_rest(id), Some(RestView::Asleep));

    // Damage wakes a sleeper.
    w.hurt_part(id, crate::BodyPart::Torso, 1);
    assert_eq!(w.companion_rest(id), None);

    // Order::Awake wakes and forces allow_sleep off.
    w.edit_companion_rules(Who::One(id), RuleEdit::Toggle(AllyRule::AllowSleep))
        .unwrap();
    w.npc_mut(id).needs.fatigue = 382;
    w.advance_time(300 * MOVES_PER_TURN).unwrap();
    assert_eq!(w.companion_rest(id), Some(RestView::Asleep));
    w.command(Who::One(id), Order::Awake).unwrap();
    assert_eq!(w.companion_rest(id), None);
    assert_eq!(
        w.npc(id).unwrap().rules().forced.get(&AllyRule::AllowSleep),
        Some(&false)
    );
}

/// Checks that one long 3-hour sleep wait matches 36 five-minute waits byte-for-byte.
#[test]
fn long_wait_and_split_waits_match_for_sleep() {
    let (mut a, id) = camp(Wave::CURRENT);
    a.edit_companion_rules(Who::One(id), RuleEdit::Toggle(AllyRule::AllowSleep))
        .unwrap();
    a.npc_mut(id).needs.fatigue = 382;
    let mut b = a.clone();
    a.advance_time(36 * 300 * MOVES_PER_TURN).unwrap();
    for _ in 0..36 {
        b.advance_time(300 * MOVES_PER_TURN).unwrap();
    }
    assert_eq!(snap_json(&a), snap_json(&b));
}

/// Checks that failed sleep tries record Lying with retry = now + 180_000.
#[test]
fn failed_sleep_try_waits_thirty_minutes() {
    let (mut w, id) = camp(Wave::CURRENT);
    w.edit_companion_rules(Who::One(id), RuleEdit::Toggle(AllyRule::AllowSleep))
        .unwrap();
    w.npc_mut(id).needs.fatigue = 191;
    w.npc_mut(id).needs.stimulant = 20;
    w.advance_time(300 * MOVES_PER_TURN).unwrap();
    assert_eq!(w.companion_rest(id), Some(RestView::Lying));
    let retry = match w.npc(id).unwrap().features.orders.as_ref().unwrap().rest {
        Some(Rest::Lying { retry }) => retry,
        other => panic!("expected Lying, got {other:?}"),
    };
    assert_eq!(retry, w.elapsed_moves + rest::LIE_RETRY_MOVES);
}

/// Checks Go order arrival -> Guard, staying while player leaves, returning
/// after displacement, Unreachable on wall, and Everyone queuing adjacent squares.
#[test]
fn go_guard_unreachable_and_everyone_queue() {
    let rows = ["..............", "..............", ".....#........"];
    let mut w = world_with(&rows, at(0, 1), Wave::CURRENT);
    let a = w.spawn_npc("guard", at(1, 2)).unwrap();
    w.npc_mut(a).duty = Duty::Follow;
    w.npc_mut(a).strength = 8;
    w.npc_mut(a).hp = w.npc_mut(a).max_hp();
    let before = snap_json(&w);
    assert_eq!(
        w.command(Who::One(a), Order::Go(at(5, 2))),
        Err(OrderRefusal::Unreachable)
    );
    assert_eq!(snap_json(&w), before);

    w.command(Who::One(a), Order::Go(at(7, 2))).unwrap();
    wait(&mut w, 10);
    assert_eq!(w.npc(a).unwrap().position, at(7, 2));
    assert_eq!(w.npc(a).unwrap().duty, Duty::Guard);
    assert_eq!(w.companion_place(a), Some(at(7, 2)));

    // Stays guarding when player leaves.
    w.player = at(13, 1);
    wait(&mut w, 10);
    assert_eq!(w.npc(a).unwrap().position, at(7, 2));

    // Pushed off post -> walks back.
    w.npc_mut(a).position = at(6, 2);
    wait(&mut w, 3);
    assert_eq!(w.npc(a).unwrap().position, at(7, 2));

    // Everyone with three followers queues around (7,1) and keeps valid snapshot.
    let mut w = world_with(
        &["..............", "..............", ".............."],
        at(0, 1),
        Wave::CURRENT,
    );
    let ids = [at(1, 0), at(1, 1), at(1, 2)].map(|p| {
        let id = w.spawn_npc("guard", p).unwrap();
        w.npc_mut(id).duty = Duty::Follow;
        w.npc_mut(id).strength = 8;
        w.npc_mut(id).hp = w.npc_mut(id).max_hp();
        id
    });
    w.command(Who::Everyone, Order::Go(at(7, 1))).unwrap();
    wait(&mut w, 12);
    let places: BTreeSet<_> = ids
        .iter()
        .map(|&id| {
            let p = w.npc(id).unwrap().position;
            (p.x, p.y)
        })
        .collect();
    assert_eq!(places.len(), 3);
    assert!(places.contains(&(7, 1)));
    assert!(ids.iter().all(|&id| w.npc(id).unwrap().duty == Duty::Guard));
    let _ = w.snapshot().unwrap();
}

/// Checks follow_distance (2 vs 4 vs 1 on stairs) and avoid_doors / close_doors.
#[test]
fn follow_distance_and_door_rules_apply() {
    let (mut w, id) = camp(Wave::CURRENT);
    w.npc_mut(id).position = at(3, 1);
    wait(&mut w, 5);
    assert_eq!(w.npc(id).unwrap().position, at(2, 1));

    w.edit_companion_rules(Who::One(id), RuleEdit::Toggle(AllyRule::FollowDistance2))
        .unwrap();
    w.npc_mut(id).position = at(6, 1);
    wait(&mut w, 5);
    assert_eq!(w.npc(id).unwrap().position, at(4, 1));

    // Stairs force follow_distance = 1.
    let mut w = world_with(
        &[">.............", "..............", ".............."],
        at(0, 0),
        Wave::CURRENT,
    );
    let id = w.spawn_npc("guard", at(3, 0)).unwrap();
    w.npc_mut(id).duty = Duty::Follow;
    w.npc_mut(id).strength = 8;
    w.npc_mut(id).hp = w.npc_mut(id).max_hp();
    wait(&mut w, 5);
    assert_eq!(w.npc(id).unwrap().position, at(1, 0));

    // close_doors shuts an empty terrain door left behind.
    let mut w = world_with(&["...#...", "...+...", "...#..."], at(0, 1), Wave::CURRENT);
    let id = w.spawn_npc("guard", at(5, 1)).unwrap();
    w.npc_mut(id).duty = Duty::Follow;
    w.npc_mut(id).strength = 8;
    w.npc_mut(id).hp = w.npc_mut(id).max_hp();
    w.edit_companion_rules(Who::One(id), RuleEdit::Toggle(AllyRule::CloseDoors))
        .unwrap();
    wait(&mut w, 8);
    assert_eq!(w.map.at(at(3, 1)).unwrap().terrain.id, "t_door_c");
}

/// Checks gear handover: wield strictly better, carry volume & weight limits,
/// wear displacing clashing coat, returning starting weapon, refusals, and death drop.
#[test]
fn kit_handover_limits_wear_refusals_and_death_drop() {
    let (mut w, id) = camp(Wave::CURRENT);
    w.npc_mut(id).position = at(1, 1);
    give_stored(&mut w, id, "coat_a", "worn");
    // Volume: 1000 ml coat holds 600 ml, rejects 401 ml, accepts 400 ml.
    let m600 = carry_item(&mut w, "box_med");
    let m401 = carry_item(&mut w, "box_over");
    let m400 = carry_item(&mut w, "box_small");
    w.give_companion(id, m600, Handover::Carry).unwrap();
    assert_eq!(
        w.give_companion(id, m401, Handover::Carry),
        Err(KitRefusal::NoRoom { free_ml: 400 })
    );
    w.give_companion(id, m400, Handover::Carry).unwrap();

    // Wield: bat beats fists, equal second bat is rejected.
    let bat1 = carry_item(&mut w, "bat");
    let bat2 = carry_item(&mut w, "bat");
    let moves = w.elapsed_moves;
    w.give_companion(id, bat1, Handover::Wield).unwrap();
    assert_eq!(w.elapsed_moves, moves + 100);
    assert_eq!(w.npc(id).unwrap().gear.as_ref().unwrap().weapon, Some(bat1));
    assert!(matches!(
        w.give_companion(id, bat2, Handover::Wield),
        Err(KitRefusal::WeakerWeapon { .. })
    ));

    // Dangerous item refused.
    let bomb = carry_item(&mut w, "bomb");
    assert_eq!(
        w.give_companion(id, bomb, Handover::Carry),
        Err(KitRefusal::Dangerous)
    );

    // Wear displaces coat_a (same layer) when storage fits.
    let (mut w, id) = camp(Wave::CURRENT);
    w.npc_mut(id).position = at(1, 1);
    let ca = give_stored(&mut w, id, "coat_a", "worn");
    let cb = carry_item(&mut w, "coat_b");
    w.give_companion(id, cb, Handover::Wear).unwrap();
    let gear = w.npc(id).unwrap().gear.as_ref().unwrap();
    assert_eq!(gear.worn, vec![cb]);
    assert!(gear.carried.contains(&ca));

    // Death drops all items once and clears orders and kit.
    w.command(Who::One(id), Order::Go(at(5, 1))).unwrap();
    w.hurt_part(id, crate::BodyPart::Torso, u16::MAX);
    assert!(!w.npc(id).unwrap().alive());
    assert!(w.npc(id).unwrap().features.orders.is_none());
    assert!(w.npc(id).unwrap().features.kit.is_none());
    assert!(w.cargo_item(ca).is_none());
    assert!(w.cargo_item(cb).is_none());
}

/// Checks weight cap (13 + 4 * str kg) for carrying items.
#[test]
fn carry_weight_limit_matches_bn() {
    let (mut w, id) = camp(Wave::CURRENT);
    w.npc_mut(id).position = at(1, 1);
    give_stored(&mut w, id, "coat_a", "worn");
    give_stored(&mut w, id, "lead_base", "carried");
    let ok = carry_item(&mut w, "lead_ok");
    let bad = carry_item(&mut w, "lead_bad");
    // coat_a (500 g) + lead_base (44000 g) = 44500 g; str 8 -> 45000 g cap.
    w.give_companion(id, ok, Handover::Carry).unwrap();
    assert_eq!(
        w.give_companion(id, bad, Handover::Carry),
        Err(KitRefusal::TooHeavy)
    );
}

/// Checks that taking a starting weapon and returning it to carry clears `kit`
/// and keeps the weapon in `carried` (not jumping back into the hand).
#[test]
fn returning_starting_weapon_to_carry_clears_kit_and_keeps_fists() {
    let (mut w, id) = camp(Wave::CURRENT);
    w.npc_mut(id).position = at(1, 1);
    let _bat = give_stored(&mut w, id, "bat", "weapon");
    give_stored(&mut w, id, "coat_a", "worn");
    // Snapshot/restore starts with this gear.
    let snap = w.snapshot().unwrap();
    let json = serde_json::to_string(&snap).unwrap();
    let mut restored = World::new(
        serde_json::from_value::<MapSpec>(json!({
            "rows": ["..............", "..............", ".............."],
            "fill_ter": "t_floor",
        }))
        .unwrap()
        .build(&data().0)
        .unwrap(),
        at(0, 1),
    )
    .unwrap();
    restored.enable_wave(Wave::CURRENT).unwrap();
    restored.set_survivor(Survivor::new(&data().0)).unwrap();
    restored.seed_combat(1);
    restored.enable_injuries().unwrap();
    restored.enable_combat().unwrap();
    restored.enable_needs().unwrap();
    restored
        .enable_vehicles(
            &VehicleCatalog::from_json("[]").unwrap(),
            Calendar::default(),
        )
        .unwrap();
    restored.enable_community(&data().1).unwrap();
    let rules = Arc::make_mut(&mut restored.community.as_mut().unwrap().data.0);
    for class in rules.classes.values_mut() {
        class.dexterity = super::super::defense::Dexterity::Saved(8);
        class.bravery = Some(0);
    }
    let id = restored.spawn_npc("guard", at(1, 1)).unwrap();
    let npc = restored.npc_mut(id);
    npc.strength = 8;
    npc.hp = npc.max_hp();
    npc.duty = Duty::Follow;
    wear_pack(&mut restored);
    let bat = give_stored(&mut restored, id, "bat", "weapon");
    give_stored(&mut restored, id, "pack", "worn");
    let _ = json;
    restored.take_from_companion(id, bat).unwrap();
    assert_eq!(
        restored.npc(id).unwrap().gear.as_ref().unwrap().weapon,
        None
    );
    restored.give_companion(id, bat, Handover::Carry).unwrap();
    let npc = restored.npc(id).unwrap();
    assert!(npc.features.kit.is_none());
    assert_eq!(npc.gear.as_ref().unwrap().weapon, None);
    assert!(npc.gear.as_ref().unwrap().carried.contains(&bat));
}

/// BN `npc::stow_weapon` and `item::on_pickup`: a mug without a lid is full
/// only in a hand. Give one to a companion, let the companion put it away
/// and, in a second game, take it into the player's bag. The broth must lie
/// at the feet of whoever put the mug away, and the game must still load. A
/// new game has the same rule as an imported one.
#[test]
fn a_companion_spills_a_full_mug_that_leaves_the_hand() {
    for (taken, native) in [(false, true), (true, true), (false, false), (true, false)] {
        let (mut w, id) = camp(Wave::CURRENT);
        w.items.native_inventory = native;
        w.npc_mut(id).position = at(1, 1);
        wear_pack(&mut w);
        let mug = give_stored(&mut w, id, "mug", "weapon");
        let broth = w.map.catalog().item_kind("broth").unwrap();
        w.items.last_id += 1;
        let stack = crate::world::items::LiquidStack {
            id: w.items.last_id,
            kind: broth,
            charges: 2,
            poison: 0,
            marks: Default::default(),
        };
        w.items.cargo.get_mut(&mug).unwrap().contents = Some(stack);
        w.check_held_drinks().unwrap();
        let feet = if taken {
            w.take_from_companion(id, mug).unwrap();
            assert!(w.instance(mug).unwrap().position.is_none());
            assert_eq!(w.contents(mug), None);
            w.player
        } else {
            w.set_resident_grip(id, None, true, 0);
            assert!(w.npc(id).unwrap().gear.is_some());
            w.rebuild_companion_gear(id, None, None);
            assert!(w
                .npc(id)
                .unwrap()
                .gear
                .as_ref()
                .unwrap()
                .carried
                .contains(&mug));
            assert_eq!(w.cargo_contents(mug), None);
            // The player stands beside the companion and sees it.
            let who = w.npc(id).unwrap().name.clone();
            let item = w.map.catalog().item_kind("mug").unwrap();
            assert!(w.has_news(&crate::WorldNews::PutAway { who, item }));
            at(1, 1)
        };
        let broths: Vec<_> = w
            .items_at(feet)
            .iter()
            .filter(|&&(kind, _)| kind == broth)
            .map(|&(_, n)| n)
            .collect();
        assert_eq!(broths, [2], "taken: {taken}");
        w.check_held_drinks().unwrap();
    }
}

/// A mug that is sold out of the hand goes into the shop's store, which holds
/// no open drink. Put a held full mug there: the broth must lie at the feet
/// and not in the store, where no save may have it.
#[test]
fn a_full_mug_spills_when_it_goes_from_the_hand_into_a_store() {
    let (mut w, _) = camp(Wave::CURRENT);
    w.items.native_inventory = true;
    let mug = carry_item(&mut w, "mug");
    w.items.equip_weapon(Some(mug));
    let broth = w.map.catalog().item_kind("broth").unwrap();
    w.items.last_id += 1;
    let stack = crate::world::items::LiquidStack {
        id: w.items.last_id,
        kind: broth,
        charges: 2,
        poison: 0,
        marks: Default::default(),
    };
    w.items.isolate(mug).contents = Some(stack);
    w.store_stocked_container(mug).unwrap();
    assert_eq!(w.cargo_contents(mug), None);
    assert!(w.items_at(w.player).contains(&(broth, 2)));
    w.check_held_drinks().unwrap();
}

/// A forced replacement must not bypass NO_TAKEOFF. Try the same coat
/// through both operations and verify that refusing either changes nothing.
#[test]
fn locked_clothing_and_no_unwield_cannot_be_taken() {
    let (mut w, id) = camp(Wave::CURRENT);
    w.npc_mut(id).position = at(1, 1);
    let glued = give_stored(&mut w, id, "glued", "weapon");
    let coat = give_stored(&mut w, id, "locked_coat", "worn");
    let replacement = carry_item(&mut w, "coat_b");
    let before = snap_json(&w);
    assert_eq!(w.take_from_companion(id, glued), Err(KitRefusal::HeldFast));
    assert_eq!(
        w.take_from_companion(id, coat),
        Err(KitRefusal::CannotLetGo)
    );
    assert_eq!(
        w.give_companion(id, replacement, Handover::Wear),
        Err(KitRefusal::CannotLetGo)
    );
    assert_eq!(snap_json(&w), before);
}

/// Checks Engagement::Hit respects `struck_until` and expires after 60,000 moves.
#[test]
fn hit_engagement_uses_struck_until_and_expires() {
    let (mut w, id) = camp(Wave::CURRENT);
    w.edit_companion_rules(Who::One(id), RuleEdit::Engagement(Engagement::Hit))
        .unwrap();
    w.spawn_monster(at(10, 1), "ogre").unwrap();
    wait(&mut w, 1);
    assert_eq!(w.npc(id).unwrap().position, at(2, 1));
    assert_eq!(w.zombies[0].timers.struck_until, 0);

    // Mark struck (as melee miss / ranged miss / monster attack does).
    w.mark_struck(0);
    assert!(w.zombies[0].timers.struck_until > w.elapsed_moves);
    let saved = w.snapshot().unwrap();
    let json = serde_json::to_string(&saved).unwrap();
    let mut bad: Value = serde_json::from_str(&json).unwrap();
    bad["zones"][0]["monsters"][0]["timers"]["struck_until"] = json!(w.elapsed_moves + 60_001);
    let bad_snap: WorldSnapshot = serde_json::from_value(bad).unwrap();
    let mut check_w = camp(Wave::CURRENT).0;
    assert!(check_w
        .restore_snapshot(&bad_snap, |_| anyhow::bail!("no other zone"))
        .is_err());

    // After 60,000 moves, mark expires.
    w.advance_time(60_000).unwrap();
    assert!(w.zombies[0].timers.struck_until <= w.elapsed_moves);
}

/// Checks rules, place, rest and snapshot round-trip, plus tamper refusals.
#[test]
fn orders_and_rules_round_trip_and_refuse_tampering() {
    let (mut w, id) = camp(Wave::CURRENT);
    w.edit_companion_rules(Who::One(id), RuleEdit::Engagement(Engagement::All))
        .unwrap();
    w.edit_companion_rules(Who::One(id), RuleEdit::Aim(Aim::Precise))
        .unwrap();
    w.edit_companion_rules(Who::One(id), RuleEdit::Force(AllyRule::UseGuns, false))
        .unwrap();
    w.command(Who::One(id), Order::Go(at(7, 1))).unwrap();
    let restored = round_trip(&w);
    assert_eq!(snap_json(&w), snap_json(&restored));

    // Restoring default rules clears profile.
    w.edit_companion_rules(Who::One(id), RuleEdit::Engagement(Engagement::Close))
        .unwrap();
    w.edit_companion_rules(Who::One(id), RuleEdit::Aim(Aim::WhenConvenient))
        .unwrap();
    w.edit_companion_rules(Who::One(id), RuleEdit::Force(AllyRule::UseGuns, false))
        .unwrap();
    assert!(w.npc(id).unwrap().profile().is_none());

    // Tamper: reserve 101 rejected.
    w.edit_companion_rules(Who::One(id), RuleEdit::Reserve(25))
        .unwrap();
    let mut bad: Value = serde_json::from_str(&snap_json(&w)).unwrap();
    bad["community"]["npcs"][0]["features"]["profile"]["rules"]["reserve"] = json!(101);
    let bad_snap: WorldSnapshot = serde_json::from_value(bad).unwrap();
    assert!(camp(Wave::CURRENT)
        .0
        .restore_snapshot(&bad_snap, |_| anyhow::bail!("no other zone"))
        .is_err());

    // Tamper: place outside map rejected.
    let mut bad: Value = serde_json::from_str(&snap_json(&w)).unwrap();
    bad["community"]["npcs"][0]["features"]["orders"]["place"] = json!({"x": 99, "y": 99});
    let bad_snap: WorldSnapshot = serde_json::from_value(bad).unwrap();
    assert!(camp(Wave::CURRENT)
        .0
        .restore_snapshot(&bad_snap, |_| anyhow::bail!("no other zone"))
        .is_err());
}

/// Ensures pre-wave games (0.208.0) reject orders state and leave follow distance at 1.
#[test]
fn earlier_wave_rejects_orders_and_keeps_follow_distance_one() {
    let (mut w, id) = camp(Wave::of_release("0.208.0").unwrap());
    assert!(!w.companion_orders_active());
    w.npc_mut(id).position = at(3, 1);
    wait(&mut w, 3);
    assert_eq!(w.npc(id).unwrap().position, at(1, 1));
    assert_eq!(
        w.command(Who::One(id), Order::Go(at(5, 1))),
        Err(OrderRefusal::NobodyHears)
    );
}

/// Ordering `Go` to a companion's own square (even while webbed) switches the
/// companion to `Duty::Guard` immediately so the save remains valid.
#[test]
fn go_to_own_square_guards_and_saves_cleanly() {
    let (mut w, id) = camp(Wave::CURRENT);
    let here = w.npc(id).unwrap().position;
    w.command(Who::One(id), Order::Go(here)).unwrap();
    assert_eq!(w.npc(id).unwrap().duty, Duty::Guard);
    assert_eq!(w.companion_place(id), Some(here));
    let restored = round_trip(&w);
    assert_eq!(snap_json(&w), snap_json(&restored));
}

/// Refusing to hand over an equipped item with a burning fuse must fail cleanly
/// before dropping it on the floor.
#[test]
fn refused_handover_of_burning_item_leaves_equipped_state_untouched() {
    let (mut w, id) = camp(Wave::CURRENT);
    w.npc_mut(id).position = at(1, 1);
    give_stored(&mut w, id, "coat_a", "worn");
    let item = carry_item(&mut w, "bat");
    assert!(matches!(
        w.toggle_instance(item),
        crate::Outcome::Wielded(_)
    ));
    assert!(w.instance(item).unwrap().equipped);
    w.enable_ranged().unwrap();
    let stats = crate::ExplosionStats {
        damage: 10,
        radius: 1,
        fuse: 5,
        fragment_damage: 0,
        fragment_range: 0,
        fragment_type: crate::DamageType::Bash,
        fragment_armor_percent: 0,
    };
    w.arm_explosive("bat".into(), w.player, stats, Some(item));
    assert!(w.fuse_burning(item));
    assert_eq!(
        w.handover(id, item, Handover::Carry),
        Err(KitRefusal::CannotLetGo)
    );
    assert_eq!(
        w.give_companion(id, item, Handover::Carry),
        Err(KitRefusal::CannotLetGo)
    );
    let inst = w.instance(item).unwrap();
    assert!(inst.equipped);
    assert!(inst.position.is_none());
}

/// What: a resident puts on and takes off power armor by BN's rules. Why: BN
/// asks `can_wear` and `can_takeoff` of anyone. How: a part needs the frame
/// first, and the frame stays while the part hangs on it.
#[test]
fn a_resident_wears_power_armor_in_order() {
    let (mut w, id) = camp(Wave::CURRENT);
    w.npc_mut(id).position = at(1, 1);
    let pack_kind = w.map.catalog().item_kind("pack").unwrap();
    let pack = w.give_starting_item(pack_kind).unwrap();
    assert!(matches!(
        w.apply(Action::ToggleInstance(pack)),
        crate::Outcome::Worn(_)
    ));
    let part = carry_item(&mut w, "suit_part");
    assert_eq!(
        w.give_companion(id, part, Handover::Wear),
        Err(KitRefusal::CannotWear(crate::WearDenial::NeedsExoskeleton))
    );
    let frame = carry_item(&mut w, "suit_frame");
    w.give_companion(id, frame, Handover::Wear).unwrap();
    w.give_companion(id, part, Handover::Wear).unwrap();
    assert_eq!(
        w.take_from_companion(id, frame),
        Err(KitRefusal::CannotWear(crate::WearDenial::ComponentsWorn))
    );
    let mut w = round_trip(&w);
    w.take_from_companion(id, part).unwrap();
    w.take_from_companion(id, frame).unwrap();
}

/// What: a recruited `Duty::Guard` ally with `orders.place == None` who fell
/// asleep must restore cleanly, while unrecruited strangers and vehicle
/// passengers with `orders.rest` are still rejected. Why: during
/// `restore_community`, `world.community.state` holds only the starting state,
/// so `orders::check` must consult `case.saved` and `snapshot.rs` must re-check
/// `orders.rest` after `restore_vehicles`. How: recruit via `NpcAction::Follow`
/// with mission events enabled, transition to `Duty::Guard` with `place: None`,
/// sleep, round-trip against the fresh start world, and tamper-test stranger
/// and vehicle-passenger saves.
#[test]
fn recruited_guard_without_place_sleeps_and_restores_cleanly() {
    use crate::community::NpcAction;
    let fresh_world = || {
        let rows = ["..............", "..............", ".............."];
        let mut w = world_with(&rows, at(1, 1), Wave::CURRENT);
        w.enable_mission_events(None).unwrap();
        let id = w.spawn_npc("guard", at(2, 1)).unwrap();
        let npc = w.npc_mut(id);
        npc.strength = 8;
        npc.hp = npc.max_hp();
        (w, id)
    };
    let (mut w, id) = fresh_world();
    w.interact_npc(id, NpcAction::Follow).unwrap();
    // Simulate a recruited guard without `orders.place` (e.g. legacy border stranding).
    w.npc_mut(id).duty = Duty::Guard;
    assert_eq!(w.companion_place(id), None);
    w.edit_companion_rules(Who::One(id), RuleEdit::Toggle(AllyRule::AllowSleep))
        .unwrap();
    w.npc_mut(id).needs.fatigue = 382;
    w.advance_time(300 * MOVES_PER_TURN).unwrap();
    assert_eq!(w.companion_rest(id), Some(RestView::Asleep));
    assert_eq!(w.companion_place(id), None);

    let snap = w.snapshot().unwrap();
    let bytes = serde_json::to_string(&snap).unwrap();
    let parsed: WorldSnapshot = serde_json::from_str(&bytes).unwrap();
    let (mut restored, _) = fresh_world();
    restored
        .restore_snapshot(&parsed, |_| anyhow::bail!("no other zone"))
        .unwrap();
    assert_eq!(snap_json(&w), snap_json(&restored));

    // An unrecruited Guard stranger with `place: None` and `rest: asleep` must fail.
    let (mut stranger, sid) = fresh_world();
    stranger.npc_mut(sid).needs.fatigue = 382;
    stranger.advance_time(100).unwrap();
    let mut bad: Value = serde_json::from_str(&snap_json(&stranger)).unwrap();
    bad["community"]["npcs"][0]["features"]["orders"] = json!({"rest": "asleep"});
    let bad_snap: WorldSnapshot = serde_json::from_value(bad).unwrap();
    let err = fresh_world()
        .0
        .restore_snapshot(&bad_snap, |_| anyhow::bail!("no other zone"))
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("invalid companion rest state"),
        "unexpected error: {err}"
    );

    // A saved vehicle passenger with `orders.rest` must fail after `restore_vehicles`.
    let car_catalog = VehicleCatalog::from_json(
        &json!([
            {"type":"vehicle_part","id":"frame","item":"bat","location":"structure","symbol":"+",
                "durability":100,"flags":["MOUNTABLE","INITIAL_PART"]},
            {"type":"vehicle_part","id":"bench","item":"bat","symbol":"#","durability":50,
                "flags":["SEAT","BOARDABLE","CONTROLS"]},
            {"type":"vehicle_part","id":"stool","item":"bat","symbol":"#","durability":50,
                "flags":["SEAT","BOARDABLE"]},
            {"type":"vehicle","id":"cart","name":"cart","parts":[
                {"x":0,"y":0,"parts":["frame","bench"]},
                {"x":-1,"y":0,"parts":["frame","stool"]}
            ]}
        ])
        .to_string(),
    )
    .unwrap();
    let car_world = || {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": ["..............", "..............", ".............."],
            "fill_ter": "t_floor"
        }))
        .unwrap();
        let mut w = World::new(spec.build(&data().0).unwrap(), at(4, 0)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(&data().0)).unwrap();
        w.seed_combat(1);
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_needs().unwrap();
        w.enable_vehicles(&car_catalog, Calendar::default())
            .unwrap();
        w.enable_community(&data().1).unwrap();
        let rules = Arc::make_mut(&mut w.community.as_mut().unwrap().data.0);
        for class in rules.classes.values_mut() {
            class.dexterity = super::super::defense::Dexterity::Saved(8);
            class.bravery = Some(0);
        }
        w.enable_mission_events(None).unwrap();
        w.spawn_vehicle("cart", at(4, 1), crate::Direction::East, 0)
            .unwrap();
        let id = w.spawn_npc("guard", at(3, 0)).unwrap();
        let npc = w.npc_mut(id);
        npc.strength = 8;
        npc.hp = npc.max_hp();
        (w, id)
    };
    let (mut cw, cid) = car_world();
    cw.interact_npc(cid, NpcAction::Follow).unwrap();
    assert_eq!(
        cw.apply(Action::Step(crate::Direction::South)),
        crate::Outcome::Moved
    );
    let vid = cw.vehicles().next().unwrap().id;
    cw.vehicle_action(vid, crate::vehicles::VehicleAction::Board)
        .unwrap();
    assert!(cw.is_vehicle_passenger(cid));
    cw.npc_mut(cid).needs.fatigue = 382;
    let mut bad_car: Value = serde_json::from_str(&snap_json(&cw)).unwrap();
    bad_car["community"]["npcs"][0]["features"]["orders"] = json!({"rest": "asleep"});
    let bad_car_snap: WorldSnapshot = serde_json::from_value(bad_car).unwrap();
    let err = car_world()
        .0
        .restore_snapshot(&bad_car_snap, |_| anyhow::bail!("no other zone"))
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("invalid companion rest state"),
        "unexpected error: {err}"
    );
}

/// What: stranding a `Duty::Follow` companion across a zone border sets
/// `orders.place = Some(npc.position)` when valid, preserves an explicit
/// `Order::Go(dest)`, skips `orders` on pre-order waves, and survives sleeping
/// and snapshot restoration. Why: border stranding transitions `Follow -> Guard`
/// and must leave a valid guard post while keeping older waves clean. How:
/// cross to a second zone with a distant follower, verify `place`, return, let
/// them sleep, and round-trip against the fresh start world.
#[test]
fn border_stranding_sets_guard_post_and_survives_sleep_restore() {
    use crate::community::NpcAction;
    let make_floor = || {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": ["..............", "..............", ".............."],
            "fill_ter": "t_floor"
        }))
        .unwrap();
        World::new(spec.build(&data().0).unwrap(), at(0, 1)).unwrap()
    };
    let fresh_world = |wave: Wave| {
        let rows = ["..............", "..............", ".............."];
        let mut w = world_with(&rows, at(1, 1), wave);
        w.enable_mission_events(None).unwrap();
        let id = w.spawn_npc("guard", at(2, 1)).unwrap();
        let npc = w.npc_mut(id);
        npc.strength = 8;
        npc.hp = npc.max_hp();
        (w, id)
    };

    // Distant follower stranded on `valley` gets `orders.place = Some(pos)`.
    let (mut w, id) = fresh_world(Wave::CURRENT);
    w.interact_npc(id, NpcAction::Follow).unwrap();
    w.npc_mut(id).position = at(10, 1);
    w.enter_zone("away", Some(make_floor())).unwrap();
    assert_eq!(w.npc(id).unwrap().zone, "valley");
    assert_eq!(w.npc(id).unwrap().duty, Duty::Guard);
    assert_eq!(w.companion_place(id), Some(at(10, 1)));

    // Returning, letting them sleep, and restoring against fresh start succeeds.
    w.enter_zone("valley", None).unwrap();
    w.edit_companion_rules(Who::One(id), RuleEdit::Toggle(AllyRule::AllowSleep))
        .unwrap();
    w.npc_mut(id).needs.fatigue = 382;
    w.advance_time(300 * MOVES_PER_TURN).unwrap();
    assert_eq!(w.companion_rest(id), Some(RestView::Asleep));
    let snap = w.snapshot().unwrap();
    let parsed: WorldSnapshot =
        serde_json::from_str(&serde_json::to_string(&snap).unwrap()).unwrap();
    let (mut restored, _) = fresh_world(Wave::CURRENT);
    restored
        .restore_snapshot(&parsed, |_| Ok(make_floor()))
        .unwrap();
    assert_eq!(snap_json(&w), snap_json(&restored));

    // Existing `Order::Go(dest)` is preserved instead of overwritten by `at`.
    let (mut w2, id2) = fresh_world(Wave::CURRENT);
    w2.interact_npc(id2, NpcAction::Follow).unwrap();
    w2.command(Who::One(id2), Order::Go(at(9, 1))).unwrap();
    assert_eq!(w2.npc(id2).unwrap().duty, Duty::Follow);
    w2.enter_zone("away", Some(make_floor())).unwrap();
    assert_eq!(w2.npc(id2).unwrap().duty, Duty::Guard);
    assert_eq!(w2.companion_place(id2), Some(at(9, 1)));

    // Earlier wave without companion orders leaves `features.orders == None`.
    let (mut old, old_id) = fresh_world(Wave::of_release("0.208.0").unwrap());
    old.interact_npc(old_id, NpcAction::Follow).unwrap();
    old.npc_mut(old_id).position = at(10, 1);
    old.enter_zone("away", Some(make_floor())).unwrap();
    assert_eq!(old.npc(old_id).unwrap().duty, Duty::Guard);
    assert!(old.npc(old_id).unwrap().features.orders.is_none());
    let old_snap = old.snapshot().unwrap();
    let (mut old_restored, _) = fresh_world(Wave::of_release("0.208.0").unwrap());
    old_restored
        .restore_snapshot(&old_snap, |_| Ok(make_floor()))
        .unwrap();
}

/// Followers in earshot hear BN chat commands. A posted guard and a distant
/// follower keep their rules. The original group command still reaches the guard.
#[test]
fn chat_distinguishes_the_travelling_party_from_the_whole_team() {
    let row = "........................................";
    let mut world = world_with(&[row, row, row], at(0, 1), Wave::CURRENT);
    let [near, guard, far] = [at(1, 0), at(1, 2), at(36, 1)].map(|point| {
        let id = world.spawn_npc("guard", point).unwrap();
        let npc = world.npc_mut(id);
        npc.strength = 8;
        npc.hp = npc.max_hp();
        npc.duty = Duty::Follow;
        id
    });
    world.npc_mut(guard).duty = Duty::Guard;
    world.set_order_place(guard, Some(at(1, 2)));
    assert!(world.obeys_player(guard));
    assert_eq!(world.followers_in_earshot(), [near]);
    let no_guns = RuleEdit::Force(AllyRule::UseGuns, false);
    world.edit_companion_rules(Who::Followers, no_guns).unwrap();
    assert!(!world.npc(near).unwrap().rules().allows(AllyRule::UseGuns));
    for id in [guard, far] {
        assert!(world.npc(id).unwrap().rules().forced.is_empty());
    }
    world
        .edit_companion_rules(Who::Followers, RuleEdit::ClearOverrides)
        .unwrap();
    assert!(world.npc(near).unwrap().rules().forced.is_empty());
    assert_eq!(world.elapsed_moves(), 0);
    for order in [Order::Awake, Order::Danger, Order::AsYouWere] {
        let before = world.elapsed_moves();
        let cost = world.elapsed_cost(MOVES_PER_TURN);
        assert_eq!(world.command(Who::Followers, order).unwrap().heard, [near]);
        assert_eq!(world.elapsed_moves() - before, u64::from(cost));
        for id in [guard, far] {
            assert!(world.npc(id).unwrap().rules().forced.is_empty());
        }
    }
    let report = world.command(Who::Everyone, Order::Danger).unwrap();
    assert!(report.heard.contains(&guard));
    assert!(!report.heard.contains(&far));
    assert_eq!(
        world
            .npc(guard)
            .unwrap()
            .rules()
            .forced
            .get(&AllyRule::AvoidDoors),
        Some(&true)
    );
}

/// What: a game opens again after the survivor has stolen something. Why: the
/// thing left the pockets of the resident without a record, and the save check
/// then refused the game for good. How: steal the mug of a resident of the
/// start and load the game, also without the record as releases before 0.219.0
/// have written it.
#[test]
fn a_game_opens_after_a_theft() {
    let start = |wave| {
        let (mut w, id) = camp(wave);
        let npc = w.npc_mut(id);
        npc.duty = Duty::Guard;
        npc.position = at(1, 1);
        give_stored(&mut w, id, "bat", "weapon");
        let mug = give_stored(&mut w, id, "mug", "carried");
        (w, id, mug)
    };
    let stolen = |wave| {
        (0..200)
            .map(|turns| {
                let (mut w, id, mug) = start(wave);
                (0..turns).for_each(|_| {
                    w.combat_state().rolls.below(2);
                });
                let outcome = w.steal_from_resident(id, 0).unwrap();
                (w, id, (outcome == crate::Steal::Taken).then_some(mug))
            })
            .find_map(|(w, id, mug)| Some((w, id, mug?)))
            .unwrap()
    };
    let save = |w: &World<'_>| serde_json::to_value(w.snapshot().unwrap()).unwrap();
    for (wave, forgiven) in [
        (Wave::CURRENT, false),
        (Wave::of_release("0.218.0").unwrap(), true),
    ] {
        let (w, id, mug) = stolen(wave);
        let open = |saved: &Value| {
            let saved: WorldSnapshot = serde_json::from_value(saved.clone()).unwrap();
            let mut opened = start(wave).0;
            opened.restore_snapshot(&saved, |_| unreachable!())?;
            anyhow::Ok(opened)
        };
        let kept = save(&w);
        let opened = open(&kept).unwrap();
        assert!(opened.instance(mug).is_some());
        let gear = opened.npc(id).unwrap().gear.as_ref().unwrap();
        assert!(!gear.carried.contains(&mug));
        assert_eq!(save(&opened), kept);

        let mut old = kept.clone();
        let features = old
            .pointer_mut("/community/npcs/0/features")
            .and_then(Value::as_object_mut)
            .unwrap();
        assert!(features.remove("kit").is_some());
        assert_eq!(open(&old).is_ok_and(|w| save(&w) == kept), forgiven);
    }
}

/// What: a save remains loadable after closing the door where a companion
/// previously settled (#341), while an out-of-bounds camp position is still
/// rejected. Why: `save.rs:441` required `standing_cost(camp.position)` even
/// though closing a doorway later is a legal action. How: settle a follower on
/// an open door, have them follow away, close the door with `Action::Close`,
/// reload the snapshot, and test an out-of-bounds camp coordinate.
#[test]
fn camp_under_closed_door_reloads_cleanly() {
    let mut w = world_with(&["...#...", "...'...", "...#..."], at(2, 1), Wave::CURRENT);
    let initial = w.clone();
    let id = w.spawn_npc("guard", at(3, 1)).unwrap();
    w.npc_mut(id).duty = Duty::Follow;
    w.npc_mut(id).strength = 8;
    w.npc_mut(id).hp = w.npc_mut(id).max_hp();
    assert_eq!(w.map.at(at(3, 1)).unwrap().terrain.id, "t_door_o");
    w.interact_npc(id, crate::community::NpcAction::Settle)
        .unwrap();
    assert_eq!(w.camp().unwrap().position, at(3, 1));
    w.interact_npc(id, crate::community::NpcAction::Follow)
        .unwrap();
    w.npc_mut(id).position = at(1, 1);
    assert_eq!(
        w.apply(Action::Close(crate::Direction::East)),
        crate::Outcome::Closed
    );
    assert_eq!(w.map.at(at(3, 1)).unwrap().terrain.id, "t_door_c");
    assert_ne!(w.npc(id).unwrap().position, at(3, 1));
    assert!(w.map.standing_cost(at(3, 1)).is_none());

    let snap = w.snapshot().unwrap();
    let mut reloaded = initial.clone();
    reloaded
        .restore_snapshot(&snap, |_| unreachable!())
        .expect("closed-door camp must reload");
    assert_eq!(reloaded.camp().unwrap().position, at(3, 1));
    assert_eq!(reloaded.map.at(at(3, 1)).unwrap().terrain.id, "t_door_c");

    let mut bad_json = serde_json::to_value(&snap).unwrap();
    let camps = bad_json["community"]["camps"].as_object_mut().unwrap();
    let first = camps.values_mut().next().unwrap();
    first["position"] = serde_json::json!({"x": 999, "y": 999});
    let bad: WorldSnapshot = serde_json::from_value(bad_json).unwrap();
    let err = initial
        .clone()
        .restore_snapshot(&bad, |_| unreachable!())
        .unwrap_err()
        .to_string();
    assert!(err.contains("invalid camp"), "{err}");
}
