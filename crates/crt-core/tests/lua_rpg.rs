#![cfg(feature = "lua")]
//! Use the shipped sources, a real player and a slow high-HP monster. The
//! victim's spawn stats and remaining HP must never be confused.
use crt_core::{
    mods::ModIndex, Action, Calendar, Catalog, Direction, MapSpec, Point, Survivor, World,
    ZombieStats,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};
const ID: &str = "rpg_system";
fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        ModIndex::discover(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods"))
            .unwrap()
            .resolve_existing(&[ID, "test_lua_hooks"])
            .unwrap()
            .load_with_maps()
            .unwrap()
            .0
    })
}
fn setup(strength: u8) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["....."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
    w.set_survivor(Survivor {
        strength,
        ..Survivor::new(data())
    })
    .unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.spawn_zombie(
        Point { x: 2, y: 0 },
        ZombieStats {
            hp: 300,
            speed: 1,
            vision_night: 1,
            melee_dice: 1,
            melee_dice_sides: 1,
            attack_cost: 100,
        },
    )
    .unwrap();
    w
}
fn game() -> World<'static> {
    let mut w = setup(8);
    assert!(w.lua_rpg().is_none() && w.lua_devices().is_empty());
    w.enable_lua(&data().start_lua(&[ID, "test_lua_hooks"]).unwrap())
        .unwrap();
    w
}
fn save(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn resume(w: &World) -> World<'static> {
    let mut next = game();
    next.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(save(&next), save(w));
    assert_eq!(next.lua_rpg(), w.lua_rpg());
    next
}
fn win(w: &mut World) {
    for _ in 0..150 {
        if w.kills() == 1 {
            break;
        }
        w.apply(Action::Step(Direction::East));
    }
    assert_eq!(w.kills(), 1);
    let r = w.lua_rpg().unwrap();
    assert_eq!(
        (r.kills, r.level, r.points, r.xp, r.slots),
        (1, 2, 1, 30, 1),
        "{:?}",
        w.lua_messages().collect::<Vec<_>>()
    );
    assert!(w.lua_messages().any(|s| s.contains("LEVEL UP!")));
}

/// Open two original menus, choose the warrior and allocate the first earned
/// point. Class and manual strength must both affect the real carrying limit.
#[test]
fn class_xp_and_assignment_are_recomputed_on_load() {
    let mut w = game();
    assert_eq!(w.lua_devices().len(), 1);
    let before = save(&w);
    let menu = w.lua_use_device(1, &[]).unwrap().unwrap();
    assert!(menu.title.contains("Lv 0"));
    assert_eq!(menu.options[&1].0, "Manage Class");
    assert_eq!(menu.options.len(), 4);
    assert_eq!(menu.options[&2].0, "Assign Traits (1 available)");
    assert_eq!(menu.options[&3].0, "Help");
    let classes = w.lua_use_device(1, &[1]).unwrap().unwrap();
    assert_eq!(classes.options.len(), 5);
    assert!(classes.options[&1].0.contains("Warrior"));
    assert!(w.lua_use_device(1, &[1, 6]).is_err());
    w.lua_use_device(1, &[1, 5]).unwrap();
    assert_eq!(save(&w), before);
    w.lua_use_device(1, &[1, 1]).unwrap();
    assert_eq!(w.lua_rpg().unwrap().class.as_deref(), Some("RPG_WARRIOR"));
    let base = w.load().capacity_mg;
    win(&mut w);
    assert!(w.load().capacity_mg > base);
    let mut next = resume(&w);
    let cap = next.load().capacity_mg;
    let menu = next.lua_use_device(1, &[1]).unwrap().unwrap();
    assert!(menu.options[&1].0.contains("Current: 9"));
    next.lua_use_device(1, &[1, 1]).unwrap();
    assert_eq!(next.lua_rpg().unwrap().assigned, [1, 0, 0, 0]);
    assert!(next.load().capacity_mg > cap);
    assert_eq!(next.survivor().unwrap().strength, 8);
    let before = save(&next);
    // With no points left, the first row opens the promotion list.
    let promotion = next.lua_use_device(1, &[1]).unwrap().unwrap();
    assert!(promotion.options[&1].0.contains("Berserker"));
    assert!(promotion.options[&1].0.contains("Lv 2/10"));
    assert!(promotion.options[&1].0.contains("Melee 0/6"));
    next.lua_use_device(1, &[1, 1]).unwrap();
    assert!(next
        .lua_messages()
        .any(|s| s.contains("don't meet the requirements")));
    assert_eq!(save(&next), before);
    resume(&next);
}

