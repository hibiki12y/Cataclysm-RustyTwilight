use super::*;

/// Start west of the origin and walk across a segment and overmap boundary.
/// Delete BN before entering the second column and taking its staircase.
#[test]
fn bn_world_walks_into_a_saved_neighbor_without_source_files() {
    let crt = Sandbox::new("");
    let dir = crt.dir.join("world");
    fs::create_dir_all(dir.join("maps/-1.-1.0")).unwrap();
    let path = "world/traveler.sav";
    let survivor = json!({"turn":43200,"player":{
        "id":1,"name":"Explorer","abs_pos":[-61,-7,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
        "stamina":8000
    }});
    fs::write(crt.dir.join(path), format!("# version 30\n{survivor}")).unwrap();
    for x in -3..0 {
        let cells = json!([{"version":30,"coordinates":[x*2,-1,0],"terrain":[["t_floor",144]]},
            {"version":30,"coordinates":[x*2+1,-1,0],"terrain":[["t_floor",144]]}]);
        fs::write(
            dir.join(format!("maps/-1.-1.0/{x}.-1.0.map")),
            cells.to_string(),
        )
        .unwrap();
    }
    let mut om = json!({"layers":vec![json!([["house_01",32400]]);21]});
    om["layers"][9] = json!([["basement", 32400]]);
    fs::write(dir.join("o.0.-1"), format!("# version 30\n{om}")).unwrap();
    for (z, stair) in [(0, "t_stairs_down"), (-1, "t_stairs_up")] {
        let maps = dir.join(format!("maps/0.-1.{z}"));
        fs::create_dir_all(&maps).unwrap();
        let sm = json!([{"version":30,"coordinates":[0,-1,z],"terrain":[["t_floor",60],stair,["t_floor",83]]}]);
        fs::write(maps.join(format!("0.-1.{z}.map")), sm.to_string()).unwrap();
    }
    let edge = crt.replay(&[
        "--import-bn-world",
        path,
        "--replay",
        &"d".repeat(60),
        "--save",
        SAVE,
    ]);
    assert_eq!(edge["bn_import"]["current_position"], json!([-1, -7, 0]));
    let east_exit = edge["exits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["direction"] == "east")
        .expect("east exit");
    assert_eq!(east_exit["landing"], json!([0, -7, 0]));
    assert_eq!(
        edge["bn_import"]["world"]["areas"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    fs::remove_dir_all(dir).unwrap();
    let east = crt.replay(&["--load", SAVE, "--replay", "d", "--save", "east.json"]);
    assert_eq!(
        east["region"],
        json!({"kind":"bn","map":"house_01","x":0,"y":-1,"z":0})
    );
    assert_eq!(east["player"], json!([0, 65]));
    assert_eq!(east["stairs"]["down"], true);
    let below = crt.replay(&[
        "--load",
        "east.json",
        "--replay",
        "[",
        "--save",
        "below.json",
    ]);
    assert_eq!(below["bn_import"]["current_position"], json!([0, -7, -1]));
    assert_eq!(below["region"]["map"], "basement");
    assert_eq!(below["exits"], json!([]));
    let back = crt.replay(&[
        "--load",
        "below.json",
        "--replay",
        "]a",
        "--save",
        "back.json",
    ]);
    assert_eq!(
        back["bn_import"]["current_position"],
        edge["bn_import"]["current_position"]
    );
    assert_eq!(
        back["elapsed_moves"].as_u64().unwrap() - edge["elapsed_moves"].as_u64().unwrap(),
        400
    );
    assert_eq!(back, crt.replay(&["--load", "back.json", "--replay", ""]));
}
