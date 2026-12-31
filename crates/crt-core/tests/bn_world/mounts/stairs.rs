//! Native mounted stairs use the flags of the riding animal, the
//! departure terrain and the matching passage on the destination floor.
use super::*;
use crt_core::{
    overmap::Vertical::{Down, Up},
    MountStairBlock::{Ladder, Stairs},
};

fn game(s: &BnSave) -> World<'static> {
    let mut w = fear::game(s);
    w.enable_native_pet_orders().unwrap();
    w.enable_native_pet_bags().unwrap();
    w.enable_native_pet_storage().unwrap();
    w.enable_native_pet_stairs().unwrap();
    w.enable_native_mount_stairs().unwrap();
    w
}

fn copy(s: &BnSave, w: &World) -> World<'static> {
    let mut other = game(s);
    let snap: WorldSnapshot = serde_json::from_value(state(w)).unwrap();
    other.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(state(w), state(&other));
    other
}

pub(super) fn column(kind: &str, top: &str, bottom: &str) -> Files {
    let files = native_column();
    fs::remove_file(files.0.join("master.gsav")).unwrap();
    fs::remove_file(files.0.join("o.-1.-1")).unwrap();
    files.map(&json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_floor",65],top,["t_floor",78]]}]));
    let lower = files.0.join("maps/-1.-1.-1/-1.-1.-1.map");
    fs::write(
        lower,
        json!([{"version":30,"coordinates":[-1,-1,-1],
        "terrain":[["t_floor",66],bottom,["t_floor",77]]}])
        .to_string(),
    )
    .unwrap();
    let mut raw = fear::pair();
    raw["player"]["mutations"] = json!({"SMALL2":{}});
    raw["active_monsters"].as_array_mut().unwrap().truncate(1);
    let m = &mut raw["active_monsters"][0];
    m["typeid"] = json!(kind);
    m["hp"] = json!(19);
    m["unique_name"] = json!("Cedar");
    files.write("test.sav", raw);
    files
}

/// Reject a horse on either passage and a dog on a ladder. The same
/// dog can descend a stair even when its return path requires a ladder.
#[test]
fn mounted_stairs_read_the_departure_terrain_and_both_directions() {
    for (kind, top, bottom, block) in [
        ("mon_horse", "t_stairs_down", "t_stairs_up", Some(Stairs)),
        ("mon_horse", "t_ladder_down", "t_ladder_up", Some(Ladder)),
        ("mon_dog", "t_ladder_down", "t_stairs_up", Some(Ladder)),
        ("mon_dog", "t_stairs_down", "t_ladder_up", None),
        ("mon_bee", "t_ladder_down", "t_ladder_up", None),
    ] {
        let s = column(kind, top, bottom).load().unwrap();
        let mut w = game(&s);
        let before = state(&w);
        assert!(s.includes_native_mount_stairs());
        assert_eq!(w.mount_stair_block(Down), block);
        assert_eq!(w.mount_stair_block(Up), None);
        assert_eq!(w.can_travel_native(Down), block.is_none());
        assert_eq!(w.can_travel_vertical(Down), block.is_none());
        assert_eq!(state(&w), before);
        assert_eq!(w.travel_native(Down).is_ok(), block.is_none());
        if block.is_some() {
            assert_eq!(state(&w), before);
            continue;
        }
        assert_eq!(w.elevation(), -1);
        let mut w = copy(&s, &w);
        assert_eq!(
            w.mount_stair_block(Up),
            (kind == "mon_dog").then_some(Ladder)
        );
        assert_eq!(w.travel_native(Up).is_ok(), kind == "mon_bee");
        assert_eq!(w.elapsed_moves(), 0);
        assert!(copy(&s, &w).is_riding());
    }
}

/// The native dog carries a physical saddle and a bag with one stone.
/// Reopening both landings must leave one animal with its original slot.
#[test]
fn mounted_stairs_keep_one_mount_and_its_gear_on_round_trips() {
    let files = column("mon_dog", "t_stairs_down", "t_stairs_up");
    edit_native(&files, "test.sav", |raw| {
        let m = &mut raw["active_monsters"][0];
        m["tack_item"] = json!({"typeid":"horse_tack"});
        m["storage_item"] = json!({"typeid":"fanny"});
        m["inv"] = json!([{"typeid":"rock","charges":1}]);
    });
    let s = files.load().unwrap();
    drop(files);
    let mut w = game(&s);
    let stamina = w.survivor().unwrap().stamina;
    let gear = serde_json::to_value(w.pet_bag(w.ridden_animal().unwrap()).unwrap()).unwrap();
    for (dir, to) in [
        (Down, [-6, -7, -1]),
        (Up, [-7, -7, 0]),
        (Down, [-6, -7, -1]),
        (Up, [-7, -7, 0]),
    ] {
        assert_eq!(w.native_stair_animals_staying(), Some(0));
        w.travel_native(dir).unwrap();
        w = copy(&s, &w);
        let m = w.ridden_animal().unwrap();
        assert_eq!(w.monster_origin(m), ("valley", 0));
        assert_eq!(w.monsters().len(), 1);
        assert_eq!(m.position, w.player());
        assert_eq!(w.map().absolute_position(m.position), Some(to));
        assert_eq!(w.pet_display_name(m), Some("Cedar"));
        assert!(m.saddled());
        assert_eq!(m.hp, 19);
        assert_eq!(serde_json::to_value(w.pet_bag(m).unwrap()).unwrap(), gear);
        assert_eq!(w.pet_bag(m).unwrap().contents.len(), 1);
        assert_eq!(w.survivor().unwrap().stamina, stamina);
        assert_eq!(w.elapsed_moves(), 0);
        assert_eq!(w.kills(), 0);
    }
}

/// An animal occupying the opposite stair can step aside. A hostile
/// creature or a missing destination blocks the transfer atomically.
#[test]
fn mounted_stairs_check_both_occupied_and_missing_landings() {
    for actor in [None, Some("mon_zombie"), Some("mon_dog")] {
        let files = column(
            "mon_dog",
            "t_stairs_down",
            if actor.is_some() {
                "t_stairs_up"
            } else {
                "t_wall"
            },
        );
        if let Some(kind) = actor {
            edit_native(&files, "test.sav", |raw| {
                raw["active_monsters"].as_array_mut().unwrap().push(json!({
                    "typeid":kind,"pos_abs":[-6,-7,-1],"friendly":if kind=="mon_dog"{-1}else{0},"hp":10
                }));
            });
        }
        let s = files.load().unwrap();
        let mut w = game(&s);
        let before = state(&w);
        let allowed = actor == Some("mon_dog");
        assert_eq!(w.can_travel_native(Down), allowed);
        assert_eq!(w.travel_native(Down).is_ok(), allowed);
        if allowed {
            let w = copy(&s, &w);
            assert_eq!(w.monsters().len(), 2);
            assert_ne!(w.monsters()[0].position, w.monsters()[1].position);
            assert_eq!(w.ridden_animal().unwrap().position, w.player());
        } else {
            assert_eq!(state(&w), before);
        }
    }
}

/// Explicit BN ordinal 138 grants ladder use. Older campaigns preserve
/// their original dismount requirement, and mixed revisions fail to load.
#[test]
fn mounted_stairs_honor_individual_flags_and_validate_rules() {
    let files = column("mon_horse", "t_ladder_down", "t_ladder_up");
    edit_native(&files, "test.sav", |raw| {
        raw["active_monsters"][0]["monster_flags"] = json!([138])
    });
    let s = files.load().unwrap();
    let mut old = fear::game(&s);
    let mut w = game(&s);
    assert!(!old.native_mount_stairs_enabled() && !old.can_travel_native(Down));
    assert!(old.travel_native(Down).is_err());
    assert!(w.native_mount_stairs_enabled() && w.can_travel_native(Down));
    assert!(w.enable_native_mount_stairs().is_err());
    let before = state(&w);
    let mut bad = before.clone();
    bad["mounts"]["stairs"] = json!(0);
    let bad: WorldSnapshot = serde_json::from_value(bad).unwrap();
    assert!(w.restore_snapshot(&bad, |_| unreachable!()).is_err());
    assert_eq!(state(&w), before);
    w.travel_native(Down).unwrap();
    assert!(copy(&s, &w).can_travel_native(Up));
    let mut raw = serde_json::to_value(&s).unwrap();
    raw.as_object_mut().unwrap().remove("native_mount_fear");
    let mixed: BnSave = serde_json::from_value(raw).unwrap();
    assert!(mixed.validate().is_err());
}

/// Entering a free stair landing still triggers its dissector. Check
/// the horse, rider and saved injuries after a reload and return trip.
#[test]
fn mounted_stairs_apply_landing_traps_even_at_zero_cost() {
    let files = column("mon_horse", "t_stairs_down", "t_stairs_up");
    edit_native(&files, "test.sav", |raw| {
        raw["active_monsters"][0]["monster_flags"] = json!([137]);
        raw["active_monsters"][0]["hp"] = json!(90);
    });
    let path = files.0.join("maps/-1.-1.-1/-1.-1.-1.map");
    let mut lower: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    lower[0]["traps"] = json!([[6, 5, "tr_dissector"]]);
    fs::write(path, lower.to_string()).unwrap();
    let s = files.load().unwrap();
    let create = || {
        let mut w = game(&s);
        w.enable_traps(8).unwrap();
        w
    };
    let mut w = create();
    let hp = w.hp();
    w.travel_native(Down).unwrap();
    assert_eq!(w.elapsed_moves(), 0);
    assert_eq!(w.hp(), hp);
    assert_eq!(
        w.trap_event().unwrap().monster.as_deref(),
        Some("mon_horse")
    );
    let injured = w.ridden_animal().unwrap().hp;
    assert!(injured < 90);
    let mut restored = create();
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(state(&w), state(&restored));
    restored.travel_native(Up).unwrap();
    assert_eq!(restored.ridden_animal().unwrap().hp, injured);
    assert_eq!(restored.hp(), hp);
}

fn obstruction() -> Files {
    let f = column("mon_dog", "t_stairs_down", "t_stairs_up");
    edit_native(&f, "test.sav", |raw| {
        raw["active_monsters"].as_array_mut().unwrap().push(json!({
            "typeid":"mon_zombie","pos_abs":[-6,-7,-1],"speed":1,"hp":10
        }));
    });
    f
}

/// An aligned stair goes straight to the nearest safe exit without a
/// prompt. Check the move debit and both positions on the restored floor.
#[test]
fn aligned_stairs_pass_a_hostile_without_a_second_key() {
    let f = obstruction();
    edit_native(&f, "test.sav", |save| {
        save["active_monsters"][1]["pos_abs"] = json!([-7, -7, -1]);
    });
    let path = f.0.join("maps/-1.-1.-1/-1.-1.-1.map");
    fs::write(
        path,
        json!([{"version":30,"coordinates":[-1,-1,-1],
        "terrain":[["t_floor",65],"t_stairs_up",["t_floor",78]]}])
        .to_string(),
    )
    .unwrap();
    let s = f.load().unwrap();
    let mut w = game(&s);
    let plan = w.native_stair_bypass(Down).unwrap();
    assert!(w.native_stair_push(Down).is_none());
    assert!(w.can_travel_native(Down));
    assert_eq!((plan.moves, plan.elapsed_moves), (20, 14));
    let before = state(&w);
    assert!(w.confirm_native_stair_push(Down, &plan).is_err());
    assert_eq!(state(&w), before);
    w.travel_native(Down).unwrap();
    let w = copy(&s, &w);
    assert_eq!(w.elapsed_moves(), 14);
    assert_eq!(w.map().absolute_position(w.player()), Some([-8, -8, -1]));
    assert_eq!(w.ridden_animal().unwrap().position, w.player());
    let blocker = w
        .monsters()
        .iter()
        .find(|m| m.kind.id() == "mon_zombie")
        .unwrap();
    assert_eq!(
        w.map().absolute_position(blocker.position),
        Some([-7, -7, -1])
    );
}

/// On foot, a hostile blocking an aligned or offset landing displaces the
/// survivor to a free neighbor for 120 moves, matching BN vertical_move (#386),
/// while pre-gate saves keep on-foot landings blocked.
#[test]
fn on_foot_stairs_pass_a_hostile_only_when_gated() {
    let foot = |aligned: bool| {
        let f = obstruction();
        edit_native(&f, "test.sav", |save| {
            save["player"]
                .as_object_mut()
                .unwrap()
                .remove("mounted_creature");
            save["player"]["effects"] = json!({});
            let pets = save["active_monsters"].as_array_mut().unwrap();
            pets[0]["mounted_player_id"] = json!(-1);
            pets[0]["pos_abs"] = json!([-5, -7, 0]);
            if aligned {
                pets[1]["pos_abs"] = json!([-7, -7, -1]);
            }
        });
        if aligned {
            let path = f.0.join("maps/-1.-1.-1/-1.-1.-1.map");
            fs::write(
                path,
                json!([{"version":30,"coordinates":[-1,-1,-1],
                "terrain":[["t_floor",65],"t_stairs_up",["t_floor",78]]}])
                .to_string(),
            )
            .unwrap();
        }
        f
    };

    // Aligned on-foot bypass
    let s = foot(true).load().unwrap();
    let mut w = game(&s);
    let plan = w.native_stair_bypass(Down).unwrap();
    assert!(w.native_stair_push(Down).is_none());
    assert!(w.can_travel_native(Down));
    assert_eq!(plan.moves, 120);
    w.travel_native(Down).unwrap();
    assert_eq!(w.elapsed_moves(), u64::from(plan.elapsed_moves));
    assert_eq!(w.map().absolute_position(w.player()), Some([-8, -8, -1]));
    let blocker = w
        .monsters()
        .iter()
        .find(|m| m.kind.id() == "mon_zombie")
        .unwrap();
    assert_eq!(
        w.map().absolute_position(blocker.position),
        Some([-7, -7, -1])
    );

    // Offset on-foot confirmation
    let s = foot(false).load().unwrap();
    let mut w = game(&s);
    let preview = w.native_stair_push(Down).unwrap();
    assert_eq!(preview.moves, 120);
    assert!(!w.can_travel_native(Down));
    assert!(w.travel_native(Down).is_err());
    w.confirm_native_stair_push(Down, &preview).unwrap();
    assert_eq!(w.elapsed_moves(), u64::from(preview.elapsed_moves));
    assert_eq!(w.map().absolute_position(w.player()), Some(preview.to));
    let blocker = w
        .monsters()
        .iter()
        .find(|m| m.kind.id() == "mon_zombie")
        .unwrap();
    assert_eq!(
        w.map().absolute_position(blocker.position),
        Some(preview.landing)
    );

    // Pre-gate wave keeps on-foot hostile landings blocked
    for aligned in [true, false] {
        let mut raw = serde_json::to_value(foot(aligned).load().unwrap()).unwrap();
        rewind(&mut raw, "0.242.0");
        let old_save: BnSave = serde_json::from_value(raw).unwrap();
        let mut w = game(&old_save);
        assert!(w.native_stair_bypass(Down).is_none());
        assert!(w.native_stair_push(Down).is_none());
        assert!(!w.can_travel_native(Down));
        assert!(w.travel_native(Down).is_err());
    }
}

/// No ordinary action can accept the warning. The confirmed move spends
/// twenty rider moves, keeps the hostile in place and survives a reload.
#[test]
fn mounted_stairs_require_confirmation_to_pass_a_hostile() {
    let s = obstruction().load().unwrap();
    let mut w = game(&s);
    let before = state(&w);
    let preview = w.native_stair_push(Down).unwrap();
    assert_eq!(preview.blocker, "mon_zombie");
    assert_eq!(preview.from, [-7, -7, 0]);
    assert_eq!(preview.landing, [-6, -7, -1]);
    assert_eq!(preview.to, [-7, -8, -1]);
    assert_eq!((preview.moves, preview.elapsed_moves), (20, 14));
    assert!(!w.can_travel_native(Down));
    assert!(w.travel_native(Down).is_err());
    assert_eq!(state(&w), before);
    w.confirm_native_stair_push(Down, &preview).unwrap();
    assert_eq!(w.elapsed_moves(), 14);
    let w = copy(&s, &w);
    assert_eq!(w.map().absolute_position(w.player()), Some(preview.to));
    assert_eq!(w.ridden_animal().unwrap().position, w.player());
    let blocker = w
        .monsters()
        .iter()
        .find(|m| m.kind.id() == "mon_zombie")
        .unwrap();
    assert_eq!(
        w.map().absolute_position(blocker.position),
        Some(preview.landing)
    );
}

/// Confirmation applies to one clock, one creature and one landing.
/// Every stale or altered prompt must leave the live world unchanged.
#[test]
fn mounted_stairs_discard_stale_or_forged_confirmations() {
    let f = obstruction();
    let s = f.load().unwrap();
    let mut w = game(&s);
    let preview = w.native_stair_push(Down).unwrap();
    let before = state(&w);
    assert!(w.confirm_native_stair_push(Up, &preview).is_err());
    for n in 0..4 {
        let mut bad = preview.clone();
        match n {
            0 => bad.to[1] += 1,
            1 => bad.from[2] -= 1,
            2 => bad.landing[2] += 1,
            _ => bad.elapsed_moves = 0,
        }
        assert!(w.confirm_native_stair_push(Down, &bad).is_err());
        assert_eq!(state(&w), before);
    }
    w.advance_time(1).unwrap();
    let before = state(&w);
    assert!(w.confirm_native_stair_push(Down, &preview).is_err());
    assert_eq!(state(&w), before);
    edit_native(&f, "test.sav", |raw| {
        raw["active_monsters"][1]["hp"] = json!(11);
    });
    let mut changed = game(&f.load().unwrap());
    let before = state(&changed);
    assert_ne!(changed.native_stair_push(Down).unwrap(), preview);
    assert!(changed.confirm_native_stair_push(Down, &preview).is_err());
    assert_eq!(state(&changed), before);
}

/// A wall, live trap, field or deep water cannot serve as a fallback
/// exit even when the occupied stair itself is safe.
#[test]
fn mounted_stairs_reject_a_sealed_or_dangerous_push_destination() {
    let f = obstruction();
    let preview = game(&f.load().unwrap()).native_stair_push(Down).unwrap();
    let path = f.0.join("maps/-1.-1.-1/-1.-1.-1.map");
    for kind in ["wall", "water", "trap", "field"] {
        let mut terrain = vec!["t_wall"; 144];
        terrain[66] = "t_stairs_up";
        terrain[0] = "t_floor";
        terrain[53] = match kind {
            "wall" => "t_wall",
            "water" => "t_water_dp",
            _ => "t_floor",
        };
        let mut floor = json!([{"coordinates":[-1,-1,-1],"version":30,"terrain":terrain}]);
        if kind == "trap" {
            floor[0]["traps"] = json!([[5, 4, "tr_dissector"]]);
        }
        if kind == "field" {
            floor[0]["fields"] = json!([5, 4, ["fd_fire", 2, 0]]);
        }
        fs::write(&path, floor.to_string()).unwrap();
        let mut w = game(&f.load().unwrap());
        let before = state(&w);
        assert!(w.native_stair_push(Down).is_none(), "{kind}");
        assert!(w.confirm_native_stair_push(Down, &preview).is_err());
        assert_eq!(state(&w), before);
    }
}

/// Hostile residents require the same explicit choice as monsters.
/// A neutral resident can never be pushed through this action.
#[test]
fn mounted_stairs_check_hostile_residents_before_confirmation() {
    for hostile in [false, true] {
        let f = column("mon_dog", "t_stairs_down", "t_stairs_up");
        let template = Files::new();
        fs::copy(template.0.join("o.-1.-1"), f.0.join("o.-1.-1")).unwrap();
        edit_native(&f, "o.-1.-1", |raw| {
            let n = &mut raw["npcs"][0];
            n["abs_pos"] = json!([-6, -7, -1]);
            n["attitude"] = json!(if hostile { 10 } else { 1 });
        });
        let s = f.load().unwrap();
        let mut w = game(&s);
        let step = w.native_stair_push(Down);
        assert_eq!(step.is_some(), hostile);
        if let Some(p) = step {
            assert_eq!(p.blocker, "Neighbor");
            w.confirm_native_stair_push(Down, &p).unwrap();
            assert_eq!(copy(&s, &w).elapsed_moves(), 14);
        }
    }
}

/// What: a level change on a mount. Why: BN sends `avatar_moves` with the
/// mount after a change of level. How: ride a dog down a stair.
#[test]
fn a_mounted_level_change_is_one_move_with_the_mount() {
    let s = column("mon_dog", "t_stairs_down", "t_ladder_up")
        .load()
        .unwrap();
    let mut w = game(&s);
    w.travel_native(Down).unwrap();
    let moves: Vec<_> = w
        .statistics()
        .unwrap()
        .rows()
        .filter_map(|(event, n)| match event {
            crt_core::Happening::Move { mount, z, .. } => Some((mount.clone(), *z, n)),
            _ => None,
        })
        .collect();
    assert_eq!(moves, [("mon_dog".to_owned(), -1, 1)]);
}
