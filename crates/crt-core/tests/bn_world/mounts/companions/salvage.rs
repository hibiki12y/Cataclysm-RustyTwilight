//! Check a native loadout through an actual EMP and a save without its BN files.
use super::*;

const WRECK: &str = "broken_turret_light";

fn salvage_world(s: &BnSave) -> World<'static> {
    let mut w = start(s);
    w.enable_death_effects().unwrap();
    w
}

/// Compare a live fuse with a replay from the previous revision. The new
/// rule changes only what remains and retains the displayed HP loss.
#[test]
fn an_emp_separates_destroyed_salvage_from_a_reusable_chassis() {
    let mut raw = scene(0, &[EMP]);
    raw["active_monsters"][0]["no_extra_death_drops"] = json!(true);
    let s = outdoors(raw);
    let mut w = salvage_world(&s);
    let at = w.monsters()[0].position;
    let left = throw_north(&mut w, EMP);
    w.advance_time(left - 1).unwrap();
    let mut resumed = resume_from(salvage_world(&s), &w);
    resumed.advance_time(1).unwrap();
    w.advance_time(1).unwrap();
    assert_eq!(state(&resumed), state(&w));
    assert_eq!((w.kills(), w.corpses().count()), (1, 0));
    assert!(w.monsters().is_empty());
    let damage = &w.combat_report().unwrap().attacks[0].damage[0];
    assert_eq!((damage.raw, damage.dealt), (53, 15));
    let id = on(&w, at, WRECK)[0];
    assert_eq!(w.wreck_damage(id), Some(3166));
    assert_eq!(units(&w, at, "9mmfmj"), 17);
    assert!(w.robot_item(id).is_none() && w.robot_deployment(id).is_none());
    assert_eq!(w.instances().filter(|it| it.position.is_some()).count(), 2);
    resume_from(salvage_world(&s), &w);

    // With the yield rules the turret leaves no body in either game, as
    // its death function is not the ordinary one in BN.
    let mut bare = start(&s);
    let left = throw_north(&mut bare, EMP);
    bare.advance_time(left).unwrap();
    assert_eq!((bare.kills(), bare.corpses().count()), (1, 0));
    resume_from(start(&s), &bare);

    // The previous revision is a game of 0.209.0.
    let mut earlier = serde_json::to_value(&s).unwrap();
    earlier["wave"] = serde_json::to_value(crt_core::Wave::of_release("0.209.0").unwrap()).unwrap();
    let earlier: BnSave = serde_json::from_value(earlier).unwrap();
    let mut old = start(&earlier);
    let left = throw_north(&mut old, EMP);
    old.advance_time(left).unwrap();
    assert_eq!((old.kills(), old.corpses().count()), (1, 1));
    assert!(on(&old, at, WRECK).is_empty() && on(&old, at, "9mmfmj").is_empty());
    resume_from(start(&earlier), &old);

    let mut off = salvage_world(&s);
    off.seed_combat(2);
    let left = throw_north(&mut off, EMP);
    off.advance_time(left).unwrap();
    assert_eq!(off.kills(), 0);
    let id = on(&off, at, "bot_turret_light")[0];
    assert_eq!(off.robot_item(id).unwrap().damage, 2001);
    assert!(off.wreck_damage(id).is_none());
    assert_eq!(units(&off, at, "9mmfmj"), 17);
    resume_from(salvage_world(&s), &off);
}

/// Keep existing loose rounds on a crowded tile. Only the bulky body
/// overflows and the next reload must not give the survivor extra ammo.
#[test]
fn salvage_overflows_per_object_and_merges_only_matching_ammunition() {
    let mut raw = scene(0, &[EMP]);
    raw["active_monsters"][0]["no_extra_death_drops"] = json!(true);
    let s = robot_drops::crowd_save(
        raw,
        json!([["t_floor", 144]]),
        json!([[6, 5, "f_indoor_plant"]]),
        json!([6,5,[{"typeid":"9mmfmj","charges":10}]]),
    );
    let mut w = salvage_world(&s);
    let at = w.monsters()[0].position;
    let left = throw_north(&mut w, EMP);
    w.advance_time(left).unwrap();
    assert_eq!(on(&w, at, "9mmfmj").len(), 1);
    assert_eq!(units(&w, at, "9mmfmj"), 27);
    assert_eq!(on(&w, at.neighbor(East).unwrap(), WRECK).len(), 1);
    resume_from(salvage_world(&s), &w);
}

/// Pickup, wear and a second save must retain the same physical chassis.
/// Out-of-range native and checkpoint damage must fail before play.
#[test]
fn imported_wreck_wear_is_exact_and_bounded_after_pickup() {
    let mut raw = scene(0, &[]);
    raw["active_monsters"] = json!([]);
    let s = robot_drops::crowd_save(
        raw.clone(),
        json!([["t_floor", 144]]),
        json!([]),
        json!([6,5,[{"typeid":WRECK,"damaged":583}]]),
    );
    let mut w = salvage_world(&s);
    let id = ids(&w, WRECK)[0];
    assert_eq!(w.wreck_damage(id), Some(583));
    assert_eq!(w.weapon_condition(id).unwrap().level, 1);
    let mut forged = state(&w);
    let record = &mut forged["zones"][0]["ground"][0]["object"];
    assert_eq!(record["damage"], 583);
    record["damage"] = json!(4001);
    let snap = serde_json::from_value(forged).unwrap();
    let err = salvage_world(&s)
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap_err();
    assert!(
        format!("{err:#}").contains("invalid item damage"),
        "{err:#}"
    );
    assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
    let mut resumed = resume_from(salvage_world(&s), &w);
    assert_eq!(resumed.wreck_damage(id), Some(583));
    assert_eq!(resumed.damage_weapon(id), Some(false));
    assert_eq!(resumed.wreck_damage(id), Some(1583));
    assert_eq!(resumed.weapon_condition(id).unwrap().level, 2);
    assert!(resumed.robot_deployment(id).is_none());
    resume_from(salvage_world(&s), &resumed);
    raw["player"]["inv"] = json!([{"typeid":WRECK,"damaged":4001}]);
    assert!(format!("{:#}", native(raw).unwrap_err()).contains("excessive BN wreck damage"));
}
