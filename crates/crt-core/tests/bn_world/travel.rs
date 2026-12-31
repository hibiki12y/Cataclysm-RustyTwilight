//! The six western submaps form a walkable strip ending at x = -1.
//! The next map is stored under a different segment and overmap file.
use super::*;
use crt_core::{overmap::Vertical, Action, Direction, Outcome};

pub(super) fn border() -> Files {
    let f = Files::new();
    f.write("test.sav",json!({"turn":43200,"player":{
        "id":1,"name":"Explorer","abs_pos":[-61,-7,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
        "stamina":8000
    }}));
    f.write(
        "o.-1.-1",
        json!({"layers":vec![json!([["field",32400]]);21]}),
    );
    for x in -3..0 {
        let mut cells = json!([{"version":30,"coordinates":[x*2,-1,0],"terrain":[["t_floor",144]]},
            {"version":30,"coordinates":[x*2+1,-1,0],"terrain":[["t_floor",144]]}]);
        if x == -1 {
            cells[0]["radiation"] = json!([2, 1, 0, 143]);
        }
        fs::write(
            f.0.join(format!("maps/-1.-1.0/{x}.-1.0.map")),
            cells.to_string(),
        )
        .unwrap();
    }
    let mut om = json!({"layers":vec![json!([["house_01",32400]]);21],
        "npcs":[{"name":"Guard","id":3,"abs_pos":[5,-6,0],"my_fac":"no_faction","myclass":"NC_SCAVENGER","inv":[],"attitude":3,"str_max":8,"chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR"},"body":{"torso":{"hp_cur":50,"hp_max":88}}}]});
    // A neighboring overmap also lists NPCs whose local map was never saved.
    om["npcs"]
        .as_array_mut()
        .unwrap()
        .push(json!({"abs_pos":[35,-6,0],"id":7}));
    om["layers"][9] = json!([["basement", 32400]]);
    f.write("o.0.-1", om);
    for (z, stairs) in [(0, "t_stairs_down"), (-1, "t_stairs_up")] {
        let dir = f.0.join(format!("maps/0.-1.{z}"));
        fs::create_dir_all(&dir).unwrap();
        let mut sm = json!([{"version":30,"coordinates":[0,-1,z],"terrain":[["t_floor",60],stairs,["t_floor",83]]}]);
        if z == 0 {
            sm[0]["items"] = json!([0,5,[{"typeid":"hammer"}]]);
            sm[0]["radiation"] = json!([3, 1, 0, 143]);
        }
        fs::write(dir.join(format!("0.-1.{z}.map")), sm.to_string()).unwrap();
    }
    f
}

fn approach(w: &mut World) {
    assert!(w.travel_native_horizontal(Direction::East).is_err());
    assert_eq!(w.elapsed_moves(), 0);
    for _ in 0..60 {
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
    }
    assert_eq!(w.map().absolute_position(w.player()), Some([-1, -7, 0]));
}

/// Walk over the signed origin, use stairs in the new column, and restore
/// a snapshot without BN. A revisit must recover the same physical stack.
#[test]
fn saved_borders_preserve_map_floor_resident_and_stack() {
    let files = border();
    let save = files.load().unwrap();
    assert_eq!(save.floor_heights(), [-1, 0]);
    assert_eq!(save.world_info().unwrap()["irradiated_squares"]["0"], 2);
    assert!(save.includes_regions());
    let bytes = serde_json::to_vec(&save).unwrap();
    drop(files);
    let save: BnSave = serde_json::from_slice(&bytes).unwrap();
    let mut w = layered(&save);
    assert_eq!(w.visited_zones().count(), 3);
    assert_eq!(w.npcs().count(), 1);
    assert_eq!(w.npc(1).unwrap().zone, "bn/0/-72/0");
    approach(&mut w);
    assert_eq!(
        w.native_exit(Direction::East),
        Some((w.player(), [0, -7, 0]))
    );
    assert_eq!(w.native_exit(Direction::South), None);
    assert_eq!(w.native_exit(Direction::NorthEast), None);
    let start = w.elapsed_moves();
    w.travel_native_horizontal(Direction::East).unwrap();
    assert_eq!(w.elapsed_moves(), start + 100);
    assert_eq!(w.player(), Point { x: 0, y: 65 });
    assert_eq!(save.terrain_on_map(w.player(), w.map()), Some("house_01"));
    assert_eq!(save.terrain_on_map(Point { x: 35, y: 65 }, w.map()), None);
    let item = w
        .instances()
        .find(|it| w.item_id(it.kind) == "hammer")
        .unwrap();
    assert_eq!(w.item_at(w.player()), Some(item.kind));
    w.travel_native(Vertical::Down).unwrap();
    assert_eq!(w.map().absolute_position(w.player()), Some([0, -7, -1]));
    assert_eq!(save.terrain_on_map(w.player(), w.map()), Some("basement"));
    assert_eq!(w.native_exit(Direction::West), None);
    let mut copy = layered(&save);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    copy.travel_native(Vertical::Up).unwrap();
    assert_eq!(copy.instance(item.id).unwrap().kind, item.kind);
    copy.travel_native_horizontal(Direction::West).unwrap();
    assert_eq!(copy.active_zone(), "valley");
    assert_eq!(
        copy.map().absolute_position(copy.player()),
        Some([-1, -7, 0])
    );
    assert_eq!(
        save.terrain_on_map(copy.player(), copy.map()),
        Some("field")
    );
    copy.travel_native_horizontal(Direction::East).unwrap();
    assert_eq!(copy.item_at(copy.player()), Some(item.kind));
    assert_eq!(copy.instance(item.id).unwrap().kind, item.kind);
}

