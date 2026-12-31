//! Move real community residents on BN terrain. Only the room geometry and
//! the tiny faction used for recruitment are specific to these tests.

use super::*;
use crate::{
    catalog::checkout::data,
    community::{CommunityCatalog, NpcAction},
    BodyPart, Calendar, MapSpec, Survivor, TrapPlacement, Wave,
};
use serde_json::json;

const HERE: Point = Point { x: 0, y: 0 };
const ALLY: Point = Point { x: 1, y: 0 };
const BEYOND: Point = Point { x: 2, y: 0 };

fn room(rows: &[&str], trap: Option<Point>) -> (World<'static>, u32) {
    let catalog = data();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":rows, "fill_ter":"t_floor",
        "terrain":{"#":"t_wall","_":"t_window_frame","~":"t_water_dp","+":"t_door_c"}
    }))
    .unwrap();
    let mut map = spec.build(catalog).unwrap();
    if let Some(position) = trap {
        map.initial_traps.push(TrapPlacement {
            position,
            id: "tr_nailboard",
        });
    }
    let mut w = World::new(map, HERE).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(catalog)).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_traps(8).unwrap();
    let people = CommunityCatalog::from_json(
        r#"[
        {"type":"faction","id":"camp","name":"camp","likes_u":9,"respects_u":5},
        {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
        {"type":"npc","id":"guard","name_suffix":"guard","class":"helper","faction":"camp"}
    ]"#,
    )
    .unwrap();
    w.enable_community(&people).unwrap();
    w.enable_mission_events(None).unwrap();
    let id = w.spawn_npc("guard", ALLY).unwrap();
    (w, id)
}

fn recruit(w: &mut World<'_>, id: u32) {
    w.interact_npc(id, NpcAction::Follow).unwrap();
    assert!(w.is_player_ally(id));
}