/// Class options must keep stable row ids even though the module enumerates
/// a Lua hash table. Recomputing the scout modifies elapsed action costs.
#[test]
fn class_order_and_requirements_are_consistent() {
    let mut weak = setup(7);
    weak.enable_lua(&data().start_lua(&[ID]).unwrap()).unwrap();
    weak.lua_use_device(1, &[1, 1]).unwrap();
    assert!(weak.lua_rpg().unwrap().class.is_none());
    assert_eq!(weak.elapsed_moves(), 0);
    let mut w = game();
    win(&mut w);
    let base = w.speed();
    w.lua_use_device(1, &[1, 4]).unwrap();
    assert_eq!(w.lua_rpg().unwrap().class.as_deref(), Some("RPG_SCOUT"));
    assert_eq!(w.speed(), base + 2);
    assert_eq!(w.perception(), 9);
    assert_eq!(w.movement_cost(100, false, false), 95);
    assert_eq!(resume(&w).speed(), base + 2);
}

/// Rebuild a real saved survivor for every malformed record. An unearned
/// level, unknown class or mismatched item may never overwrite the live save.
#[test]
fn rpg_progress_rejects_tampering_and_double_issuance() {
    let mut w = game();
    win(&mut w);
    for (key, value) in [
        ("level", json!(4)),
        ("slots", json!(2)),
        ("assigned", json!([2, 0, 0, 0])),
        ("xp", json!(7000)),
        ("class", json!("RPG_ASSASSIN")),
        ("interface", json!(2)),
        ("kills", json!(0)),
    ] {
        let mut v = save(&w);
        let text = &mut v["lua_storage"][ID]["avatar"]["text"];
        let mut r: Value = serde_json::from_str(text.as_str().unwrap()).unwrap();
        r[key] = value;
        *text = json!(r.to_string());
        let mut next = game();
        let before = save(&next);
        assert!(
            next.restore_snapshot(&serde_json::from_value(v).unwrap(), |_| unreachable!())
                .is_err(),
            "{key}"
        );
        assert_eq!(save(&next), before);
    }
    let mut issued = setup(8);
    issued
        .give_starting_item(data().item_kind("system_interface").unwrap())
        .unwrap();
    issued
        .enable_lua(&data().start_lua(&[ID]).unwrap())
        .unwrap();
    assert_eq!(issued.lua_devices().len(), 1);
}

