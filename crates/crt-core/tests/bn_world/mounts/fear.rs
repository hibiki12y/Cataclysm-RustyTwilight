//! A frightened riding animal can refuse to approach a visible threat
//! or throw its rider. Exercise both paths through ordinary game actions.
use super::*;
use crt_core::{BodyPart, CombatCondition, Direction::North};

pub(super) fn game(save: &BnSave) -> World<'static> {
    game_with(save, |_| ())
}

/// `rules` adds what only a world without its other floors accepts.
pub(super) fn game_with(save: &BnSave, rules: impl FnOnce(&mut World<'static>)) -> World<'static> {
    let mut w = save.build_nearby(data()).unwrap();
    w.import_bn_save(save).unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_lifecycle(81).unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    rules(&mut w);
    w.enable_mobility(0).unwrap();
    w.enable_environment(save.calendar(), 9).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    save.populate_nearby(&mut w).unwrap();
    w.enable_web_fields().unwrap();
    w.enable_resident_webs().unwrap();
    w.enable_animal_mounts(save.base_height().unwrap()).unwrap();
    w.enable_animal_care().unwrap();
    w.enable_native_rescue_dogs().unwrap();
    w.enable_native_animal_followers().unwrap();
    w.enable_native_pet_leashes().unwrap();
    save.apply_combat_conditions(&mut w).unwrap();
    w.enable_mounted_travel().unwrap();
    w.enable_native_mount_fear().unwrap();
    w
}

fn copy(s: &BnSave, w: &World) -> World<'static> {
    let mut other = game(s);
    other
        .restore_snapshot(
            &serde_json::from_value(state(w)).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(state(w), state(&other));
    other
}

fn seeded(s: &BnSave, seed: u64) -> World<'static> {
    let mut w = game(s);
    let mut raw = state(&w);
    raw["mounts"]["fear"]["rolls"] = json!(seed);
    let snap: WorldSnapshot = serde_json::from_value(raw).unwrap();
    w.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    w
}

pub(super) fn pair() -> Value {
    let mut raw = rider();
    raw["player"]["skills"] = json!({"survival":4});
    raw["player"]["mounted_creature"] = json!(0);
    raw["player"]["effects"] = json!({"riding":effect("riding",1)});
    let m = &mut raw["active_monsters"][0];
    m.as_object_mut().unwrap().remove("tack_item");
    m["pos_abs"] = json!([-7, -7, 0]);
    m["mounted_player_id"] = json!(7);
    m["effects"] = json!({"ridden":effect("ridden",1),"pet":effect("pet",1)});
    raw["active_monsters"]
        .as_array_mut()
        .unwrap()
        .push(json!({"typeid":"mon_zombie","pos_abs":[-5,-7,0],"speed":1,"hp":40}));
    raw
}

fn enclosure(open: bool) -> BnSave {
    let f = Files::new();
    fs::remove_file(f.0.join("master.gsav")).unwrap();
    fs::remove_file(f.0.join("o.-1.-1")).unwrap();
    let terrain: Vec<_> = (0..144)
        .map(|i| {
            let x = i % 12;
            let y = i / 12;
            if (4..=6).contains(&x)
                && (4..=6).contains(&y)
                && !(y == 5 && (x == 5 || open && x == 6))
            {
                "t_wall"
            } else {
                "t_floor"
            }
        })
        .collect();
    f.map(&json!([{"version":30,"coordinates":[-1,-1,0],"terrain":terrain}]));
    let mut raw = pair();
    if !open {
        // An occupant blocks the only exit without obstructing vision.
        let mut terrain = terrain;
        terrain[66] = "t_floor";
        f.map(&json!([{"version":30,"coordinates":[-1,-1,0],"terrain":terrain}]));
        raw["active_monsters"]
            .as_array_mut()
            .unwrap()
            .push(json!({"typeid":"mon_dog","pos_abs":[-6,-7,0],"speed":1,"friendly":-1,"hp":10}));
    }
    f.write("test.sav", raw);
    f.load().unwrap()
}

/// Previewing the threat must consume no RNG. A blocked approach
/// spends twenty moves at the horse's speed without taking a step.
#[test]
fn mount_fear_refuses_approach_but_allows_retreat() {
    let s = native(pair()).unwrap();
    assert!(s.includes_native_mount_fear());
    let mut w = game(&s);
    let from = w.player();
    let before = state(&w);
    let east = from.neighbor(East).unwrap();
    assert!(!w.mount_will_move(east));
    assert!(w.mount_will_move(from.neighbor(West).unwrap()));
    assert!(w.mount_will_move(from.neighbor(North).unwrap()));
    assert!((w.mount_spook_chance(&w.monsters()[1]) - 5.9).abs() < 1e-9);
    assert!(w.walking_route(east).is_none());
    assert_eq!(state(&w), before);
    assert_eq!(w.apply(Action::Step(East)), Outcome::Blocked);
    assert_eq!(w.elapsed_moves(), 7);
    assert!(w.last_mount_refusal());
    assert_eq!(w.player(), from);
    let mut w = copy(&s, &w);
    assert!(w.last_mount_refusal());
    assert_eq!(w.apply(Action::Step(West)), Outcome::Moved);
    assert!(!w.last_mount_refusal());
}

/// A successful fall pays once, uses the only empty landing and
/// leaves the former mount behind. Replay each side of the turn boundary.
#[test]
fn mount_fear_replays_a_fall_and_wait_on_the_original_mount() {
    let s = enclosure(true);
    let mut w = seeded(&s, 9937);
    let from = w.player();
    w.advance_time(99).unwrap();
    assert!(w.is_riding() && w.last_mount_fall().is_none());
    let mut other = copy(&s, &w);
    for world in [&mut w, &mut other] {
        world.advance_time(1).unwrap();
        let fall = world.last_mount_fall().unwrap();
        assert_eq!(
            (fall.from, fall.to, fall.moves),
            (from, from.neighbor(East).unwrap(), 250)
        );
        assert_eq!(world.player(), fall.to);
        assert!(!world.is_riding());
        assert_eq!(world.posture(), Posture::Prone);
        assert_eq!(world.monsters()[0].position, from);
        assert_eq!(world.elapsed_moves(), 350);
        assert_eq!(world.combat_conditions()[&CombatCondition::Downed], 250);
        assert_eq!(
            state(world)["zones"][0]["monsters"][0]["timers"]["mount_wait"],
            600
        );
        assert_eq!(
            (fall.body_part, fall.foot, fall.damage),
            (BodyPart::LegL, false, 9)
        );
        assert_eq!(world.damage_taken(), fall.damage);
    }
    assert_eq!(state(&w), state(&other));
    let mut w = copy(&s, &w);
    assert!(w.last_mount_fall().is_some());
    assert!(!w.can_run() && !w.can_mount(West));
    w.advance_time(250).unwrap();
    assert!(w.last_mount_fall().is_none());
    assert_eq!(w.posture(), Posture::Standing);
    assert!(!w.combat_conditions().contains_key(&CombatCondition::Downed));
}

/// Both a permanent per-animal flag and the level-one horse upgrade
/// permit approach. The same hostile would throw an untrained horse.
#[test]
fn mount_fear_respects_combat_training_and_individual_flags() {
    for (key, value) in [
        ("training_level", json!(1)),
        ("monster_flags", json!([143])),
    ] {
        let mut raw = pair();
        raw["active_monsters"][0][key] = value;
        let save = native(raw).unwrap();
        let mut w = seeded(&save, 48);
        let p = w.player().neighbor(East).unwrap();
        assert!(w.mount_will_move(p));
        assert_eq!(w.mount_spook_chance(&w.monsters()[1]), 0.);
        assert_eq!(w.apply(Action::Step(East)), Outcome::Moved);
        assert_eq!(w.elapsed_moves(), 12);
        w.advance_time(100).unwrap();
        assert!(copy(&save, &w).is_riding());
    }
}

/// Check BN's order of operations. Multipliers apply to the threat
/// before subtracting the rider's attributes and two independent skills.
#[test]
fn mount_fear_combines_saddle_empathy_size_and_rider_skill() {
    for (kind, tack, empathy, driving, expected) in [
        ("mon_zombie", true, None, 0, 1.4),
        ("mon_zombie", false, Some("ANIMALEMPATH"), 0, 1.4),
        ("mon_zombie", false, Some("ANIMALEMPATH2"), 0, 0.),
        ("mon_zombie_hulk", false, None, 0, 14.9),
        ("mon_zombie_hulk", true, Some("ANIMALEMPATH"), 4, 1.1),
    ] {
        let mut raw = pair();
        raw["active_monsters"][1]["typeid"] = json!(kind);
        raw["player"]["skills"]["driving"] = json!(driving);
        if tack {
            raw["active_monsters"][0]["effects"]["monster_saddled"] = effect("monster_saddled", 1);
        }
        if let Some(id) = empathy {
            raw["player"]["mutations"] = json!({(id):{}});
        }
        let w = game(&native(raw).unwrap());
        let chance = w.mount_spook_chance(&w.monsters()[1]);
        assert!(
            (chance - expected).abs() < 1e-9,
            "{kind}, {tack}, {empathy:?}, {driving}: {chance}"
        );
        assert!(!w.mount_will_move(w.player().neighbor(East).unwrap()));
    }
}

/// The recovery attempt happens even on a light fall. A later request
/// to stand or walk also takes a turn and must never move the survivor.
#[test]
fn mount_fear_allows_immediate_recovery_and_a_second_attempt() {
    let s = enclosure(true);
    let mut w = seeded(&s, 48);
    w.advance_time(100).unwrap();
    assert_eq!(w.last_mount_fall().unwrap().moves, 250);
    assert_eq!(w.posture(), Posture::Standing);
    assert!(!w.combat_conditions().contains_key(&CombatCondition::Downed));
    let mut w = seeded(&s, 23250);
    w.advance_time(100).unwrap();
    let at = w.player();
    assert_eq!(w.posture(), Posture::Prone);
    let mut copy = copy(&s, &w);
    let elapsed = w.elapsed_cost(100);
    assert_eq!(w.apply(Action::Step(West)), Outcome::Waited);
    copy.set_posture(Posture::Standing).unwrap();
    for world in [&w, &copy] {
        assert_eq!(world.elapsed_moves(), 350 + u64::from(elapsed));
        assert_eq!(world.player(), at);
        assert_eq!(world.posture(), Posture::Standing);
        assert!(world.last_mount_fall().is_none());
        assert!(!world
            .combat_conditions()
            .contains_key(&CombatCondition::Downed));
    }
}

/// An occupied exit must not create overlapping actors or charge
/// the rider for falling when no valid dismount square exists.
#[test]
fn mount_fear_cannot_throw_a_rider_through_an_occupied_exit() {
    let s = enclosure(false);
    let mut w = seeded(&s, 48);
    let start = w.player();
    let before = state(&w);
    assert!(w.mount_spook_chance(&w.monsters()[1]) > 0.);
    w.advance_time(100).unwrap();
    assert_eq!(w.elapsed_moves(), 100);
    assert!(w.last_mount_fall().is_none());
    assert_ne!(
        state(&w)["mounts"]["fear"]["rolls"],
        before["mounts"]["fear"]["rolls"]
    );
    assert_eq!(copy(&s, &w).ridden_animal().unwrap().position, start);
}

/// A normal dismount parks the mount for five turns. Remounting
/// cancels its wait without adding a permanent order.
#[test]
fn mount_fear_dismount_wait_is_cleared_when_mounting_again() {
    let s = native(rider()).unwrap();
    let mut w = game(&s);
    w.mount_animal(East).unwrap();
    let until = w.elapsed_moves() + 500;
    w.dismount_animal(West).unwrap();
    assert_eq!(
        state(&w)["zones"][0]["monsters"][0]["timers"]["mount_wait"],
        until
    );
    assert_eq!(w.native_animal_following(&w.monsters()[0]), Some(false));
    let mut w = copy(&s, &w);
    w.mount_animal(East).unwrap();
    assert!(state(&w)["zones"][0]["monsters"][0]["timers"]
        .get("mount_wait")
        .is_none());
    assert!(copy(&s, &w).is_riding());
}

/// A forged landing, wait or rules fingerprint cannot change the
/// current campaign. A pre-fear campaign keeps its original behavior.
#[test]
fn mount_fear_rejects_invalid_saves_and_preserves_the_previous_revision() {
    let s = enclosure(true);
    let mut w = seeded(&s, 9937);
    w.advance_time(100).unwrap();
    let original = state(&w);
    let mut fresh = game(&s);
    let before = state(&fresh);
    for (path, bad) in [
        ("/mounts/fear/rules", json!(0)),
        ("/mounts/fear/last/to/x", json!(u16::MAX)),
        ("/mounts/fear/last/damage", json!(21)),
        ("/mounts/fear/last/moves", json!(100)),
        ("/mounts/fear/last/body_part", json!("eyes")),
        ("/zones/0/monsters/0/timers/mount_wait", json!(851)),
    ] {
        let mut raw = original.clone();
        *raw.pointer_mut(path).unwrap() = bad;
        let bad: WorldSnapshot = serde_json::from_value(raw).unwrap();
        assert!(
            fresh.restore_snapshot(&bad, |_| unreachable!()).is_err(),
            "{path}"
        );
        assert_eq!(state(&fresh), before);
    }
    let mut old = leashed_horse(&s);
    old.enable_mounted_travel().unwrap();
    assert!(!old.native_mount_fear_enabled());
    assert!(old.mount_will_move(old.player().neighbor(East).unwrap()));
    assert!(old
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert!(fresh
        .restore_snapshot(&old.snapshot().unwrap(), |_| unreachable!())
        .is_err());
}

/// Keep both actors in one native overmap tile and move the zombie
/// across the exact refusal and fear limits, with and without cover.
#[test]
fn mount_fear_uses_visible_hostiles_within_fifteen_or_ten_squares() {
    for (range, wall, allows, chance) in [
        (16, false, true, 0.),
        (15, false, false, 0.),
        (11, false, false, 0.),
        (10, false, false, 0.65),
        (10, true, true, 0.),
    ] {
        let files = Files::new();
        fs::remove_file(files.0.join("master.gsav")).unwrap();
        fs::remove_file(files.0.join("o.-1.-1")).unwrap();
        let mut terrain = vec!["t_floor"; 144];
        if wall {
            terrain[65] = "t_wall";
        }
        files.map(&json!([
            {"version":30,"coordinates":[-2,-1,0],"terrain":terrain},
            {"version":30,"coordinates":[-1,-1,0],"terrain":[["t_floor",144]]}
        ]));
        let mut raw = pair();
        raw["player"]["str_max"] = json!(1);
        raw["player"]["dex_max"] = json!(1);
        raw["player"]["skills"]["survival"] = json!(0);
        raw["player"]["abs_pos"] = json!([-20, -7, 0]);
        raw["active_monsters"][0]["pos_abs"] = json!([-20, -7, 0]);
        raw["active_monsters"][1]["pos_abs"] = json!([-20 + range, -7, 0]);
        files.write("test.sav", raw);
        let w = game(&files.load().unwrap());
        assert_eq!(
            w.mount_will_move(w.player().neighbor(East).unwrap()),
            allows,
            "{range}, {wall}"
        );
        let actual = w.mount_spook_chance(&w.monsters()[1]);
        assert!((actual - chance).abs() < 1e-9, "{range}, {wall}: {actual}");
    }
}

/// A BN world saved just after a fall starts prone. Import all five seconds
/// before enabling mounted travel, then check the exact expiry after a reload.
#[test]
fn mount_fear_keeps_a_full_native_knockdown_on_import() {
    let mut raw = rider();
    raw["player"]["effects"] = json!({"downed":effect("downed",1)});
    raw["player"]["effects"]["downed"]["12"]["duration"] = json!(5);
    let save = native(raw).unwrap();
    let w = game(&save);
    assert_eq!(w.posture(), Posture::Prone);
    assert_eq!(w.combat_conditions()[&CombatCondition::Downed], 500);
    let mut w = copy(&save, &w);
    w.advance_time(499).unwrap();
    assert_eq!(w.combat_conditions()[&CombatCondition::Downed], 1);
    assert_eq!(w.posture(), Posture::Prone);
    w.advance_time(1).unwrap();
    assert!(!w.combat_conditions().contains_key(&CombatCondition::Downed));
    assert_eq!(w.posture(), Posture::Standing);
}

/// BN `suffer_while_awake` throws down whoever carries more than four times
/// the capacity, each second. What: the fall of an imported survivor, who can
/// still put things down. Why: a survivor on the ground must not be stuck.
/// How: take four anvils of 54 kg, try to walk, reload, drop them, and walk.
/// One message tells of the fall, however long the survivor waits then.
/// An import by release 0.210.0 walks with the same load.
#[test]
fn a_crushing_load_throws_down_until_something_is_dropped() {
    let mut raw = rider();
    raw["active_monsters"] = json!([]);
    let new = native(raw).unwrap();
    let mut older = serde_json::to_value(&new).unwrap();
    rewind(&mut older, "0.210.0");
    let old: BnSave = serde_json::from_value(older).unwrap();
    for (save, falls) in [(&new, true), (&old, false)] {
        let mut w = game(save);
        let ids = heave(&mut w, "anvil", 4);
        assert_eq!(w.knocked_down(), falls);
        for told in [usize::from(falls), 0] {
            let news = w.take_news();
            let falls = news.iter().filter(|&n| *n == crt_core::WorldNews::Downed);
            assert_eq!(falls.count(), told);
            w.advance_time(400).unwrap();
            w.advance_time(400).unwrap();
        }
        let from = w.player();
        for _ in 0..12 {
            w.apply(Action::Step(West));
        }
        assert_eq!(w.player() == from, falls);
        if !falls {
            continue;
        }
        assert_eq!(w.posture(), Posture::Prone);
        let mut w = copy(save, &w);
        put_down(&mut w, ids[0]);
        assert!(w.load().weight_mg <= 4 * w.load().capacity_mg);
        w.advance_time(300).unwrap();
        assert!(!w.knocked_down());
        w.set_posture(Posture::Standing).unwrap();
        assert_eq!(w.apply(Action::Step(West)), Outcome::Moved);
    }
}

/// The same limit counts the rider, the load and the tack for the mount. The
/// rider of an overloaded horse stays on it, and most steps fail. As in BN a
/// fast horse can take one between two seconds. How: ride with three engines
/// of 300 kg, reload, drop one, and ride on.
#[test]
fn an_overloaded_mount_gives_way() {
    let mut raw = pair();
    raw["active_monsters"].as_array_mut().unwrap().truncate(1);
    let s = native(raw).unwrap();
    let mut w = game(&s);
    assert!(w.is_riding());
    let ids = heave(&mut w, "v12_combustion", 3);
    assert!(w.is_riding() && w.knocked_down());
    let mut steps = 0;
    for _ in 0..12 {
        steps += u8::from(w.apply(Action::Step(West)) == Outcome::Moved);
    }
    assert!(steps <= 6, "{steps}");
    w.advance_time(200).unwrap();
    let mut w = copy(&s, &w);
    assert!(w.is_riding() && w.knocked_down());
    put_down(&mut w, ids[0]);
    assert!(!w.knocked_down());
    assert_eq!(w.apply(Action::Step(West)), Outcome::Moved);
}

/// Take heavy things from the square to the north, and wait for a second.
fn heave(w: &mut World, id: &str, count: u32) -> Vec<u64> {
    let at = w.player().neighbor(North).unwrap();
    w.place_item_by_id(at, id, count).unwrap();
    let ids: Vec<_> = w.ground_instances_at(at).map(|it| it.id).collect();
    for &id in &ids {
        assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
    }
    w.apply(Action::Wait);
    ids
}

fn put_down(w: &mut World, id: u64) {
    let position = w.player();
    let outcome = w.apply(Action::Drop {
        id,
        count: 1,
        position,
    });
    assert!(matches!(outcome, Outcome::Dropped(_)), "{outcome:?}");
}
