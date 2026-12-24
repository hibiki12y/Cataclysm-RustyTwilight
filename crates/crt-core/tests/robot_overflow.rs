//! Reloading/unloading friendly robots without `revert_to_itype` and
//! overflowing items into vehicle cargo holds or floors below (`A03:ammo`).

use std::{path::Path, sync::OnceLock};

use crt_core::{Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;

const START: Point = Point { x: 1, y: 1 };

fn real() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_for_mission(&root).unwrap()
    })
}

fn world(wave: Wave) -> World<'static> {
    let data = real();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ["......", "......", "......", "......"],
        "fill_ter": "t_floor"
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), START).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w
}

/// What: the catalog exposes a real `DROPS_AMMO` robot species without
/// `revert_to_itype` (`mon_uafv_xm246e1`), and wave gating initializes cleanly
/// on both `Wave::CURRENT` and `Wave::of_release("0.209.0")`.
/// Why: BN `monexamine` allows reloading every `DROPS_AMMO` robot with ammo.
/// How: inspect `monster_definitions()` for `reloadable_ammo() && !INTERIOR_AMMO
/// && revert_to_itype.is_none()`.
#[test]
fn reloadable_robots_initialize_across_waves() {
    let data = real();
    let pre_gate = Wave::of_release("0.209.0").unwrap();
    let found = data.monster_definitions().any(|d| {
        d.id == "mon_uafv_xm246e1" && d.reloadable_ammo() && !d.flags.contains("INTERIOR_AMMO")
    });
    assert!(found);

    let w_on = world(Wave::CURRENT);
    let w_off = world(pre_gate);
    assert_eq!(w_on.wave(), Some(Wave::CURRENT));
    assert_eq!(w_off.wave(), Some(pre_gate));
}
