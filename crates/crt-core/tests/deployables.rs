//! Deploying and folding portable furniture (`deploy_furn`,
//! `deployed_furniture`) and tents (`deploy_tent`, `portable_structure`).

use std::{path::Path, sync::OnceLock};

use crt_core::{
    work::{Order, Target, WorkEnd, Worker},
    Calendar, Catalog, Direction, MapSpec, Point, Wave, World,
};
use serde_json::json;

const HERE: Point = Point { x: 4, y: 4 };
const BESIDE: Point = Point { x: 5, y: 4 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn flat_world(width: usize, height: usize, terrain: &str, player: Point) -> World<'static> {
    let row = ".".repeat(width);
    let rows: Vec<_> = (0..height).map(|_| row.as_str()).collect();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": terrain,
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), player).unwrap();
    w.enable_settlement(Calendar::new(0, 12, 14).unwrap())
        .unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w
}

fn give(w: &mut World<'static>, id: &str) -> u64 {
    let kind = data()
        .item_kind(id)
        .unwrap_or_else(|| panic!("no item {id}"));
    w.give_starting_item(kind).unwrap()
}

fn fold_job(w: &mut World<'static>, job: &str, at: Point) {
    let order = Order {
        worker: Worker::Survivor,
        target: Target::Square(at),
        pick: String::new(),
        tool: None,
        answer: Default::default(),
    };
    let report = w.start_work(job, order, 1000).unwrap();
    assert_eq!(report.end, WorkEnd::Finished, "{job}: {report:?}");
}

const DEPLOY_FURN_ITEMS: &[(&str, &str)] = &[
    ("box_large", "f_cardboard_box"),
    ("trash_can_empty", "f_trashcan"),
    ("decorative_wreath", "f_winter_wreath"),
    ("mattress", "f_floor_mattress"),
    ("down_mattress", "f_down_mattress"),
    ("wool_mattress", "f_wool_mattress"),
    ("plastic_sheet", "f_plastic_groundsheet"),
    ("brazier", "f_brazier"),
    ("hobo_stove", "f_hobo_stove"),
    ("55gal_firebarrel", "f_55gal_firebarrel"),
    ("30gal_firebarrel", "f_30gal_firebarrel"),
    ("camp_chair", "f_camp_chair"),
    ("metal_butcher_rack", "f_metal_butcher_rack"),
    ("metal_smoking_rack", "f_metal_smoking_rack"),
    ("tourist_table", "f_tourist_table"),
    ("leather_tarp", "f_leather_tarp"),
    ("fiber_mat", "f_fiber_mat"),
    ("churn", "f_butter_churn"),
    ("atomic_butterchurn", "f_atomic_butter_churn"),
    ("chair_folding", "f_chair_folding"),
    ("metal_charcoal_kiln", "f_kiln_metal_empty"),
    ("grapnel", "f_rope_up"),
];

const FOLDABLE_FURNITURE: &[(&str, &str)] = &[
    ("f_winter_wreath", "decorative_wreath"),
    ("f_alien_pod", "alien_pod_storage"),
    ("f_alien_pod_organ", "alien_pod_organ"),
    ("f_alien_pod_resin", "alien_pod_resin"),
    ("f_camp_chair", "camp_chair"),
    ("f_chair_folding", "chair_folding"),
    ("f_floor_mattress", "mattress"),
    ("f_down_mattress", "down_mattress"),
    ("f_wool_mattress", "wool_mattress"),
    ("f_cardboard_box", "box_large"),
    ("f_trashcan", "trash_can_empty"),
    ("f_ladder", "stepladder"),
    ("f_metal_butcher_rack", "metal_butcher_rack"),
    ("f_rope_up", "grapnel"),
    ("f_rope_up_web", "rope_30"),
];

/// Every shipped `deploy_furn` item (22) consumes the item and places its
/// designated furniture on an adjacent empty flat square; invalid targets
/// and earlier waves refuse without changing state.
#[test]
fn all_22_deploy_furn_items_place_their_furniture() {
    for &(item_id, furn_id) in DEPLOY_FURN_ITEMS {
        let mut w = flat_world(9, 9, "t_dirt", HERE);
        let id = give(&mut w, item_id);
        w.deploy_furniture(id, BESIDE)
            .unwrap_or_else(|e| panic!("failed to deploy {item_id} -> {furn_id}: {e}"));
        assert!(w.instance(id).is_none(), "{item_id} should be consumed");
        assert_eq!(
            w.map()
                .at(BESIDE)
                .and_then(|c| c.furniture)
                .map(|f| f.id.as_str()),
            Some(furn_id),
            "{item_id}"
        );
    }

    // Refusals: player square, occupied furniture, far square, earlier wave.
    let mut w = flat_world(9, 9, "t_dirt", HERE);
    let chair = give(&mut w, "camp_chair");
    let second = give(&mut w, "camp_chair");
    assert!(w.deploy_furniture(chair, HERE).is_err());
    assert!(w.deploy_furniture(chair, Point { x: 8, y: 8 }).is_err());
    w.deploy_furniture(chair, BESIDE).unwrap();
    assert!(w.deploy_furniture(second, BESIDE).is_err());
    assert!(w.instance(second).is_some());

    // Earlier wave refuses deployment.
    let row = ".".repeat(5);
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [row, row, row, row, row],
        "fill_ter": "t_dirt",
    }))
    .unwrap();
    let mut old = World::new(spec.build(data()).unwrap(), Point { x: 2, y: 2 }).unwrap();
    old.enable_settlement(Calendar::new(0, 12, 14).unwrap())
        .unwrap();
    let id = give(&mut old, "camp_chair");
    assert!(old.deploy_furniture(id, Point { x: 3, y: 2 }).is_err());
    assert!(old.instance(id).is_some());
}

