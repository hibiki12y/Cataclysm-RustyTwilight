//! Integration tests for monster `deployer`, `GRENADIER`, and
//! `GRENADIER_ELITE` special attacks (C09:deploy).

use crt_core::{Action, Catalog, MapSpec, MonsterAttitude, Point, Survivor, Wave, World};
use serde_json::json;

fn floor_world(catalog: &Catalog, player: Point, wave: Wave) -> World<'_> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": vec!["..............."; 15],
        "fill_ter": "t_floor",
    }))
    .unwrap();
    let mut w = World::new(spec.build(catalog).unwrap(), player).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(catalog)).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_lifecycle(1).unwrap();
    w
}

fn fixture() -> Catalog {
    let data = json!([
        {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT","FLAT"]},
        {
            "type":"GENERIC","id":"bot_c4_hack","name":"c4 hack","symbol":"r",
            "volume":"1 L","weight":"1 kg",
            "use_action":{"type":"place_monster","monster_id":"mon_c4_hack","difficulty":4,"moves":100}
        },
        {
            "type":"GENERIC","id":"bot_flashbang_hack","name":"flashbang hack","symbol":"r",
            "volume":"1 L","weight":"1 kg",
            "use_action":{"type":"place_monster","monster_id":"mon_flashbang_hack","difficulty":4,"moves":100}
        },
        {
            "type":"MONSTER","id":"mon_c4_hack","name":"c4 hack","hp":5,"speed":100,
            "attack_cost":100,"aggression":100,"vision_day":20,"default_faction":"zombie",
            "flags":["SEES"]
        },
        {
            "type":"MONSTER","id":"mon_flashbang_hack","name":"flashbang hack","hp":5,"speed":100,
            "attack_cost":100,"aggression":100,"vision_day":20,"default_faction":"zombie",
            "flags":["SEES"]
        },
        {
            "type":"MONSTER","id":"mon_test_deployer","name":"test deployer","hp":50,"speed":100,
            "attack_cost":100,"aggression":100,"vision_day":30,"vision_night":20,"default_faction":"zombie",
            "starting_ammo":{"bot_c4_hack":2},
            "special_attacks":[{
                "type":"deployer",
                "cooldown":1,
                "deployables":{
                    "bot_c4_hack":{"message":"The test deployer deploys a c4 hack","chance":1,"ammo_percentage":1.0,"range":2}
                }
            }],
            "flags":["SEES"]
        },
        {
            "type":"MONSTER","id":"mon_test_grenadier","name":"test grenadier","hp":50,"speed":100,
            "attack_cost":100,"aggression":100,"vision_day":30,"vision_night":20,"default_faction":"defense_bot",
            "starting_ammo":{"bot_c4_hack":1,"bot_flashbang_hack":1},
            "special_attacks":[["GRENADIER",1]],
            "flags":["SEES"]
        },
        {
            "type":"MONSTER","id":"mon_test_grenadier_elite","name":"test elite grenadier","hp":50,"speed":100,
            "attack_cost":100,"aggression":100,"vision_day":30,"vision_night":20,"default_faction":"defense_bot",
            "starting_ammo":{"bot_c4_hack":1,"bot_flashbang_hack":1},
            "special_attacks":[["GRENADIER_ELITE",1]],
            "flags":["SEES"]
        }
    ]);
    Catalog::from_json(&data.to_string()).unwrap()
}

/// Checks that a `deployer` attack spawns only up to its remaining ammo,
/// matches the thrower's faction (hostile), switches off when empty, and
/// stays disabled across save/reload.
#[test]
fn deployer_spawns_up_to_ammo_switches_off_and_persists() {
    let catalog = fixture();
    let mut w = floor_world(&catalog, Point { x: 2, y: 7 }, Wave::CURRENT);
    w.spawn_monster(Point { x: 7, y: 7 }, "mon_test_deployer")
        .unwrap();
    for _ in 0..8 {
        let _ = w.apply(Action::Wait);
    }
    let spawned: Vec<_> = w
        .monsters()
        .iter()
        .filter(|m| m.kind.id() == "mon_c4_hack")
        .collect();
    assert_eq!(spawned.len(), 2);
    assert!(spawned
        .iter()
        .all(|m| m.attitude(w.player()) == MonsterAttitude::Attack));
    assert!(w
        .attack_notices()
        .all(|n| !n.line.is_some_and(|l| l.en.starts_with("mon_"))));
    let deployer = w
        .monsters()
        .iter()
        .find(|m| m.kind.id() == "mon_test_deployer")
        .unwrap();
    assert!(w.named_attack_clocks(deployer).all(|c| c.off));

    let snap = w.snapshot().unwrap();
    let mut restored = floor_world(&catalog, Point { x: 2, y: 7 }, Wave::CURRENT);
    restored
        .spawn_monster(Point { x: 7, y: 7 }, "mon_test_deployer")
        .unwrap();
    restored
        .restore_snapshot(&snap, |_| anyhow::bail!("no other zone"))
        .unwrap();
    let deployer = restored
        .monsters()
        .iter()
        .find(|m| m.kind.id() == "mon_test_deployer")
        .unwrap();
    assert!(restored.named_attack_clocks(deployer).all(|c| c.off));
    for _ in 0..4 {
        let _ = restored.apply(Action::Wait);
    }
    assert_eq!(
        restored
            .monsters()
            .iter()
            .filter(|m| m.kind.id() == "mon_c4_hack")
            .count(),
        2
    );
}

/// Checks that `GRENADIER` and `GRENADIER_ELITE` spawn only up to their
/// remaining ammo, disable when empty, and stay disabled across save/reload.
#[test]
fn grenadier_and_elite_spawn_up_to_ammo_and_persist_off_state() {
    let catalog = fixture();
    for kind in ["mon_test_grenadier", "mon_test_grenadier_elite"] {
        let mut w = floor_world(&catalog, Point { x: 2, y: 7 }, Wave::CURRENT);
        w.spawn_monster(Point { x: 7, y: 7 }, kind).unwrap();
        for _ in 0..10 {
            let _ = w.apply(Action::Wait);
        }
        let spawned = w
            .monsters()
            .iter()
            .filter(|m| matches!(m.kind.id(), "mon_c4_hack" | "mon_flashbang_hack"))
            .count();
        assert_eq!(spawned, 2, "{kind} should spawn exactly 2 bots");
        let thrower = w.monsters().iter().find(|m| m.kind.id() == kind).unwrap();
        assert!(w.named_attack_clocks(thrower).all(|c| c.off));

        let snap = w.snapshot().unwrap();
        let mut restored = floor_world(&catalog, Point { x: 2, y: 7 }, Wave::CURRENT);
        restored.spawn_monster(Point { x: 7, y: 7 }, kind).unwrap();
        restored
            .restore_snapshot(&snap, |_| anyhow::bail!("no other zone"))
            .unwrap();
        for _ in 0..4 {
            let _ = restored.apply(Action::Wait);
        }
        let after = restored
            .monsters()
            .iter()
            .filter(|m| matches!(m.kind.id(), "mon_c4_hack" | "mon_flashbang_hack"))
            .count();
        assert_eq!(after, 2, "{kind} must stay disabled after reload");
    }
}

/// Checks that earlier waves (`0.209.0`) do not run deployer attacks.
#[test]
fn earlier_wave_does_not_deploy_bots() {
    let catalog = fixture();
    let mut w = floor_world(
        &catalog,
        Point { x: 2, y: 7 },
        Wave::of_release("0.209.0").unwrap(),
    );
    w.spawn_monster(Point { x: 7, y: 7 }, "mon_test_deployer")
        .unwrap();
    for _ in 0..6 {
        let _ = w.apply(Action::Wait);
    }
    assert_eq!(w.monsters().len(), 1);
}
