//! Monster gun targeting against residents and moving vehicles (`C01:targets`),
//! strictly gated on `COMBAT_GUN_TARGETS`.
use crt_core::vehicles::VehicleCatalog;
use crt_core::{
    community::CommunityCatalog, Calendar, Catalog, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::json;
use std::sync::OnceLock;

const PLAYER: Point = Point { x: 0, y: 0 };
const TURRET: Point = Point { x: 1, y: 2 };
const RESIDENT: Point = Point { x: 5, y: 2 };
const CAR: Point = Point { x: 6, y: 2 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".","flags":["FLAT","TRANSPARENT"]},
                {"type":"terrain","id":"t_wall","name":"wall","move_cost":0,"symbol":"#","flags":[]},
                {"type":"ammunition_type","id":"9mm","name":"9mm","default":"9mm"},
                {"type":"GUN","id":"t_gun","name":"turret gun","skill":"pistol","ammo":"9mm","clip_size":10,"range":16,"dispersion":10,"recoil":30,"reload":80,"weight":"1 kg","volume":"1 L"},
                {"type":"AMMO","id":"9mm","name":"9mm","ammo_type":"9mm","range":16,"damage":{"damage_type":"bullet","amount":10},"dispersion":10,"recoil":120,"count":10,"weight":"10 g","volume":"10 ml"},
                {"type":"MONSTER","id":"mon_turret_npc","name":"npc turret","default_faction":"bot","speed":100,"hp":50,"vision_day":20,"vision_night":20,"aggression":100,"morale":100,"flags":["SEES","IMMOBILE"],"starting_ammo":{"9mm":10},"special_attacks":[{"type":"gun","cooldown":1,"gun_type":"t_gun","ammo_type":["9mm"],"move_cost":150,"targeting_cost":100,"targeting_timeout":8,"require_targeting_player":true,"require_targeting_npc":true,"ranges":[[0,16,"SINGLE"]]}]},
                {"type":"MONSTER","id":"mon_turret_veh","name":"veh turret","default_faction":"bot","speed":100,"hp":50,"vision_day":20,"vision_night":20,"aggression":100,"morale":100,"flags":["SEES","IMMOBILE"],"starting_ammo":{"9mm":10},"special_attacks":[{"type":"gun","cooldown":1,"gun_type":"t_gun","ammo_type":["9mm"],"move_cost":150,"targeting_cost":100,"targeting_timeout":8,"require_targeting_player":true,"target_moving_vehicles":true,"ranges":[[0,16,"SINGLE"]]}]},
                {"type":"base_weather","id":"default","spring_temp":20,"summer_temp":20,"autumn_temp":20,"winter_temp":20,"base_wind":"0 km/h","base_wind_season_variation":100,"temperature_noise_amplitude":0,"temperature_daily_amplitude":0,"weather_types":["clear"]},
                {"type":"weather_type","id":"clear","precip":"none"}
            ])
            .to_string(),
        )
        .unwrap()
    })
}

fn people() -> &'static CommunityCatalog {
    static PEOPLE: OnceLock<CommunityCatalog> = OnceLock::new();
    PEOPLE.get_or_init(|| {
        CommunityCatalog::from_json(
            &json!([
                {"type":"faction","id":"no_faction","name":"Nobody","likes_u":0,"respects_u":0,"mon_faction":"human"},
                {"type":"npc_class","id":"NC_TEST","name":{"str":"Test"},"job_description":"A test."},
                {"type":"npc","id":"pat","name_unique":"Pat","class":"NC_TEST","faction":"no_faction","chat":"TALK_NONE","attitude":0}
            ])
            .to_string(),
        )
        .unwrap()
    })
}

fn fleet() -> &'static VehicleCatalog {
    static FLEET: OnceLock<VehicleCatalog> = OnceLock::new();
    FLEET.get_or_init(|| {
        VehicleCatalog::from_json(
            &json!([
                {"type":"vehicle_part","id":"frame","name":{"str":"frame"},"item":"frame","symbol":"#","location":"structure","durability":200,"flags":["OPAQUE"]},
                {"type":"vehicle_part","id":"controls","name":{"str":"controls"},"item":"controls","symbol":"h","location":"on_floor","durability":200,"flags":["CONTROLS","SEAT","BOARDABLE"]},
                {"type":"vehicle","id":"cart","name":"cart","parts":[{"x":0,"y":0,"parts":["frame","controls"]}]}
            ])
            .to_string(),
        )
        .unwrap()
    })
}