/// Resume one second before the timer on a depleted survivor. The warrior
/// gains 150 per level exactly once in addition to the normal regeneration.
#[test]
fn warrior_recovery_is_anchored_to_the_clock() {
    let mut w = game();
    w.lua_use_device(1, &[1, 1]).unwrap();
    win(&mut w);
    w.advance_time(29900 - w.elapsed_moves() as u32).unwrap();
    let mut snapshot = save(&w);
    snapshot["survivor"]["stamina"] = json!(0);
    let mut next = game();
    next.restore_snapshot(
        &serde_json::from_value(snapshot).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    next.advance_time(99).unwrap();
    assert_eq!(next.survivor().unwrap().stamina, 0);
    next.advance_time(1).unwrap();
    let regen = data().stamina_rules().regen;
    assert_eq!(next.survivor().unwrap().stamina, 300 + regen);
    let mut resumed = resume(&next);
    resumed.advance_time(100).unwrap();
    assert_eq!(resumed.survivor().unwrap().stamina, 300 + 2 * regen);
}

fn pos(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn roster(party: bool) -> World<'static> {
    use crt_core::{character::CharacterProfile, community::CommunityCatalog};
    let spec: MapSpec = serde_json::from_value(
        json!({"rows":[".......",".......","......."],"fill_ter":"t_floor"}),
    )
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), pos(3, 1)).unwrap();
    let mut profile = CharacterProfile::valley(Survivor::new(data()), 0);
    profile.stats.intelligence = 10;
    for (id, level) in [
        ("melee", 6),
        ("unarmed", 5),
        ("dodge", 6),
        ("firstaid", 4),
        ("spellcraft", 6),
        ("computer", 6),
        ("throw", 5),
        ("cooking", 4),
        ("archery", 6),
        ("survival", 5),
        ("fabrication", 5),
        ("mechanics", 5),
    ] {
        profile.skills.insert(id.into(), level);
    }
    w.set_survivor(profile.survivor(data())).unwrap();
    w.enable_training(&profile).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_needs().unwrap();
    if party {
        let catalog=CommunityCatalog::from_json(&json!([
            {"type":"faction","id":"camp","name":"Camp","likes_u":2,"respects_u":1},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"guardian","name_suffix":"guardian","class":"helper","faction":"camp"}
        ]).to_string()).unwrap();
        w.enable_community(&catalog).unwrap();
        for at in [pos(2, 1), pos(3, 2), pos(6, 1)] {
            w.spawn_npc("guardian", at).unwrap();
        }
    }
    for at in [if party { pos(1, 1) } else { pos(2, 1) }, pos(4, 0)] {
        w.spawn_zombie(
            at,
            ZombieStats {
                hp: if party { 610 } else { 51000 },
                speed: 1,
                vision_night: 1,
                melee_dice: 1,
                melee_dice_sides: 1,
                attack_cost: 100,
            },
        )
        .unwrap();
    }
    w.enable_lua(&data().start_lua(&[ID]).unwrap()).unwrap();
    w
}

fn load_roster(party: bool, snapshot: Value) -> World<'static> {
    let mut fresh = roster(party);
    fresh
        .restore_snapshot(
            &serde_json::from_value(snapshot).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    fresh
}

/// Pre-wound two monsters with a high spawn maximum. Neither the level
/// calculation nor the NPC reward may use remaining HP as the XP basis.
fn wounded(party: bool) -> World<'static> {
    let mut state = save(&roster(party));
    state["zones"][0]["monsters"][0]["hp"] = if party { json!(100) } else { json!(1) };
    state["zones"][0]["monsters"][1]["hp"] = json!(1);
    load_roster(party, state)
}

fn veteran() -> World<'static> {
    let mut w = wounded(false);
    w.apply(Action::Step(Direction::West));
    w.apply(Action::Step(Direction::NorthEast));
    assert_eq!(w.kills(), 2);
    let r = w.lua_rpg().unwrap();
    assert_eq!((r.level, r.xp, r.points, r.slots), (10, 10200, 5, 3));
    w
}

/// Choose both promotions for each base from the shipped Lua menu. The
/// original abilities are replaced and each promotion costs one action.
#[test]
fn prestige_uses_the_old_class_stats_and_survives_reload() {
    let initial = veteran();
    for (base, paths) in [
        (1, ["BERSERKER", "GUARDIAN"]),
        (2, ["MYSTIC", "SCHOLAR"]),
        (3, ["ACROBAT", "ASSASSIN"]),
        (4, ["RANGER", "CRAFTSMAN"]),
    ] {
        let mut w = initial.clone();
        w.lua_use_device(1, &[1, base]).unwrap();
        let before = save(&w);
        let menu = w.lua_use_device(1, &[2]).unwrap().unwrap();
        assert_eq!(menu.options.len(), 4);
        w.lua_use_device(1, &[2, 4]).unwrap();
        assert!(w.lua_use_device(1, &[2, 5]).is_err());
        assert_eq!(save(&w), before);
        for (i, name) in paths.into_iter().enumerate() {
            let mut next = w.clone();
            let row = i as i32 + 1;
            let label = &menu.options[&row].0;
            assert!(
                label.to_ascii_uppercase().contains(name) && label.contains("(Prestige)"),
                "{label}"
            );
            next.lua_use_device(1, &[2, row]).unwrap();
            let r = next.lua_rpg().unwrap();
            assert_eq!(r.class.as_ref().unwrap(), &format!("RPG_{name}"));
            assert_eq!(r.points, 5);
            assert_eq!(
                next.elapsed_moves() - w.elapsed_moves(),
                u64::from(w.elapsed_cost(100))
            );
            if base == 3 {
                assert_eq!(next.speed(), w.speed() + 15);
                assert_eq!(next.movement_cost(100, false, false), 92);
            }
            if name == "BERSERKER" {
                assert!(next.attack_cost() < w.attack_cost());
            }
            let restored = load_roster(false, save(&next));
            assert_eq!(restored.lua_rpg(), next.lua_rpg());
            assert_eq!(restored.speed(), next.speed());
            assert_eq!(save(&restored), save(&next));
        }
    }
}