/// A blocked landing cannot slide the survivor to the next available row.
/// Missing facing submaps disconnect all areas beyond the hole.
#[test]
fn saved_borders_require_a_matching_free_landing() {
    let f = border();
    let path = f.0.join("maps/0.-1.0/0.-1.0.map");
    fs::write(&path,json!([{"version":30,"coordinates":[0,-1,0],"terrain":[["t_floor",60],"t_rock",["t_floor",83]]}]).to_string()).unwrap();
    let save = f.load().unwrap();
    let mut w = layered(&save);
    approach(&mut w);
    let before = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert!(w.travel_native_horizontal(Direction::East).is_err());
    assert_eq!(serde_json::to_value(w.snapshot().unwrap()).unwrap(), before);
    assert_eq!(w.apply(Action::Step(Direction::North)), Outcome::Moved);
    w.travel_native_horizontal(Direction::East).unwrap();
    assert_eq!(w.map().absolute_position(w.player()), Some([0, -8, 0]));
    fs::write(
        path,
        json!([{"version":30,"coordinates":[1,-1,0],"terrain":[["t_floor",144]]}]).to_string(),
    )
    .unwrap();
    let isolated = f.load().unwrap();
    assert!(!isolated.includes_regions());
    let blocked = layered(&isolated);
    assert_eq!(blocked.visited_zones().count(), 1);
    assert_eq!(blocked.native_exit(Direction::East), None);
}

#[path = "transport.rs"]
mod transport;

/// The farm exists only across the overmap seam. The basement below
/// shares its x and y but cannot be used to report the surface visit.
#[test]
fn native_mission_world_checks_the_active_region_and_floor() {
    use crt_core::community::NativeObjective;
    let files = border();
    edit_native(&files, "test.sav", |s| {
        s["player"]["active_missions"] = json!([7])
    });
    edit_native(&files, "o.0.-1", |o| {
        o["layers"][10] = json!([["farm_2_east", 32400]]);
        let giver = &mut o["npcs"][0];
        giver["attitude"] = json!(1);
        giver["abs_pos"] = json!([1, -6, 0]);
        giver["chatbin"]["missions_assigned"] = json!([7]);
    });
    files.write(
        "master.gsav",
        json!({"active_missions":[
            {"uid":7,"type_id":"MISSION_REACH_FARM_HOUSE","npc_id":3,
            "player_id":1,"status":"in_progress","deadline":0}
        ]}),
    );
    let save = files.load().unwrap();
    drop(files);
    let mut w = layered(&save);
    assert!(matches!(
        w.native_objective(7),
        Some(NativeObjective::Travel { .. })
    ));
    approach(&mut w);
    assert!(!w.quest_ready(1));
    w.travel_native_horizontal(Direction::East).unwrap();
    assert!(w.quest_ready(1));
    w.travel_native(Vertical::Down).unwrap();
    assert!(!w.quest_ready(1));
    let mut copy = layered(&save);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert!(matches!(
        copy.native_objective(7),
        Some(NativeObjective::Travel { .. })
    ));
    copy.travel_native(Vertical::Up).unwrap();
    assert!(matches!(
        copy.native_objective(7),
        Some(NativeObjective::Ready)
    ));
    let report = copy
        .interact_npc(
            1,
            NpcAction::Complete {
                skills: Default::default(),
            },
        )
        .unwrap();
    assert_eq!(
        report.completed.as_deref(),
        Some("MISSION_REACH_FARM_HOUSE")
    );
}
