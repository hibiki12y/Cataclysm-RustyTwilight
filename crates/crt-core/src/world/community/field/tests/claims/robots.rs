//! CRT refuses to deactivate a robot that another system still tracks.
//! These links exist only inside the crate, so the guards are tested here.
use super::*;
use crate::{Direction, Point};

/// A friendly light turret east of the survivor in a v0.200.0 world.
fn turret() -> World<'static> {
    let player = json!({"turn":43200,"player":{"id":1,"name":"Scout","abs_pos":[2404,2400,0],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000},
        "active_monsters":[{"typeid":"mon_turret_light","pos_abs":[2405,2400,0],"hp":5,
            "friendly":-1,"ammo":{"9mmfmj":90}}]});
    let master = json!({"next_mission_id":1,"active_missions":[]});
    let region = json!({"layers":vec![json!([["field",32400]]);21]});
    let save = fixture(player, master, region);
    let d = &data().data;
    let mut w = save.build_nearby(d).unwrap();
    w.import_bn_save(&save).unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_lifecycle(81).unwrap();
    w.enable_vehicles(d.vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    w.enable_mobility(0).unwrap();
    w.enable_environment(save.calendar(), 9).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    save.populate_nearby(&mut w).unwrap();
    w.enable_web_fields().unwrap();
    w.enable_resident_webs().unwrap();
    w.enable_animal_mounts(save.base_height().unwrap()).unwrap();
    w.enable_animal_care().unwrap();
    w.enable_native_rescue_dogs().unwrap();
    w.enable_native_animal_followers().unwrap();
    w.enable_native_pet_leashes().unwrap();
    save.apply_combat_conditions(&mut w).unwrap();
    w.enable_mounted_travel().unwrap();
    w.enable_native_mount_fear().unwrap();
    w.enable_native_pet_orders().unwrap();
    w.enable_native_pet_bags().unwrap();
    w.enable_native_pet_storage().unwrap();
    w.enable_native_pet_stairs().unwrap();
    w.enable_native_mount_stairs().unwrap();
    w.enable_native_pet_stash().unwrap();
    w.enable_native_pet_stash_activity().unwrap();
    w.enable_native_mounted_combat().unwrap();
    w.enable_native_pet_push().unwrap();
    w.enable_native_companions().unwrap();
    w.enable_native_companion_actions().unwrap();
    w.enable_native_robot_controls().unwrap();
    w
}

/// A field-assignment target, a mission pet, a summon and a hub turret
/// belong to a CRT system that expects the creature to stay. Mark the
/// same friendly turret with each link in turn: the preview and the
/// command are refused and the world is unchanged. The unmarked turret
/// is the control and deactivates.
#[test]
fn tracked_robots_cannot_be_deactivated() {
    let base = turret();
    assert!(base.robot_shutdown(Direction::East).is_some());
    let slot = base.zombies[0].spawn_index;
    let mut site = base.clone();
    site.set_field_site(FieldSite {
        id: "MISSION_KILL_ZOMBIE_MOM".into(),
        at: Point { x: 0, y: 0 },
        targets: vec![slot],
        names: Default::default(),
        scanner: None,
    });
    let mut pet = base.clone();
    pet.zombies[0].mission_pet = Some(Box::new(
        serde_json::from_value(json!({"at":0,"giver":1,"mission":"MISSION_RESCUE_DOG",
            "zone":"valley","name":"Rex","kind":"mon_turret_light"}))
        .unwrap(),
    ));
    let mut summon = base.clone();
    summon.zombies[0].summon = Some(
        serde_json::from_value(json!({"friendly":true,"spell":"summon_turret","level":1,
            "cast_at":0,"until":6000}))
        .unwrap(),
    );
    let mut hub = base.clone();
    hub.zombies[0].hub_turret = true;
    for (name, mut w) in [
        ("site", site),
        ("pet", pet),
        ("summon", summon),
        ("hub", hub),
    ] {
        let state = |w: &World| serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let before = state(&w);
        assert_eq!(w.robot_shutdown(Direction::East), None, "{name}");
        assert!(w.deactivate_robot(Direction::East).is_err(), "{name}");
        assert_eq!(state(&w), before, "{name}");
        assert_eq!(w.monsters().len(), 1, "{name}");
    }
    let mut w = base;
    w.deactivate_robot(Direction::East).unwrap();
    assert!(w.monsters().is_empty());
}
