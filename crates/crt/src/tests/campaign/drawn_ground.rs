//! Walking out of an imported BN world over ground that BN never saved.
use super::*;
use crate::compat;
use crt_core::Point;
use serde_json::{json, Value};
use std::fs;

/// One saved submap under the survivor with the given overmap layer.
pub(crate) fn imported_with(layer: Value, terrain: &str) -> Session<'static> {
    let (data, maps) = checkout();
    let root =
        std::env::temp_dir().join(format!("crt-drawn-ground-{}-{terrain}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("maps/-1.-1.0")).unwrap();
    let character = json!({"turn":43200,"player":{
        "id":1,"name":"Kai","abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,"int_max":8,
        "per_max":8,"stamina":8000},"active_monsters":[]});
    let map = json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[[terrain,144]]}]);
    let layers = vec![layer; 21];
    let path = root.join("test.sav");
    fs::write(&path, format!("# version 30\n{character}")).unwrap();
    fs::write(
        root.join("master.gsav"),
        "# version 30\n{\"active_missions\":[]}",
    )
    .unwrap();
    let overmap = format!("# version 30\n{}", json!({ "layers": layers }));
    fs::write(root.join("o.-1.-1"), overmap).unwrap();
    fs::write(root.join("maps/-1.-1.0/-1.-1.0.map"), map.to_string()).unwrap();
    let save = crt_core::BnSave::load_world(&path, data).unwrap();
    fs::remove_dir_all(root).unwrap();
    let mut game = Start {
        campaign: true,
        seed: Some(42),
        bn_import: Some(&save),
        ..Default::default()
    }
    .build(data, Some(maps))
    .unwrap();
    let setup = compat::Options::default()
        .setup(data, None, Some(save))
        .unwrap();
    compat::activate(&mut game, data, setup, &[]).unwrap();
    Session::new(game)
}

/// One saved submap of road under the survivor. The overmap says that the road goes on.
fn imported() -> Session<'static> {
    imported_with(json!([["road_ew", 32400]]), "t_pavement")
}

/// What: the movement keys carry the survivor over the edge of the saved submap, then over
/// the edge of the imported area into one that did not exist, and a checkpoint taken there
/// loads with the same ground and leads back. Why: BN's saved world was a sealed box and
/// drawn tiles on the valley must be lit and visible at turn 0. How: verify daylight and
/// sight across the saved-to-drawn seam, walk west until the zone changes, resume, and
/// walk east again.
#[test]
fn the_movement_keys_walk_out_of_the_saved_world() {
    let mut run = imported();
    let seam = Point { x: 59, y: 65 };
    assert!(run.mission.world.ambient_light() > 0);
    assert!(run.mission.world.light_at(seam) > 0);
    assert!(run.mission.world.can_see(seam));
    let west = crate::controls::step_key(Direction::West);
    let start = run.mission.world.active_zone().to_owned();
    for _ in 0..90 {
        if run.mission.world.active_zone() != start {
            break;
        }
        run.key(west).unwrap();
    }
    assert_ne!(
        run.mission.world.active_zone(),
        start,
        "{:?}",
        run.mission.world.player()
    );
    let mut again = resume(&run);
    let east = crate::controls::step_key(Direction::East);
    again.key(east).unwrap();
    assert_eq!(again.mission.world.active_zone(), start);
}

/// What: unsaved submaps around a saved floor receive a drawn house with daylight, sight,
/// items, and monsters that survive a full session save and reload. Why: senses and
/// `items.found` must be refreshed/settled after `populate_nearby_drawing` on a single-floor
/// import. How: import `house_01`, check light and sight across the seam, verify drawn
/// spawns exist, and compare state after checkpoint reload.
#[test]
fn a_drawn_house_keeps_light_sight_and_spawns_across_reload() {
    let run = imported_with(json!([["field", 32399], ["house_01", 1]]), "t_floor");
    let w = &run.mission.world;
    let ring = (60..72).flat_map(|n| {
        [
            Point { x: 59, y: n },
            Point { x: 72, y: n },
            Point { x: n, y: 59 },
            Point { x: n, y: 72 },
        ]
    });
    let seam = ring
        .into_iter()
        .find(|&p| w.map().at(p).is_some_and(|c| c.transparent()) && w.light_at(p) > 0)
        .expect("a lit transparent drawn square bordering the saved submap");
    assert!(w.ambient_light() > 0);
    assert!(w.can_see(seam));
    let drawn_items = (0..120)
        .flat_map(|y| (0..120).map(move |x| Point { x, y }))
        .filter(|&p| !(60..72).contains(&p.x) || !(60..72).contains(&p.y))
        .map(|p| w.items_at(p).len())
        .sum::<usize>();
    let drawn_monsters = w.monsters().len();
    assert!(
        drawn_items > 0 || drawn_monsters > 0,
        "expected house spawns"
    );
    let back = resume(&run);
    assert_eq!(back.mission.world.light_at(seam), w.light_at(seam));
    assert_eq!(back.mission.world.can_see(seam), w.can_see(seam));
    assert_eq!(back.mission.world.monsters().len(), drawn_monsters);
    let back_items = (0..120)
        .flat_map(|y| (0..120).map(move |x| Point { x, y }))
        .filter(|&p| !(60..72).contains(&p.x) || !(60..72).contains(&p.y))
        .map(|p| back.mission.world.items_at(p).len())
        .sum::<usize>();
    assert_eq!(back_items, drawn_items);
}
