//! Public-API tests for resident shooting: snapshot validation, earlier-wave
//! compatibility, kills, and player death by gunshot.

use crt_core::{
    community::CommunityCatalog, Action, AttackPath, AttackSource, BodyPart, Catalog, Combatant,
    Gunshot, HitResult, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::sync::OnceLock;

fn data() -> &'static (Catalog, CommunityCatalog) {
    static DATA: OnceLock<(Catalog, CommunityCatalog)> = OnceLock::new();
    DATA.get_or_init(|| {
        let things = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"AMMO","id":"9mm","name":"9mm","symbol":"=","ammo_type":"9mm",
             "range":14,"damage":{"damage_type":"bullet","amount":31},"dispersion":60,"recoil":500,"count":50},
            {"type":"GUN","id":"glock_19","name":"glock","symbol":"(","skill":"pistol","ammo":["9mm"],
             "clip_size":15,"dispersion":480,"sight_dispersion":30,"handling":15,"reload":100,"volume":"500 ml","weight":"600 g"},
            {"type":"GENERIC","id":"stick","name":"stick","symbol":"/","bashing":5,"volume":"500 ml","weight":"400 g"},
            {"type":"MONSTER","id":"log","name":"log","hp":20,"speed":100,"attack_cost":100,
             "aggression":100,"vision_night":9,"diff":0,"flags":["SEES","IMMOBILE"]}
        ]);
        let people = json!([
            {"type":"faction","id":"gang","name":"gang","likes_u":0,"respects_u":0,
                "relations":{"your_followers":{"kill on sight":true}}},
            {"type":"npc_class","id":"NC_THUG","name":"thug","job_description":"A thug."},
            {"type":"npc","id":"thug","name_suffix":"thug","class":"NC_THUG","faction":"gang"}
        ]);
        (
            Catalog::from_json(&things.to_string()).unwrap(),
            CommunityCatalog::from_json(&people.to_string()).unwrap(),
        )
    })
}

fn start(wave: Option<Wave>) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "fill_ter":"t_floor","rows":vec![".........."; 4],"terrain":{}
    }))
    .unwrap();
    let mut w = World::new(spec.build(&data().0).unwrap(), Point { x: 2, y: 1 }).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.set_survivor(Survivor::new(&data().0)).unwrap();
    w.seed_combat(3);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_community(&data().1).unwrap();
    w.spawn_npc("thug", Point { x: 6, y: 1 }).unwrap();
    w.spawn_monster(Point { x: 8, y: 1 }, "log").unwrap();
    w
}

/// Checks snapshot validation for resident projectile reports: valid gun
/// reports load in `Wave::CURRENT` and are refused in earlier waves, and a
/// report naming a non-gun weapon is refused (#20).
#[test]
fn resident_shot_snapshot_validation_checks_wave_and_weapon() {
    let make = |wave: Option<Wave>, weapon: &str, defender: Combatant, part: Option<BodyPart>| {
        let w = start(wave);
        let mut snap: Value = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let report = json!({
            "attacker": Combatant::Resident(1),
            "defender": defender,
            "attack_roll": 500,
            "dodge_roll": 100,
            "source": AttackSource::Projectile,
            "result": HitResult::Hit,
            "part": part,
            "retaliation": false,
            "damage": [],
            "trajectory": AttackPath {
                gun: Some(Gunshot {
                    attack: "DEFAULT".into(),
                    weapon: weapon.into(),
                    ammo: "9mm".into(),
                }),
                origin: Point { x: 6, y: 1 },
                aim: Some(Point { x: 8, y: 1 }),
                path: vec![Point { x: 7, y: 1 }, Point { x: 8, y: 1 }],
                landing: Point { x: 8, y: 1 },
            },
        });
        snap["combat"]["report"] = json!({"attacks": [report], "armor": []});
        let mut fresh = start(wave);
        fresh.restore_snapshot(&serde_json::from_value(snap).unwrap(), |_| unreachable!())
    };
    make(
        Some(Wave::CURRENT),
        "glock_19",
        Combatant::Monster("log".into()),
        None,
    )
    .unwrap();
    assert!(make(
        Wave::of_release("0.209.0"),
        "glock_19",
        Combatant::Monster("log".into()),
        None
    )
    .is_err());
    assert!(make(
        Some(Wave::CURRENT),
        "stick",
        Combatant::Player,
        Some(BodyPart::Torso)
    )
    .is_err());
}

/// Checks that an earlier-release campaign (`0.209.0`) plays identically
/// without shooting state or `gunner` appearing in snapshots (#21).
#[test]
fn earlier_wave_never_creates_gunner_state() {
    let mut w = start(Wave::of_release("0.209.0"));
    for _ in 0..10 {
        w.apply(Action::Wait);
    }
    let snap: Value = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert!(snap["community"]["npcs"][0]["features"]["combat"]["gunner"].is_null());
}
