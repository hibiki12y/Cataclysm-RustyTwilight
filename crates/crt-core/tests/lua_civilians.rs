#![cfg(feature = "lua")]
//! Original Civilians options, map generation, and the ten-second timer.
use crt_core::{
    mods::ModIndex, Action, Catalog, Direction, MapSpec, Outcome, Point, Survivor, World,
    ZombieStats,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};
fn data() -> &'static Catalog {
    static D: OnceLock<Catalog> = OnceLock::new();
    D.get_or_init(|| {
        ModIndex::discover(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods"))
            .unwrap()
            .resolve(&["civilians"])
            .unwrap()
            .load_with_maps()
            .unwrap()
            .0
    })
}
fn pt(x: u16) -> Point {
    Point { x, y: 0 }
}
fn fresh(chairs: bool) -> World<'static> {
    let d = data();
    let mut rows = vec![".".repeat(24); 12];
    if chairs {
        for y in [2, 4, 6, 8] {
            rows[y] = "..c.c.c.c.c.c.c.c.c.c...".into();
        }
    }
    let spec: MapSpec = serde_json::from_value(
        json!({"rows":rows,"fill_ter":"t_floor","furniture":{"c":"f_chair"}}),
    )
    .unwrap();
    World::new(spec.build(d).unwrap(), pt(0)).unwrap()
}
fn start(chairs: bool, active: bool) -> World<'static> {
    let mut w = fresh(chairs);
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_lifecycle(541).unwrap();
    if !chairs {
        w.spawn_zombie(
            pt(1),
            ZombieStats {
                hp: 1,
                speed: 50,
                vision_night: 1,
                melee_dice: 1,
                melee_dice_sides: 1,
                attack_cost: 100,
            },
        )
        .unwrap();
        w.spawn_monster(pt(4), "mon_civilian_zombiefighter")
            .unwrap();
    }
    if active {
        let runtime = data().start_lua(&["civilians"]).unwrap();
        assert!(!runtime.requires_vehicles());
        w.enable_lua(&runtime).unwrap();
    }
    w
}
fn save(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// A furnished room generates real civilian monsters only with approval.
/// Visit another area, reload against fresh maps and return without duplication.
#[test]
fn furniture_spawns_are_repeatable_on_new_and_parked_maps() {
    assert!(start(true, false).monsters().is_empty());
    let mut w = start(true, true);
    let n = w.monsters().len();
    assert!(n > 0);
    assert!(w
        .monsters()
        .iter()
        .all(|m| m.kind.id().starts_with("mon_civilian_")));
    assert!(w
        .monsters()
        .iter()
        .all(|m| (1..23).contains(&m.position.x) && (1..11).contains(&m.position.y)));
    w.advance_time(100).unwrap();
    w.enter_zone("prison", Some(fresh(true))).unwrap();
    assert!(!w.monsters().is_empty());
    assert!(w.monsters().iter().all(|m| matches!(
        m.kind.id(),
        "mon_civilian_prisoner" | "mon_civilian_zombiefighter"
    )));
    let mut copy = start(true, true);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| Ok(fresh(true)))
        .unwrap();
    assert_eq!(save(&copy), save(&w));
    copy.enter_zone("valley", None).unwrap();
    assert_eq!(copy.monsters().len(), n);
    copy.enter_zone("lab", Some(fresh(true))).unwrap();
    assert!(copy.monsters().is_empty());
}

/// A civilian approaches a fresh corpse on ten-second ticks. Resume just
/// before the first tick and verify it cancels the body's actual revival.
#[test]
fn civilian_pulping_walks_to_a_body_and_survives_reload() {
    let mut w = start(false, true);
    assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Killed);
    assert!(w.corpses().next().unwrap().revive_at.is_some());
    w.advance_time(999 - w.elapsed_moves() as u32).unwrap();
    assert_eq!(w.monsters()[0].position, pt(4));
    let mut copy = start(false, true);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    for game in [&mut w, &mut copy] {
        for _ in 0..24 {
            let n = 1000 - (game.elapsed_moves() % 1000) as u32;
            game.advance_time(n).unwrap();
            if game.corpses().next().unwrap().pulped {
                break;
            }
        }
        let body = game.corpses().next().unwrap();
        assert!(body.pulped, "{:?}", game.lua_messages().collect::<Vec<_>>());
        assert!(body.revive_at.is_none());
        assert!(game.monsters()[0].position.x <= 2);
        assert_eq!(game.kills(), 1);
    }
    assert_eq!(save(&w), save(&copy));
    let mut next = start(false, true);
    next.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(save(&next), save(&w));
}

/// The original boolean option must stop the timer after a process restart.
/// Forged numeric values are rejected, and enabling the option resumes work.
#[test]
fn the_original_menu_controls_the_pulping_timer() {
    let mut w = start(false, true);
    assert_eq!(w.lua_civilian_pulping(), Some(true));
    w.set_lua_civilian_pulping(false).unwrap();
    assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Killed);
    let mut copy = start(false, true);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(copy.lua_civilian_pulping(), Some(false));
    copy.advance_time(24000).unwrap();
    assert!(!copy.corpses().next().unwrap().pulped);
    let mut bad = save(&copy);
    bad["lua_storage"]["civilians"]["PULPING_ENABLED"] = json!({"integer":1});
    assert!(start(false, true)
        .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
        .is_err());
    copy.set_lua_civilian_pulping(true).unwrap();
    copy.advance_time(24000).unwrap();
    assert!(copy.corpses().next().unwrap().pulped);
}
