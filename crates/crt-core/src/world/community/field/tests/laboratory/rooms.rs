//! Reuse the mission's real security wing, including the pre-room revision.
use super::*;

fn start(seed: u64) -> (World<'static>, Building<'static>) {
    let d = data();
    let (book, owner) = d
        .data
        .community_catalog()
        .unwrap()
        .with_lab_rooms(FILES, None, &d.data, &d.maps, seed)
        .unwrap();
    let mut route = Building::mission_route(&d.data, &d.maps, &book, FILES, seed).unwrap();
    let mut w = base(&book, owner.as_deref().unwrap());
    let mut profile = crate::character::CharacterProfile::valley(crate::Survivor::new(&d.data), 1);
    profile.skills.insert("computer".into(), 10);
    w.set_survivor(profile.survivor(&d.data)).unwrap();
    w.enable_training(&profile).unwrap();
    w.enable_settlement(Default::default()).unwrap();
    w.enable_mission_events(None).unwrap();
    w.enable_mission_rewards().unwrap();
    (w, route.pop().unwrap())
}

/// The cell blocks and kennels replace bare rooms only in new campaigns.
/// Recover after reaching B2 and again after visiting B5, checking that
/// no pet food or mission documents respawn during either transition.
#[test]
fn lab_rooms_restore_the_cells_kennels_and_corridor() {
    let (_, old) = setup(FILES);
    assert!(ground(&old[0].fresh(-2).unwrap(), "dogfood").is_empty());
    let (initial, b) = start(42);
    let mut w = initial.clone();
    enter(&mut w, &b);
    assert_eq!(
        w.map()
            .at(Point { x: 63, y: 7 })
            .unwrap()
            .furniture
            .unwrap()
            .id,
        "f_locker"
    );
    change(&mut w, &b, Vertical::Down);
    assert_eq!(
        w.map().at(Point { x: 13, y: 5 }).unwrap().terrain.id,
        "t_door_bar_locked"
    );
    assert!(ground(&w, "tazer")
        .iter()
        .any(|(_, p)| *p == Point { x: 21, y: 8 }));
    change(&mut w, &b, Vertical::Down);
    let food = ground(&w, "dogfood");
    assert_eq!(food.len(), 2);
    assert!(food.iter().all(|(_, p)| *p == Point { x: 1, y: 3 }));
    assert_eq!(
        w.monsters()
            .iter()
            .filter(|m| m.kind.id() == "mon_dog_gshepherd")
            .count(),
        3
    );
    let logs = Point { x: 5, y: 19 };
    assert_eq!(w.map().at(logs).unwrap().terrain.id, "t_console");
    assert!(w.unlock_armory(logs).is_err());
    let mut w = reload(&w, &initial, &b);
    assert_eq!(ground(&w, "dogfood"), food);
    for _ in 0..2 {
        change(&mut w, &b, Vertical::Down);
    }
    let files = ground(&w, DOC);
    assert_eq!(files.len(), 1);
    change(&mut w, &b, Vertical::Down);
    assert_eq!(
        w.map()
            .at(Point { x: 33, y: 19 })
            .unwrap()
            .furniture
            .unwrap()
            .id,
        "f_sandbag_half"
    );
    assert_eq!(
        w.monsters().iter().filter(|m| m.kind.id() == BOSS).count(),
        1
    );
    let mut w = reload(&w, &initial, &b);
    change(&mut w, &b, Vertical::Up);
    assert_eq!(ground(&w, DOC), files);
    for _ in 0..2 {
        change(&mut w, &b, Vertical::Up);
    }
    assert_eq!(ground(&w, "dogfood"), food);
}

/// Seed zero selects the east armory. Walk from its control to the
/// formerly sealed racks and confirm the metal door stays unlocked.
#[test]
fn lab_rooms_armory_requires_its_own_console() {
    let (initial, b) = start(0);
    let mut w = initial.clone();
    enter(&mut w, &b);
    change(&mut w, &b, Vertical::Down);
    let at = Point { x: 13, y: 20 };
    let door = Point { x: 12, y: 19 };
    let inside = Point { x: 11, y: 19 };
    assert!(w.armory_console(at));
    assert!(!w.firebreak_console(at));
    assert!(w.unlock_armory(at).is_err());
    approach(&mut w, at);
    assert!(w.walking_route(inside).is_none());
    assert_eq!(w.map().at(door).unwrap().terrain.id, "t_door_metal_locked");
    assert!(w.unlock_armory(at).unwrap());
    assert!(w.walking_route(inside).is_some());
    let w = reload(&w, &initial, &b);
    assert_eq!(w.map().at(door).unwrap().terrain.id, "t_door_metal_c");
    assert!(w.walking_route(inside).is_some());
}

/// The original blood, bucket and rope share the same tiny room. A
/// neighboring armory's clipped damage must leave the earlier loot intact.
#[test]
fn lab_rooms_blood_and_loot_survive_the_section_offset() {
    let (initial, b) = start(12);
    let mut w = initial.clone();
    enter(&mut w, &b);
    for (z, x, y) in [(0, 64, 8), (-1, 21, 9)] {
        if z == -1 {
            change(&mut w, &b, Vertical::Down);
        }
        let at = Point { x, y };
        assert_eq!(w.map().blood_at(at), Some(2));
        assert_eq!(w.map().blood_stains().count(), 9);
        for (item, p) in [
            ("bucket", Point { x, y: y - 1 }),
            ("rope_30", at),
            ("corpse", at),
        ] {
            assert!(ground(&w, item).iter().any(|(_, pos)| *pos == p));
        }
    }
    let rope = ground(&w, "rope_30");
    let w = reload(&w, &initial, &b);
    assert_eq!(ground(&w, "rope_30"), rope);
    assert_eq!(w.map().blood_at(Point { x: 21, y: 9 }), Some(2));
    assert!(ground(&w, "large_repairkit")
        .iter()
        .any(|(_, p)| *p == Point { x: 9, y: 4 }));
}
