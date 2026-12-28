//! Exercise the same saved border as the ordinary directional pickup tests.
use super::*;
use crate::controls::vehicles::INSPECTION;
use crate::view::{panels::current, snapshot::Snapshot};
use serde_json::json;

struct Cart {
    game: Session<'static>,
    id: u32,
    at: Point,
    dir: Direction,
    cargo: u64,
    ground: u64,
}

fn cart() -> Cart {
    let (mut game, cargo, at, dir) = border("rock");
    let world = &mut game.mission.world;
    let id = world
        .spawn_vehicle("shopping_cart", at, Direction::East, 0)
        .unwrap();
    let ground = world.place_single_by_id(at, "rag").unwrap();
    game.replay(&format!(
        "{{transfer:{}:v}}",
        transfer::item_row(cargo).unwrap()
    ))
    .unwrap();
    cross(&mut game);
    choose(&mut game, "examine_manual", dir);
    Cart {
        game,
        id,
        at,
        dir,
        cargo,
        ground,
    }
}

/// Reopen a real cart plan after a crossing. The stored anchor must still
/// be visible, and no button, old command or text deed can edit this map.
#[test]
fn parked_vehicle_plan_is_read_only_and_rechecks_the_visible_mount() {
    let Cart {
        mut game, id, at, ..
    } = cart();
    let before = (
        game.mission.world.player(),
        game.mission.world.elapsed_moves(),
        game.commands().to_owned(),
    );
    assert_eq!(
        game.panel.edge_vehicle_page(),
        Some((id, [-1, at.y as i16]))
    );
    let menu = current(&game, Language::En).unwrap();
    assert!(menu.rows[0].detail.contains("Cross the boundary"));
    assert!(game.pick(EXAMINE.id, 'e' as u64, '.').is_err());
    assert!(game.pick(EXAMINE.id, 0, 'v').is_err());
    let mut wrong = game.panel.clone();
    wrong.pages[0].row += 1;
    assert!(game.restore_panel(wrong).is_err());
    let mut wrong = game.panel.clone();
    wrong.pages[0].key = Key::EdgeVehicle([-2, at.y as i16]).id();
    assert!(game.restore_panel(wrong).is_err());
    let mut wrong = game.panel.clone();
    wrong.row = Some(menu.rows[0].id ^ (1 << 8));
    assert!(game.restore_panel(wrong).is_err());
    let mut copy = reload(&game);
    assert_same(&game, &copy, "parked cart menu");
    Table::new(&copy).done(menu.rows[0].command.clone(), &mut copy);
    game.key('e').unwrap();
    assert_same(&game, &copy, "parked cart plan by key and click");
    let mut copy = reload(&game);
    assert_same(&game, &copy, "parked cart plan");
    let list = Snapshot::for_web(&copy, Default::default(), Language::En)
        .list
        .unwrap();
    assert_eq!(list.id, INSPECTION.id);
    assert!(list.actions.iter().all(|a| a.key.is_none()));
    let plan = json!(list.vehicle_plan.unwrap());
    assert!(plan["summary"][0].as_str().unwrap().contains("View only"));
    let row = copy.panel.row.unwrap();
    assert_eq!(row >> 32, u64::from(id));
    for key in ['e', 'a', 'f', 'r', 'm', 'i', 'o', 's'] {
        assert!(copy.pick(INSPECTION.id, row, key).is_err());
        assert!(copy.vehicle_inspection_choice(row, key).is_err());
    }
    assert!(copy.choose(INSPECTION.id, row, Deed::Act('e')).is_err());
    let mut wrong = copy.panel.clone();
    wrong.row = Some(row ^ (1 << 32));
    assert!(copy.restore_panel(wrong).is_err());
    let plan = copy.panel.clone();
    copy.mission
        .world
        .set_bionic("bio_blindfold", true)
        .unwrap();
    assert!(copy.restore_panel(plan).is_err());
    assert!(current(&copy, Language::En).unwrap().vehicle_plan.is_none());
    game.key('\u{1b}').unwrap();
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.player(), before.0);
    assert_eq!(game.mission.world.elapsed_moves(), before.1);
    assert_eq!(game.commands(), before.2);
}

/// Each shortcut opens one real source without taking a turn. Resume with
/// an item marked, confirm it, and replay just the cross-border transfer.
#[test]
fn parked_vehicle_pickup_resumes_and_replays_each_physical_source() {
    let Cart {
        game,
        cargo,
        ground,
        dir,
        at,
        ..
    } = cart();
    let before = (
        game.mission.world.player(),
        game.mission.world.elapsed_moves(),
        game.commands().len(),
    );
    for (key, id, other) in [('g', cargo, ground), ('i', ground, cargo)] {
        let mut copy = reload(&game);
        let mut replay = reload(&game);
        replay.key('\u{1b}').unwrap();
        copy.key(key).unwrap();
        assert_eq!(copy.mode, Mode::Nearby);
        assert_eq!(copy.menu.pickup_at, None);
        let rows = copy.menu.pickup_rows(&copy.mission.world);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].item.id, id);
        assert!(copy.pickup_choice(&format!("toggle/{other}")).is_err());
        copy.pickup_choice(&format!("toggle/{id}")).unwrap();
        let mut resumed = reload(&copy);
        assert_same(&copy, &resumed, "marked cart pickup");
        assert_eq!(resumed.mission.world.elapsed_moves(), before.1);
        assert_eq!(resumed.commands(), game.commands());
        resumed.pickup_choice("key/.").unwrap();
        let world = &resumed.mission.world;
        assert_eq!(world.player(), before.0);
        assert!(world.elapsed_moves() > before.1);
        assert_eq!(world.instance(id).unwrap().position, None);
        let (parked, position) = world.neighbor_pickup_view(dir).unwrap();
        assert_eq!(position, at);
        if key == 'g' {
            assert_eq!(parked.instance(ground).unwrap().position, Some(at));
        } else {
            assert!(parked.cargo_item(cargo).is_some());
        }
        let suffix = &resumed.commands()[before.2..];
        assert!(suffix.contains("edge_pickup"));
        replay.replay(suffix).unwrap();
        assert_same(&resumed, &replay, "replayed cart pickup");
    }
}

/// If ownership changes after the menu opened, a marked cargo item still
/// belongs to the vehicle. A remembered cart must not reopen either source.
#[test]
fn parked_vehicle_menu_rejects_stale_sight_and_claimed_cargo() {
    let Cart {
        mut game,
        id,
        cargo,
        ..
    } = cart();
    let mut hidden = reload(&game);
    let menu = hidden.panel.clone();
    let rows = current(&hidden, Language::En).unwrap().rows;
    hidden
        .mission
        .world
        .set_bionic("bio_blindfold", true)
        .unwrap();
    assert!(hidden.restore_panel(menu).is_err());
    for row in rows {
        assert!(hidden.pick(EXAMINE.id, row.id, '.').is_err());
    }
    let before = (
        game.mission.world.elapsed_moves(),
        game.commands().to_owned(),
    );
    game.key('g').unwrap();
    game.pickup_choice(&format!("toggle/{cargo}")).unwrap();
    game.mission
        .world
        .set_vehicle_owner(id, Some("free_merchants"))
        .unwrap();
    game.pickup_choice("key/.").unwrap();
    assert!(game.mission.world.cargo_item(cargo).is_some());
    assert!(message(&game, Language::En).contains("Not yours."));
    assert_eq!(game.mission.world.elapsed_moves(), before.0);
    assert_eq!(game.commands(), before.1);
}
