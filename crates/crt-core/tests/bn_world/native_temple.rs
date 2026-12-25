//! BN lets the rock of the strange temple close over a monster, so a save can
//! hold one that stands inside it.
use super::*;

/// What: a BN save with a monster inside temple rock loads, and the game saves
/// and resumes with the monster still there. Why: the rock is impassable, so
/// the ordinary check of a square would reject the whole save. How: put
/// `t_rock_red` under the saved zombie, import, wait and restore.
#[test]
fn a_monster_inside_temple_rock_loads() {
    let files = Files::new();
    // The zombie of the fixture stands at local (2, 2) of the map.
    files.map(&json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_floor",26],"t_rock_red",["t_floor",117]]}]));
    let save = files.load().unwrap();
    let mut w = start(&save);
    let rock = w.monsters()[0].position;
    assert_eq!(w.map().at(rock).unwrap().terrain.id, "t_rock_red");
    assert_eq!(w.apply(crt_core::Action::Wait), crt_core::Outcome::Waited);
    let mut again = start(&save);
    again
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(again.monsters(), w.monsters());
}

/// What: non-temple rock (`t_rock_wall`) and pre-wave (`0.209.0`) worlds still
/// reject a monster standing inside rock. Why: only the coloured temple rock
/// can close over a creature under `COMBAT_TEMPLE_TRAPS`. How: try loading a
/// zombie on `t_rock_wall`, and try restoring a `t_rock_red` snapshot into an
/// `0.209.0` world.
#[test]
fn non_temple_rock_and_closed_gate_reject_entombed_monster() {
    let wall_files = Files::new();
    wall_files.map(&json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_floor",26],"t_rock_wall",["t_floor",117]]}]));
    let imported = wall_files.load().and_then(|wall_save| {
        let mut wall_world = wall_save.build_nearby(data())?;
        wall_world.import_bn_save(&wall_save)?;
        wall_world.enable_vehicles(data().vehicle_catalog().unwrap(), wall_save.calendar())?;
        wall_save.populate_nearby(&mut wall_world)
    });
    assert!(imported.is_err(), "t_rock_wall must reject entombed zombie");

    let temple_files = Files::new();
    temple_files.map(&json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_floor",26],"t_rock_red",["t_floor",117]]}]));
    let temple_save = temple_files.load().unwrap();
    let w = start(&temple_save);
    let mut old_value = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    rewind(&mut old_value, "0.209.0");
    let old_snap = serde_json::from_value(old_value).unwrap();
    let old_save = before_cover(&temple_save);
    let old_imported = old_save.build_nearby(data()).and_then(|mut old_world| {
        old_world.import_bn_save(&old_save)?;
        old_world.enable_vehicles(data().vehicle_catalog().unwrap(), old_save.calendar())?;
        old_world.restore_snapshot(&old_snap, |_| unreachable!())
    });
    assert!(old_imported.is_err(), "0.209.0 must reject entombed zombie");

    // Restoring a 0.209.0 snapshot into a Wave::CURRENT initial world must still reject it.
    let current_base_rejects = temple_save
        .build_nearby(data())
        .and_then(|mut current_world| {
            current_world.import_bn_save(&temple_save)?;
            current_world
                .enable_vehicles(data().vehicle_catalog().unwrap(), temple_save.calendar())?;
            current_world.restore_snapshot(&old_snap, |_| unreachable!())
        });
    assert!(
        current_base_rejects.is_err(),
        "0.209.0 snapshot must be rejected even with Wave::CURRENT initial world"
    );
}