/// Two allies and an unrelated guard surround a survivor. Share odd
/// rewards in both directions and reload with the two distinct devices.
#[test]
fn companion_rewards_preserve_halves_without_rewarding_the_killer_twice() {
    use crt_core::community::NpcAction;
    let mut w = wounded(true);
    for id in 1..=2 {
        w.interact_npc(id, NpcAction::Follow).unwrap();
        let issued = w.npc(id).unwrap().rpg.unwrap().interface.unwrap();
        assert_eq!(
            w.item_id(w.cargo_item(issued).unwrap().kind),
            "system_interface"
        );
        w.lua_close_dialogue(id).unwrap();
        assert_eq!(w.npc(id).unwrap().rpg.unwrap().interface, Some(issued));
    }
    assert_eq!(w.lua_devices().len(), 1);
    w.apply(Action::Step(Direction::NorthEast));
    assert_eq!(w.kills(), 1);
    for id in 1..=2 {
        let ally = w.npc(id).unwrap().rpg.unwrap();
        assert_eq!(
            (
                ally.kills,
                ally.shared_kills,
                ally.xp,
                ally.half_xp,
                ally.level,
                ally.points
            ),
            (0, 1, 30, true, 2, 1)
        );
    }
    assert!(w.npc(3).unwrap().rpg.is_none());
    let mut w = load_roster(true, save(&w));
    w.advance_time(2000).unwrap();
    assert_eq!(w.kills(), 2, "{:?}", w.lua_messages().collect::<Vec<_>>());
    let r = w.lua_rpg().unwrap();
    assert_eq!(
        (r.kills, r.shared_kills, r.xp, r.half_xp),
        (1, Some(1), 91, true)
    );
    let killer = w.npc(1).unwrap().rpg.unwrap();
    assert_eq!(
        (killer.kills, killer.shared_kills, killer.xp, killer.half_xp),
        (1, 1, 91, true)
    );
    let ally = w.npc(2).unwrap().rpg.unwrap();
    assert_eq!(
        (ally.kills, ally.shared_kills, ally.xp, ally.half_xp),
        (0, 2, 61, false)
    );
    assert!(w.npc(3).unwrap().rpg.is_none());
    let saved = save(&w);
    assert_eq!(save(&load_roster(true, saved.clone())), saved);
    for (field, bad) in [
        ("kills", json!(2)),
        ("interface", json!(killer.interface)),
        ("points", json!(0)),
        ("shared_kills", json!(3)),
    ] {
        let mut invalid = saved.clone();
        invalid["community"]["npcs"][1]["rpg"][field] = bad;
        let mut fresh = roster(true);
        let before = save(&fresh);
        assert!(
            fresh
                .restore_snapshot(
                    &serde_json::from_value(invalid).unwrap(),
                    |_| unreachable!()
                )
                .is_err(),
            "{field}"
        );
        assert_eq!(save(&fresh), before);
    }
}