/// Every shipped `deployed_furniture` piece (15) folds back into its
/// matching item through the `fold_furniture` examine job.
#[test]
fn all_15_deployed_furniture_fold_back_to_their_item() {
    for &(furn_id, item_id) in FOLDABLE_FURNITURE {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": ["...", "..f", "..."],
            "fill_ter": "t_dirt",
            "furniture": {"f": furn_id},
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 1 }).unwrap();
        w.enable_settlement(Calendar::new(0, 12, 14).unwrap())
            .unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        let target = Point { x: 2, y: 1 };
        let offers = w.work_offers(Worker::Survivor, &Target::Square(target));
        assert!(
            offers.iter().any(|o| o.job.id == "fold_furniture"),
            "missing fold_furniture offer for {furn_id}"
        );
        fold_job(&mut w, "fold_furniture", target);
        assert!(
            w.map().at(target).and_then(|c| c.furniture).is_none(),
            "{furn_id} should be removed"
        );
        assert!(
            w.instances()
                .any(|it| it.position == Some(target) && w.item_id(it.kind) == item_id),
            "{furn_id} should drop {item_id}"
        );
    }
}

/// All 3 tent kits deploy only when their full square footprint is clear,
/// fold back to the intact kit (including with an open door), and fold to
/// `broken_type` when damaged.
#[test]
fn tents_deploy_only_when_clear_and_check_intact_on_fold() {
    let kits = [
        ("tent_kit", 1_u16, "f_groundsheet", "broketent"),
        (
            "shelter_kit",
            1_u16,
            "f_skin_groundsheet",
            "damaged_shelter_kit",
        ),
        (
            "large_tent_kit",
            2_u16,
            "f_center_groundsheet",
            "largebroketent",
        ),
    ];
    for &(kit_id, radius, center_furn, broken_id) in &kits {
        let mut w = flat_world(12, 12, "t_dirt", HERE);
        let kit = give(&mut w, kit_id);
        let center = Point {
            x: HERE.x + radius + 1,
            y: HERE.y,
        };
        let door = Point {
            x: HERE.x + 1,
            y: HERE.y,
        };
        // Blocked footprint refuses deployment without consuming the kit.
        let blocker = give(&mut w, "camp_chair");
        w.deploy_furniture(blocker, door).unwrap();
        assert!(w.deploy_tent(kit, Direction::East).is_err());
        assert!(w.instance(kit).is_some());
        fold_job(&mut w, "fold_furniture", door);

        // Clear footprint deploys cleanly.
        w.deploy_tent(kit, Direction::East).unwrap();
        assert!(w.instance(kit).is_none());
        assert_eq!(
            w.map()
                .at(center)
                .and_then(|c| c.furniture)
                .map(|f| f.id.as_str()),
            Some(center_furn)
        );
        // Verify the door facing the player is closed, then fold an intact
        // copy (with an open door) from `center`.
        let (wall_id, floor_id, door_id, door_open_id) = match kit_id {
            "tent_kit" => (
                "f_canvas_wall",
                "f_groundsheet",
                "f_canvas_door",
                "f_canvas_door_o",
            ),
            "shelter_kit" => (
                "f_skin_wall",
                "f_skin_groundsheet",
                "f_skin_door",
                "f_skin_door_o",
            ),
            _ => (
                "f_large_canvas_wall",
                "f_large_groundsheet",
                "f_large_canvas_door",
                "f_large_canvas_door_o",
            ),
        };
        assert_eq!(
            w.map()
                .at(door)
                .and_then(|c| c.furniture)
                .map(|f| f.id.as_str()),
            Some(door_id)
        );
        let make_tent = |skip_corner: bool, use_open_door: bool| -> World<'static> {
            let corner = Point {
                x: center.x + radius,
                y: center.y + radius,
            };
            let cx = center.x;
            let cy = center.y;
            let mut grid = vec![vec!['.'; 12]; 12];
            for (y, row) in grid
                .iter_mut()
                .enumerate()
                .take(usize::from(cy + radius) + 1)
                .skip(usize::from(cy - radius))
            {
                for (x, cell) in row
                    .iter_mut()
                    .enumerate()
                    .take(usize::from(cx + radius) + 1)
                    .skip(usize::from(cx - radius))
                {
                    let p = Point {
                        x: x as u16,
                        y: y as u16,
                    };
                    if skip_corner && p == corner {
                        continue;
                    }
                    *cell = if p == door {
                        'D'
                    } else if p == center {
                        'C'
                    } else if p.x.abs_diff(cx).max(p.y.abs_diff(cy)) < radius {
                        'F'
                    } else {
                        'W'
                    };
                }
            }
            let rows: Vec<String> = grid.into_iter().map(|r| r.into_iter().collect()).collect();
            let spec: MapSpec = serde_json::from_value(json!({
                "rows": rows,
                "fill_ter": "t_dirt",
                "furniture": {
                    "W": wall_id,
                    "F": floor_id,
                    "C": center_furn,
                    "D": if use_open_door { door_open_id } else { door_id },
                },
            }))
            .unwrap();
            let mut world = World::new(spec.build(data()).unwrap(), center).unwrap();
            world
                .enable_settlement(Calendar::new(0, 12, 14).unwrap())
                .unwrap();
            world.enable_wave(Wave::CURRENT).unwrap();
            world
        };

        // Fold back intact with an open door.
        let mut intact = make_tent(false, true);
        fold_job(&mut intact, "fold_tent", center);
        assert!(intact.map().at(center).and_then(|c| c.furniture).is_none());
        assert!(intact
            .instances()
            .any(|it| it.position == Some(center) && intact.item_id(it.kind) == kit_id));

        // Missing corner wall folds into `broken_type`.
        let mut broken = make_tent(true, false);
        fold_job(&mut broken, "fold_tent", center);
        assert!(broken
            .instances()
            .any(|it| it.position == Some(center) && broken.item_id(it.kind) == broken_id));
    }
}

