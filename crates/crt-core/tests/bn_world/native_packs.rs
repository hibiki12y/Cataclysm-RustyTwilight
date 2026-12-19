//! The two hunts can use the same forest. Claire needs a different
//! terrain type. Select only tiles on the saved, connected surface.
use super::*;

pub(super) fn road() -> Files {
    let f = Files::new();
    let path = f.0.join("maps/0.-1.0");
    fs::create_dir_all(&path).unwrap();
    for tile in 0..=20 {
        let mut chunks = vec![];
        for sy in [-2, -1] {
            for sx in tile * 2..tile * 2 + 2 {
                chunks.push(
                    json!({"version":30,"coordinates":[sx,sy,0],"terrain":[["t_floor",144]]}),
                );
            }
        }
        fs::write(
            path.join(format!("{tile}.-1.0.map")),
            json!(chunks).to_string(),
        )
        .unwrap();
    }
    f
}

const FIRST: &str = "MISSION_ISHERWOOD_JESSE_1";
const SECOND: &str = "MISSION_ISHERWOOD_JESSE_2";
const CATS: &str = "MISSION_ISHERWOOD_CLAIRE_3";

/// Starting at (-1,-1), probe both inclusive ends of each range,
/// verify the exact terrain and remove one quadrant of the last site.
#[test]
fn native_pack_sites_use_the_mission_data_and_complete_submaps() {
    let f = road();
    let choose = |distance: i32, terrain: &str| {
        let i = 179 * 180 + distance - 1;
        let mut layers = vec![json!([["field", 32400]]); 21];
        layers[10] = json!([["field", i], [terrain, 1], ["field", 32400 - i - 1]]);
        f.write("o.0.-1", json!({"layers":layers}));
        f.load().unwrap().native_pack_sites(data(), 317).unwrap()
    };
    for distance in [7, 8, 14, 15, 20, 21] {
        let site = [distance - 1, -1, 0];
        let forest = choose(distance, "forest_thick");
        let cabin = choose(distance, "cabin_isherwood_east");
        let short = (8..=20).contains(&distance).then_some(&site);
        let long = (15..=20).contains(&distance).then_some(&site);
        assert_eq!(forest.get(FIRST), short, "{distance}");
        assert_eq!(forest.get(SECOND), long, "{distance}");
        assert!(!forest.contains_key(CATS));
        assert_eq!(cabin.get(CATS), short, "{distance}");
        assert_eq!(cabin.len(), usize::from(short.is_some()));
    }
    for label in ["forest", "forest_thick_water", "cabin", "cabin_isherwood_2"] {
        assert!(choose(20, label).is_empty(), "{label}");
    }
    let path = f.0.join("maps/0.-1.0/19.-1.0.map");
    let mut chunks: Vec<Value> = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    chunks.remove(0);
    fs::write(path, json!(chunks).to_string()).unwrap();
    assert!(choose(20, "forest_thick").is_empty());
    assert!(choose(20, "cabin_isherwood").is_empty());
}

/// Old offers remain read-only. A new import may unlock an unassigned
/// offer without revealing a destination until the player accepts it.
#[test]
fn native_pack_offers_retain_the_legacy_journal_policy() {
    let f = Files::new();
    edit_native(&f, "test.sav", |s| {
        s["player"]["active_missions"] = json!([])
    });
    edit_native(&f, "o.-1.-1", |o| {
        let chat = &mut o["npcs"][0]["chatbin"];
        chat["missions"] = json!([7]);
        chat["mission_selected"] = json!(7);
    });
    for job in [FIRST, SECOND, CATS] {
        f.write("master.gsav",json!({"next_mission_id":8,"active_missions":[{
            "uid":7,"type_id":job,"npc_id":2,"player_id":-1,
            "status":"yet_to_start","deadline":0,"target":([i32::MIN;3]),"target_npc_id":-1,"step":0
        }]}));
        let save = f.load().unwrap();
        assert!(save.includes_native_packs());
        assert!(
            save.mission_info().unwrap()["records"]["7"]["read_only"].is_null(),
            "{job}"
        );
        let world = start(&save);
        assert_eq!(
            world.npc(1).unwrap().quest.as_ref().unwrap().status,
            QuestStatus::Offered
        );
        assert_eq!(world.native_animal_target(7), None);
        let mut raw = serde_json::to_value(save).unwrap();
        before_evolution(&mut raw);
        let journal = raw["missions"].as_object_mut().unwrap();
        journal.remove("native_carriers").unwrap();
        journal.remove("native_dogs").unwrap();
        journal.remove("native_city").unwrap();
        journal.remove("native_packs").unwrap();
        let forged: BnSave = serde_json::from_value(raw.clone()).unwrap();
        let mut w = forged.build_nearby(data()).unwrap();
        w.enable_vehicles(data().vehicle_catalog().unwrap(), forged.calendar())
            .unwrap();
        assert!(forged.populate_nearby(&mut w).is_err());
        raw["missions"]["records"]["7"]["read_only"] = json!("unsupported objective");
        let old: BnSave = serde_json::from_value(raw).unwrap();
        assert!(!old.includes_native_packs());
        assert!(old.native_pack_sites(data(), 317).unwrap().is_empty());
        assert!(start(&old).npc(1).unwrap().quest.is_none());
    }
}