/// Simulate the old campaign rule before loading or restarting. Its
/// avatar-only progress cannot silently select the extended menu.
#[test]
fn legacy_progress_keeps_the_previous_choices_and_storage_shape() {
    let mut w = game();
    w.use_legacy_rpg().unwrap();
    w.lua_use_device(1, &[1, 1]).unwrap();
    let menu = w.lua_use_device(1, &[]).unwrap().unwrap();
    assert_eq!(menu.options.len(), 1);
    assert_eq!(menu.options[&1].0, "Close");
    let before = save(&w);
    assert!(!before["lua_storage"][ID]["avatar"]["text"]
        .as_str()
        .unwrap()
        .contains("shared_kills"));
    let mut fresh = game();
    assert!(fresh
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    fresh.use_legacy_rpg().unwrap();
    fresh
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(save(&fresh), before);
}

/// At the same saved tick fraction, compare the ranger's Lua callback
/// with the scout. The first deterministic sample succeeds and the second
/// fails, so a reload must never roll the same five-minute bonus twice.
#[test]
fn ranger_thirst_respects_the_threshold_and_replay_clock() {
    let mut scout = veteran();
    scout.lua_use_device(1, &[1, 4]).unwrap();
    let mut ranger = scout.clone();
    ranger.lua_use_device(1, &[2, 1]).unwrap();
    assert_eq!(ranger.mutation_effects().night_vision_range, 20.);
    for start in [39, 40] {
        let at_tick = |w: &World| {
            let mut w = w.clone();
            w.advance_time(29999 - w.elapsed_moves() as u32).unwrap();
            let mut v = save(&w);
            v["needs"]["thirst"] = json!(start);
            let mut restored = load_roster(false, v);
            restored.advance_time(1).unwrap();
            restored
        };
        let mut base = at_tick(&scout);
        let veteran = at_tick(&ranger);
        let expected = if start == 40 { 2 } else { 0 };
        assert_eq!(
            base.needs().unwrap().thirst - veteran.needs().unwrap().thirst,
            expected
        );
        let mut reloaded = load_roster(false, save(&veteran));
        base.advance_time(30000).unwrap();
        reloaded.advance_time(30000).unwrap();
        assert_eq!(
            base.needs().unwrap().thirst - reloaded.needs().unwrap().thirst,
            expected
        );
    }
}

fn soul_game() -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["....."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), pos(2, 0)).unwrap();
    let survivor = Survivor::new(data());
    w.set_survivor(survivor).unwrap();
    w.enable_training(&crt_core::character::CharacterProfile::valley(survivor, 0))
        .unwrap();
    w.enable_injuries().unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_lua(&data().start_lua(&[ID]).unwrap()).unwrap();
    w
}

/// The real Lua action removes the class before applying a three-day
/// penalty. Check normal decay, a mid-effect reload, and the last move.
#[test]
fn abandoning_a_class_applies_and_retires_each_soul_penalty_once() {
    let mut w = soul_game();
    let normal = w.load().capacity_mg;
    w.lua_use_device(1, &[1, 1]).unwrap();
    let before = w.elapsed_moves();
    let menu = w.lua_use_device(1, &[1]).unwrap().unwrap();
    assert_eq!(menu.options[&3].0, "✖ Abandon class");
    assert!(menu.options[&3].1.contains("3 days"));
    assert_eq!(w.damaged_soul_remaining(), 0);
    w.lua_use_device(1, &[1, 3]).unwrap();
    assert_eq!(w.elapsed_moves(), before + 100);
    assert_eq!(w.damaged_soul_remaining(), 25920000 - 100);
    assert!(w.lua_rpg().unwrap().class.is_none());
    assert!(w.load().capacity_mg < normal);
    assert_eq!(w.perception(), 4);
    assert_eq!(w.training().unwrap().effective_morale(), -20);
    assert!((2..=4).contains(&w.injuries().unwrap().pain()));
    assert_eq!(w.speed() + w.injuries().unwrap().speed_penalty(), 75);
    w.advance_time(40000).unwrap();
    assert_eq!(w.injuries().unwrap().pain(), 100);
    let mut loaded = soul_game();
    loaded
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(save(&w), save(&loaded));
    assert_eq!(loaded.training().unwrap().effective_morale(), -20);
    let remaining = loaded.damaged_soul_remaining() as u32;
    loaded.advance_time(remaining - 1).unwrap();
    assert_eq!(loaded.damaged_soul_remaining(), 1);
    assert_eq!(loaded.perception(), 4);
    assert_eq!(loaded.training().unwrap().effective_morale(), -20);
    loaded.advance_time(1).unwrap();
    assert_eq!(loaded.damaged_soul_remaining(), 0);
    assert!(loaded.lua_rpg().unwrap().damaged_soul_until.is_none());
    assert_eq!(loaded.perception(), 8);
    assert_eq!(loaded.training().unwrap().effective_morale(), 0);
    assert_eq!(loaded.load().capacity_mg, normal);
    assert!(loaded.injuries().unwrap().pain() > 0);
    assert_eq!(
        loaded.speed() + loaded.injuries().unwrap().speed_penalty(),
        100
    );
    assert_eq!(
        loaded
            .lua_messages()
            .filter(|s| s.contains("spiritual damage heals"))
            .count(),
        1
    );
}

