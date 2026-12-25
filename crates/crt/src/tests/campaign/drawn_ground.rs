//! Walking out of an imported BN world over ground that BN never saved.
use super::*;
use crate::compat;
use serde_json::json;
use std::fs;

/// One saved submap of road under the survivor. The overmap says that the road goes on.
fn imported() -> Session<'static> {
    let (data, maps) = checkout();
    let root = std::env::temp_dir().join(format!("crt-drawn-ground-{}", std::process::id()));
    fs::create_dir_all(root.join("maps/-1.-1.0")).unwrap();
    let character = json!({"turn":0,"player":{
        "id":1,"name":"Kai","abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,"int_max":8,
        "per_max":8,"stamina":8000},"active_monsters":[]});
    let map = json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_pavement",144]]}]);
    let layers = vec![json!([["road_ew", 32400]]); 21];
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

/// What: the movement keys carry the survivor over the edge of the saved submap, then over
/// the edge of the imported area into one that did not exist, and a checkpoint taken there
/// loads with the same ground and leads back. Why: BN's saved world was a sealed box. How:
/// walk west until the zone changes, resume, and walk east again.
#[test]
fn the_movement_keys_walk_out_of_the_saved_world() {
    let mut run = imported();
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
