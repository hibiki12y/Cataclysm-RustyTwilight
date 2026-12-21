//! Fire belongs to the creature that carries it. Leave the process while
//! two monsters burn, and finish the fight from the checkpoint alone.
use super::*;

fn blaze(crt: &Sandbox) {
    let dir = crt.dir.join("blaze");
    fs::create_dir_all(dir.join("maps/3.3.0")).unwrap();
    let burning = |id: &str, hp, at: [i32; 3], seconds| {
        json!({"typeid":id,"hp":hp,"speed":1,"pos_abs":at,
            "effects":{"onfire":{"12":{"bp":"num_bp","eff_type":"onfire",
                "duration":seconds,"intensity":1}}}})
    };
    let player = json!({"turn":43200,"player":{
        "id":1,"name":"Scout","abs_pos":[2405,2405,0],
        "str_max":12,"dex_max":12,"int_max":8,"per_max":8,"stamina":8000,
        "skills":{"melee":8,"unarmed":8}
    },"active_monsters":[
        burning("mon_zombie", 80, [2407, 2407, 0], 4),
        burning("mon_gas_zombie", 90, [2410, 2410, 0], 40)
    ]});
    let region = json!({"layers":vec![json!([["field",32400]]);21],"npcs":[]});
    let master = json!({"next_mission_id":1,"active_missions":[]});
    for (name, row) in [
        ("test.sav", player),
        ("o.0.0", region),
        ("master.gsav", master),
    ] {
        fs::write(dir.join(name), format!("# version 30\n{row}")).unwrap();
    }
    let tile = json!([{"coordinates":[200,200,0],"version":30,"terrain":[["t_dirt",144]]}]);
    fs::write(dir.join("maps/3.3.0/100.100.0.map"), tile.to_string()).unwrap();
}

/// Save two seconds into the fire and delete the BN world. The second
/// zombie later dies of its own fire and explodes beside the first. Each
/// restart must agree with one uninterrupted run, down to the save bytes.
#[test]
fn burning_monsters_resume_their_fire_from_the_checkpoint() {
    let crt = Sandbox::new("");
    blaze(&crt);
    let import = [
        "--import-bn-world",
        "blaze/test.sav",
        "--seed",
        "317",
        "--replay",
    ];
    let play =
        |keys: &str, slot: &str| crt.replay(&[&import[..], &[keys, "--save", slot]].concat());
    let start = play("", "start");
    let held = play("..", SAVE);
    let whole = ".".repeat(30);
    let direct = play(&whole, "direct");
    fs::remove_dir_all(crt.dir.join("blaze")).unwrap();

    let fires = |state: &Value| -> Vec<(String, u64)> {
        let actors = state["monsters"].as_array().unwrap();
        actors
            .iter()
            .filter_map(|m| {
                let left = m.get("burning_moves")?.as_u64()?;
                Some((m["id"].as_str().unwrap().to_owned(), left))
            })
            .collect()
    };
    let (before, after) = (fires(&start), fires(&held));
    assert_eq!(before.len(), 2);
    assert_eq!(after.len(), 2);
    for (old, new) in before.iter().zip(&after) {
        assert_eq!((&old.0, old.1), (&new.0, new.1 + 200));
    }
    assert_eq!(held, crt.replay(&["--load", SAVE, "--replay", ""]));

    // Find the turn of the explosion one process at a time. The report
    // belongs to that turn, so it must also survive an idle restart.
    let mut state = held;
    let mut turns = 2;
    while state.get("flame_deaths").is_none() {
        state = crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
        turns += 1;
        assert!(turns < 30, "the gasoline zombie never died");
    }
    assert_eq!(
        state["flame_deaths"],
        json!([{"monster":"mon_gas_zombie","outcome":"exploded"}])
    );
    assert_eq!(state["kills"], 0);
    assert_eq!(state["monsters"].as_array().unwrap().len(), 1);
    assert_eq!(state["monsters"][0]["id"], "mon_zombie");
    assert_eq!(state, crt.replay(&["--load", SAVE, "--replay", ""]));
    for (lang, text) in [
        ("ko", "gasoline zombie: 폭발하며 불길이 번집니다!"),
        ("en", "gasoline zombie: explodes and spreads fire!"),
    ] {
        let screen = crt.success(&["--load", SAVE, "--lang", lang]);
        assert!(screen.contains(text), "{screen}");
    }
    let rest = ".".repeat(30 - turns);
    let end = crt.replay(&["--load", SAVE, "--replay", &rest, "--save", SAVE]);
    assert!(end.get("flame_deaths").is_none());
    assert_eq!(end, direct);
    assert_eq!(
        fs::read(crt.dir.join(SAVE)).unwrap(),
        fs::read(crt.dir.join("direct")).unwrap()
    );
}