/// BN checks core stats even while weakened. Re-enter through the real
/// class list and verify the duration cap, non-stacking morale, and load
/// rejection for both expired and impossibly long saved effects.
#[test]
fn damaged_soul_reapplication_caps_duration_and_cannot_forge_the_clock() {
    let mut w = soul_game();
    for _ in 0..2 {
        w.lua_use_device(1, &[1, 1]).unwrap();
        assert_eq!(w.lua_rpg().unwrap().class.as_deref(), Some("RPG_WARRIOR"));
        let end = w.elapsed_moves() + 25920000;
        w.lua_use_device(1, &[1, 3]).unwrap();
        assert_eq!(w.lua_rpg().unwrap().damaged_soul_until, Some(end));
        assert_eq!(w.training().unwrap().effective_morale(), -20);
        w.advance_time(45000).unwrap();
    }
    for invalid in [w.elapsed_moves(), w.elapsed_moves() + 25920001, u64::MAX] {
        let mut v = save(&w);
        let field = &mut v["lua_storage"][ID]["avatar"]["text"];
        let mut r: Value = serde_json::from_str(field.as_str().unwrap()).unwrap();
        r["damaged_soul_until"] = json!(invalid);
        *field = json!(r.to_string());
        let mut next = soul_game();
        let before = save(&next);
        assert!(next
            .restore_snapshot(&serde_json::from_value(v).unwrap(), |_| unreachable!())
            .is_err());
        assert_eq!(before, save(&next));
    }
}

/// A guard earns its own kill without sharing. Recruit it afterwards and
/// ensure its device drops once on the same square when dehydration kills it.
#[test]
fn a_neutral_kill_stays_private_and_the_issued_device_drops_on_death() {
    use crt_core::community::NpcAction;
    let mut w = wounded(true);
    w.advance_time(2000).unwrap();
    assert_eq!(w.kills(), 1);
    let guard = w.npc(1).unwrap().rpg.unwrap();
    assert_eq!((guard.kills, guard.xp, guard.interface), (1, 61, None));
    assert_eq!(w.lua_rpg().unwrap().xp, 0);
    assert!(w.npc(2).unwrap().rpg.is_none());
    w.interact_npc(1, NpcAction::Follow).unwrap();
    let device = w.npc(1).unwrap().rpg.unwrap().interface.unwrap();
    let mut v = save(&w);
    v["community"]["npcs"][0]["needs"]["thirst"] = json!(1199);
    let mut resumed = load_roster(true, v);
    resumed.advance_time(90000).unwrap();
    let resident = resumed.npc(1).unwrap();
    assert!(!resident.alive());
    assert_eq!(resident.rpg.unwrap().interface, None);
    assert!(resumed.cargo_item(device).is_none());
    assert_eq!(
        resumed.instance(device).unwrap().position,
        Some(resident.position)
    );
    let saved = save(&resumed);
    assert_eq!(save(&load_roster(true, saved.clone())), saved);
}

#[path = "lua_rpg/traits.rs"]
mod traits;

#[path = "lua_rpg/selection.rs"]
mod selection;

#[path = "lua_rpg/scaling.rs"]
mod scaling;