fn reload(w: &World<'_>, rows: &[&str]) -> World<'static> {
    let saved = w.snapshot().unwrap();
    let (mut restored, _) = room(rows, None);
    restored
        .restore_snapshot(&saved, |_| anyhow::bail!("no other zone"))
        .unwrap();
    assert_eq!(
        serde_json::to_value(saved).unwrap(),
        serde_json::to_value(restored.snapshot().unwrap()).unwrap()
    );
    restored
}

/// Compare a swap against a normal walk into the same ally. Only the menu's
/// two hundred extra moves differ, and the exchanged squares survive a save.
#[test]
fn scenario_swap_resident_preserves_movement_and_charges_the_menu_cost() {
    let rows = ["....."];
    let (mut w, id) = room(&rows, None);
    recruit(&mut w, id);
    assert!(w.can_swap_resident(id));
    assert!(!w.resident_swap_danger(id));
    let mut walk = w.clone();
    assert_eq!(walk.apply(Action::Step(Direction::East)), Outcome::Moved);
    let after = walk.elapsed_moves() + u64::from(w.elapsed_cost(200));
    w.swap_resident(id).unwrap();
    assert_eq!(w.elapsed_moves(), after);
    assert_eq!(w.player(), ALLY);
    assert_eq!(w.npc_at(HERE).unwrap().id, id);
    assert!(w.npc_at(ALLY).is_none());
    assert_eq!(w.can_see(BEYOND), walk.can_see(BEYOND));
    let restored = reload(&w, &rows);
    assert!(restored.can_swap_resident(id));
    assert!(restored.is_player_ally(id));
}

/// A visible board needs a prompt. Once approved, crossing it must keep
/// the same leg wounds as an ordinary walk and retain the trap report.
#[test]
fn scenario_swap_resident_checks_the_hazard_then_keeps_landing_damage() {
    let (mut w, id) = room(&["...."], Some(ALLY));
    recruit(&mut w, id);
    assert!(w.resident_swap_danger(id));
    let mut walk = w.clone();
    assert_eq!(walk.apply(Action::Step(Direction::East)), Outcome::Moved);
    w.swap_resident(id).unwrap();
    for leg in [BodyPart::LegL, BodyPart::LegR] {
        let wound = w.injuries().unwrap().part(leg);
        assert!(wound.hp < wound.max_hp);
        assert_eq!(wound.hp, walk.injuries().unwrap().part(leg).hp);
    }
    assert_eq!(w.trap_event().unwrap().id, "tr_nailboard");
}

/// Pushing spends the companion's next moves even before their own turn.
/// It neither walks the survivor nor angers the ally, including after reload.
#[test]
fn scenario_push_resident_moves_one_square_and_keeps_the_move_debt() {
    let rows = ["...."];
    let (mut w, id) = room(&rows, None);
    recruit(&mut w, id);
    let before = w.elapsed_moves();
    let elapsed = w.elapsed_cost(20);
    assert!(w.push_resident(id).unwrap());
    assert_eq!(w.elapsed_moves(), before + u64::from(elapsed));
    assert_eq!(w.player(), HERE);
    assert_eq!(w.npc_at(BEYOND).unwrap().id, id);
    assert!(!w.can_push_resident(id));
    assert!(w.is_player_ally(id));
    let mut restored = reload(&w, &rows);
    w.advance_time(200).unwrap();
    restored.advance_time(200).unwrap();
    assert_eq!(
        w.npc(id).unwrap().position,
        restored.npc(id).unwrap().position
    );
}

/// Walls, doors, deep water, known traps, sharp edges and occupied squares
/// never turn a push into bashing, attacking or walking through an obstacle.
#[test]
fn scenario_push_resident_blocked_costs_twenty_without_attacking() {
    for (row, trap, occupied) in [
        ("..#", None, false),
        ("..+", None, false),
        ("..~", None, false),
        (".._", None, false),
        ("...", Some(BEYOND), false),
        ("...", None, true),
    ] {
        let (mut w, id) = room(&[row], trap);
        recruit(&mut w, id);
        if occupied {
            w.spawn_monster(BEYOND, "mon_zombie").unwrap();
        }
        let before = w.elapsed_moves();
        let elapsed = w.elapsed_cost(20);
        let hp = w.npc(id).unwrap().hp;
        assert!(w.can_push_resident(id));
        assert!(!w.push_resident(id).unwrap(), "{row} {trap:?} {occupied}");
        assert_eq!(w.elapsed_moves(), before + u64::from(elapsed));
        assert_eq!(w.player(), HERE);
        assert_eq!(w.npc_at(ALLY).unwrap().id, id);
        assert_eq!(w.npc(id).unwrap().hp, hp);
        assert!(!w.npc(id).unwrap().hostile);
    }
}

/// Both choices re-check the live NPC. Strangers, temporary escorts, sleeping
/// allies and hostiles must never be displaced by a stale menu selection.
#[test]
fn scenario_displacement_refuses_ineligible_residents_without_taking_time() {
    use super::super::orders::Rest;
    let (mut w, id) = room(&["...."], None);
    let refuse = |w: &mut World<'_>| {
        let before = w.elapsed_moves();
        let npc = w.npc(id).unwrap().clone();
        assert!(!w.can_push_resident(id) && !w.can_swap_resident(id));
        assert!(w.push_resident(id).is_err());
        assert!(w.swap_resident(id).is_err());
        assert_eq!(w.elapsed_moves(), before);
        assert_eq!(w.npc(id), Some(&npc));
        assert_eq!(w.player(), HERE);
    };
    refuse(&mut w);
    w.npc_mut(id).duty = Duty::Follow;
    assert!(!w.is_player_ally(id));
    refuse(&mut w);
    w.npc_mut(id).duty = Duty::Guard;
    recruit(&mut w, id);
    for rest in [Rest::Lying { retry: 0 }, Rest::Asleep] {
        w.set_order_rest(id, Some(rest));
        refuse(&mut w);
    }
    w.set_order_rest(id, None);
    w.npc_mut(id).hostile = true;
    refuse(&mut w);
}

/// In a narrow corridor an ally asks the next person to move. A wall at
/// the far end, a hostile or a sleeping occupant stops the whole line.
#[test]
fn scenario_push_resident_makes_room_without_cycling_or_moving_sleepers() {
    use super::super::orders::Rest;
    for (row, obstacle) in [
        ("....", "open"),
        ("...#", "wall"),
        ("....", "hostile"),
        ("....", "sleep"),
    ] {
        let (mut w, id) = room(&[row], None);
        recruit(&mut w, id);
        let next = w.spawn_npc("guard", BEYOND).unwrap();
        match obstacle {
            "hostile" => w.npc_mut(next).hostile = true,
            "sleep" => w.set_order_rest(next, Some(Rest::Asleep)),
            _ => {}
        }
        let before = w.elapsed_moves();
        let elapsed = w.elapsed_cost(20);
        let open = obstacle == "open";
        assert_eq!(w.push_resident(id).unwrap(), open, "{obstacle}");
        assert_eq!(w.elapsed_moves(), before + u64::from(elapsed));
        assert_eq!(w.player(), HERE);
        assert_eq!(
            w.npc(id).unwrap().position,
            if open { BEYOND } else { ALLY }
        );
        assert_eq!(
            w.npc(next).unwrap().position,
            if open { Point { x: 3, y: 0 } } else { BEYOND }
        );
    }
}
