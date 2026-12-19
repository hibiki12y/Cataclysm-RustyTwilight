use super::*;
use serde_json::json;
use std::fs;

/// A crossing is a single step between adjacent BN squares. The normal
/// guide must stop short of it, and the chart must follow both directions.
#[test]
fn bn_world_border_guide_and_signed_map_follow_the_active_area() {
    let (data, maps) = populated_catalog();
    let dir = std::env::temp_dir().join(format!("crt-crossing-{}", std::process::id()));
    let path = dir.join("traveler.sav");
    fs::create_dir_all(dir.join("maps/-1.-1.0")).unwrap();
    fs::create_dir_all(dir.join("maps/0.-1.0")).unwrap();
    let survivor = json!({"turn":43200,"player":{
        "id":1,"name":"Explorer","abs_pos":[-61,-7,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
        "stamina":8000
    }});
    fs::write(&path, format!("# version 30\n{survivor}")).unwrap();
    for x in -3i32..=0 {
        let cells = json!([{"version":30,"coordinates":[x*2,-1,0],"terrain":[["t_floor",144]]},
            {"version":30,"coordinates":[x*2+1,-1,0],"terrain":[["t_floor",144]]}]);
        fs::write(
            dir.join(format!("maps/{}.-1.0/{x}.-1.0.map", x.div_euclid(32))),
            cells.to_string(),
        )
        .unwrap();
    }
    for (x, label) in [(-1, "field"), (0, "house_01")] {
        let om = json!({"layers":vec![json!([[label,32400]]);21]});
        fs::write(dir.join(format!("o.{x}.-1")), format!("# version 30\n{om}")).unwrap();
    }
    let save = crt_core::BnSave::load_world(&path, data);
    fs::remove_dir_all(dir).unwrap();
    let save = save.unwrap();
    let mut mission = Start {
        campaign: true,
        seed: Some(42),
        bn_import: Some(&save),
        ..Default::default()
    }
    .prepare(data, Some(maps))
    .unwrap();
    let setup = crate::compat::Options::default()
        .setup(data, None, Some(save))
        .unwrap();
    crate::compat::activate(&mut mission, data, setup, &[]).unwrap();
    mission.activate_start().unwrap();
    let mut s = Session::new(mission);
    s.replay("g>").unwrap();
    assert_eq!(s.mission.world.player(), Point { x: 119, y: 65 });
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("[D] → BN 저장 구역", "[D] → Saved BN area")),
            "{screen}"
        );
    });
    s.replay("dm").unwrap();
    screens(&s, |_, screen| {
        assert!(screen.contains("house_01  (0,-7) Z+0"), "{screen}");
        assert!(screen.contains("A ← (0,65)  →  BN (-1,-7) Z+0"), "{screen}");
    });
    s.replay("ma").unwrap();
    screens(&s, |_, screen| {
        assert!(screen.contains("field  (-1,-7) Z+0"), "{screen}")
    });
}