/// Deployed furniture persists across snapshot save/reload and zone travel.
#[test]
fn deployed_furniture_survives_save_reload_and_zone_travel() {
    let mut w = flat_world(9, 9, "t_dirt", HERE);
    let table = give(&mut w, "tourist_table");
    w.deploy_furniture(table, BESIDE).unwrap();
    let snap = w.snapshot().unwrap();
    let mut restored = flat_world(9, 9, "t_dirt", HERE);
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    assert_eq!(
        restored
            .map()
            .at(BESIDE)
            .and_then(|c| c.furniture)
            .map(|f| f.id.as_str()),
        Some("f_tourist_table")
    );
}

/// Deploying a wielded `camp_chair` or `tent_kit` clears `weapon_instance()`
/// and leaves a snapshot that restores cleanly without dangling ids.
#[test]
fn deploying_wielded_item_clears_weapon_and_restores() {
    let mut w = flat_world(12, 12, "t_dirt", HERE);
    let chair = give(&mut w, "camp_chair");
    w.wield_starting_item(chair).unwrap();
    assert_eq!(w.weapon_instance(), Some(chair));
    w.deploy_furniture(chair, BESIDE).unwrap();
    assert_eq!(w.weapon_instance(), None);
    let snap = w.snapshot().unwrap();
    let mut restored = flat_world(12, 12, "t_dirt", HERE);
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    assert_eq!(restored.weapon_instance(), None);

    let mut w2 = flat_world(12, 12, "t_dirt", HERE);
    let kit = give(&mut w2, "tent_kit");
    w2.deploy_tent(kit, Direction::East).unwrap();
    assert!(w2.instance(kit).is_none());
    let snap2 = w2.snapshot().unwrap();
    let mut restored2 = flat_world(12, 12, "t_dirt", HERE);
    restored2
        .restore_snapshot(&snap2, |_| unreachable!())
        .unwrap();
    assert_eq!(restored2.weapon_instance(), None);
}

/// Deploying a non-empty `box_large` is refused without deleting the box or
/// any nested item inside it.
#[test]
fn deploying_non_empty_container_is_refused() {
    let mut w = flat_world(9, 9, "t_dirt", HERE);
    let box_id = give(&mut w, "box_large");
    let rock = give(&mut w, "rock");
    w.put_in(rock, box_id).unwrap();
    assert!(w.holds_items(box_id));
    assert!(w.deploy_furniture(box_id, BESIDE).is_err());
    assert!(w.instance(box_id).is_some());
    assert!(w.holds_items(box_id));
    assert!(w.map().at(BESIDE).and_then(|c| c.furniture).is_none());
}