fn setup(wave: Wave, with_npc: bool, with_vehicle: bool) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [
            ".#........",
            "##........",
            "..........",
            ".........."
        ],
        "fill_ter": "t_floor",
        "terrain": { "#": "t_wall" }
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), PLAYER).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.seed_combat(42);
    w.prepare_gun_mods().unwrap();
    w.enable_ranged().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_weapon_attacks().unwrap();
    w.enable_monster_guns().unwrap();
    let cal = Calendar::new(0, 12, 14).unwrap();
    w.enable_environment(cal, 1).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_web_fields().unwrap();
    w.enable_mobility(0).unwrap();
    w.enable_animal_mounts(175).unwrap();
    if with_npc {
        w.enable_community(people()).unwrap();
        w.spawn_npc("pat", RESIDENT).unwrap();
    }
    if with_vehicle {
        w.enable_vehicles(fleet(), cal).unwrap();
        w.spawn_vehicle("cart", CAR, crt_core::Direction::East, 100)
            .unwrap();
    }
    w
}

/// Under `COMBAT_GUN_TARGETS`, a turret with `require_targeting_npc: true`
/// aims at a hostile resident first, preserves its remaining aim clock across
/// snapshot save/restore, and fires after the cooldown elapses.
#[test]
fn gun_monster_aims_and_shoots_resident_and_persists_aim_across_snapshot() {
    let mut w = setup(Wave::CURRENT, true, false);
    w.spawn_monster(TURRET, "mon_turret_npc").unwrap();

    // First turn acquires aim on the resident (no shot fired yet).
    w.advance_time(100).unwrap();
    let m = w.monsters().first().unwrap();
    let before = w.monster_gun_status(m);
    assert_eq!(before.len(), 1);
    assert!(before[0].aimed > 0, "expected turret to acquire aim");
    assert_eq!(before[0].shots, 10, "aiming turn should not spend ammo");

    // Snapshot JSON records `target: { resident: 1 }` while aiming and preserves remaining time.
    let snap = w.snapshot().unwrap();
    let raw = serde_json::to_value(&snap).unwrap();
    assert_eq!(
        raw["zones"][0]["monsters"][0]["timers"]["guns"]["gun"]["target"],
        json!({"resident": 1}),
        "snapshot: {}",
        raw["zones"][0]["monsters"][0]["timers"]["guns"]
    );

    // Earlier wave (`0.209.0`) rejects a snapshot carrying `target`.
    let mut old = setup(Wave::of_release("0.209.0").unwrap(), true, false);
    old.spawn_monster(TURRET, "mon_turret_npc").unwrap();
    assert!(old
        .restore_snapshot(&snap, |_| anyhow::bail!("no other zone"))
        .is_err());

    let mut restored = setup(Wave::CURRENT, true, false);
    restored.spawn_monster(TURRET, "mon_turret_npc").unwrap();
    restored
        .restore_snapshot(&snap, |_| anyhow::bail!("no other zone"))
        .unwrap();
    let rm = restored.monsters().first().unwrap();
    let after = restored.monster_gun_status(rm);
    assert_eq!(after[0].aimed, before[0].aimed);
    assert_eq!(after[0].cooldown, before[0].cooldown);

    // Advancing past cooldown lets the turret fire at the resident.
    for _ in 0..4 {
        restored.advance_time(100).unwrap();
    }
    let rm = restored.monsters().first().unwrap();
    assert!(
        restored.monster_gun_status(rm)[0].shots < 10,
        "expected turret to fire at resident"
    );
    let hit_resident = restored.combat_report().is_some_and(|report| {
        report
            .attacks
            .iter()
            .any(|a| matches!(a.defender, crt_core::Combatant::Resident(1)))
    });
    assert!(hit_resident, "expected AttackReport targeting Resident(1)");
}

/// A turret with `target_moving_vehicles: true` skips parked vehicles
/// (`speed == 0`).
#[test]
fn gun_monster_skips_parked_vehicle() {
    let mut w = setup(Wave::CURRENT, false, true);
    w.spawn_monster(TURRET, "mon_turret_veh").unwrap();

    for _ in 0..3 {
        w.advance_time(100).unwrap();
    }
    let m = w.monsters().first().unwrap();
    assert_eq!(w.monster_gun_status(m)[0].shots, 10);
    let raw = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert!(raw["zones"][0]["monsters"][0]["timers"]["guns"]
        .get("gun")
        .is_none());
}
