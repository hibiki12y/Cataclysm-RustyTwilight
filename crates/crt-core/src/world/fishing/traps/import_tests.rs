use crate::{Action, BnSave, Catalog};
use serde_json::json;
use std::fs;

/// A fish trap that BN had set 10790 seconds ago waits the ten seconds that
/// are left, then hauls and takes its bait. The native records are reduced to
/// a player on a floor of shallow water with the trap beside them.
#[test]
fn an_imported_set_trap_goes_on_and_hauls() {
    let data: &'static Catalog = crate::catalog::checkout::data();
    let root = std::env::temp_dir().join(format!("crt-bn-trap-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    fs::create_dir_all(root.join("maps/-1.-1.0")).unwrap();
    let sav = root.join("fisher.sav");
    let player = json!({"turn":20000,"player":{
        "id":1,"name":"Fisher","abs_pos":[-7,-7,0],"stamina":8000,"focus_pool":100,
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"skills":{},"backlog":[]}});
    fs::write(&sav, format!("# version 30\n{player}")).unwrap();
    let region = json!({"layers":vec![json!([["field",32400]]);21],"npcs":[]});
    fs::write(root.join("o.-1.-1"), format!("# version 30\n{region}")).unwrap();
    let trap = json!({"typeid":"fish_trap","charges":3,"active":true,"bday":20000 - 10790});
    let map = json!([{"version":30,"coordinates":[-1,-1,0],"terrain":[["t_water_sh",144]],
        "items":[6,5,[trap]]}]);
    fs::write(root.join("maps/-1.-1.0/-1.-1.0.map"), map.to_string()).unwrap();
    let save = BnSave::load_world(&sav, data);
    fs::remove_dir_all(root).unwrap();
    let save = save.unwrap();
    let warned = serde_json::to_string(&save).unwrap();
    assert!(!warned.contains("no active rule"), "{warned}");
    let save: BnSave = serde_json::from_str(&warned).unwrap();

    let mut world = save.build_nearby(data).unwrap();
    world.import_bn_save(&save).unwrap();
    world
        .enable_vehicles(data.vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    save.populate_nearby(&mut world).unwrap();
    let left = |w: &crate::World<'_>| {
        (1..=w.items.last_id).find_map(|id| Some((id, w.fish_trap_left(id)?)))
    };
    let (id, moves) = left(&world).expect("a set trap");
    assert!((1..=1100).contains(&moves), "{moves}");
    for _ in 0..12 {
        world.apply(Action::Wait);
    }
    assert_eq!(world.fish_trap_left(id), None, "hauled");
    assert_eq!(left(&world), None);
}
