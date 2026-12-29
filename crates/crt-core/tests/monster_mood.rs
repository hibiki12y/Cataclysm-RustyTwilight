//! The culprit of damage that no attack deals, through the actions of play.

use crt_core::{Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;
use std::{path::Path, sync::OnceLock};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut data = Catalog::load_for_mission(&root.join("json")).unwrap();
        data.enable_implant_rules();
        let magic = root.join("mods/MagicalNights");
        data.load_spells(&magic.join("Spells")).unwrap();
        data.enable_spell_effects(&magic).unwrap();
        for file in ["martial_manuals.json", "spellbooks.json"] {
            data.load_spellbooks(&magic.join("items").join(file))
                .unwrap();
        }
        data
    })
}

/// BN passes the caster to the damage of a push into a wall: a turret that
/// remembers factions bears a grudge against people for it. A game saved on
/// the turn of the push has to open again.
#[test]
fn a_push_into_a_wall_is_blamed_on_the_caster() {
    let row = ".................";
    let target = Point { x: 3, y: 1 };
    let start = || {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows":[row, "......#..........", row], "fill_ter":"t_floor",
            "terrain":{"#":"t_wall"}
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 1 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.seed_combat(42);
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_needs().unwrap();
        w.enable_magic(20, &[("force_push", 15)]).unwrap();
        w.spawn_monster(target, "mon_chickenbot").unwrap();
        w
    };
    // Only a hostile creature can be pushed: it already bears a grudge.
    let mut saved = serde_json::to_value(start().snapshot().unwrap()).unwrap();
    saved["zones"][0]["monsters"][0]["timers"] =
        json!({"ready":{},"holding_until":0,"state":{"grudges":{"towards":{"player":100}}}});
    let mut w = start();
    w.restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| Ok(start()))
        .unwrap();
    let cast = (0..10).any(|_| w.cast_spell("force_push", target).unwrap().success);
    assert!(cast);
    assert!(w.monsters()[0].position.x > target.x);
    let mut copy = start();
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| Ok(start()))
        .unwrap();
    assert_eq!(copy.monsters()[0].position, w.monsters()[0].position);
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let grudge = &saved["zones"][0]["monsters"][0]["timers"]["state"]["grudges"];
    assert!(grudge["towards"]["player"].as_i64() > Some(100), "{grudge}");
}
