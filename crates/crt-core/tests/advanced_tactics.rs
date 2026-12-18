//! Advanced monster behavior through paid actions, physical drops and actual snapshots.
use crt_core::{
    community::CommunityCatalog,
    vehicles::VehicleCatalog,
    Action, AttackSource, Calendar, Catalog, Combatant, DamageType,
    Direction::{East, West},
    MapSpec, Outcome, Point, SpecialAttack, Survivor, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

fn p(x: u16) -> Point {
    Point { x, y: 2 }
}
fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let rows=json!([
            {"type":"terrain","id":"ground","name":"ground","move_cost":2,"symbol":".","flags":["TRANSPARENT","FLAT"]},
            {"type":"terrain","id":"wall","name":"wall","move_cost":0,"symbol":"#"},
            {"type":"GENERIC","id":"club","weight":"100 g","volume":"50 ml","bashing":10},
            {"type":"GENERIC","id":"coin","weight":"1 g","volume":"1 ml"},
            {"type":"item_group","id":"gear","subtype":"collection","entries":[{"item":"club"}]},
            {"type":"item_group","id":"body","subtype":"collection","entries":[{"item":"coin"}]},
            {"type":"MONSTER","abstract":"base","hp":120,"speed":100,"vision_day":18,"vision_night":18,"aggression":100,"morale":100,"melee_skill":30,"melee_dice":2,"melee_dice_sides":3,"flags":["SEES","HEARS","GROUP_BASH"]},
            {"type":"MONSTER","id":"scout","copy-from":"base","default_faction":"pack","flags":["HEARS","GROUP_BASH"]},
            {"type":"MONSTER","id":"follower","copy-from":"scout","flags":["GROUP_BASH"]},
            {"type":"MONSTER","id":"stranger","copy-from":"follower","default_faction":"other"},
            {"type":"MONSTER","id":"caller","copy-from":"base","special_attacks":[["SHRIEK_ALERT",5]]},
            {"type":"MONSTER","id":"wolf","copy-from":"caller","special_attacks":[["HOWL",10]]},
            {"type":"MONSTER","id":"snake","copy-from":"wolf","aggression":-50,"aggro_character":false,"delete":{"special_attacks":["HOWL"]},"extend":{"special_attacks":[["RATTLE",6]]}},
            {"type":"MONSTER","id":"acid","copy-from":"base","special_attacks":[["ACID",20]]},
            {"type":"MONSTER","id":"barf","copy-from":"base","special_attacks":[["ACID_BARF",4]]},
            {"type":"MONSTER","id":"brute","copy-from":"base","special_attacks":[{"id":"smash","move_cost":100,"throw_strength":100}]},
            {"type":"MONSTER","id":"passive","copy-from":"base","speed":0,"aggression":0,"flags":["IMMOBILE"]},
            {"type":"MONSTER","id":"armed","copy-from":"base","speed":0,"melee_skill":1,"monster_weapon":"gear","death_drops":"body","flags":["REVIVES"]},
            {"type":"MONSTER","id":"weak","copy-from":"base","speed":0,"hp":1,"death_drops":"body","flags":["IMMOBILE"]},
            {"type":"MONSTER","id":"target","copy-from":"base","hp":500,"flags":["SEES"]},
            {"type":"MONSTER","id":"immune","copy-from":"target","flags":["STUN_IMMUNE","FLIES"]},
            {"type":"MONSTER","id":"young","copy-from":"passive","hp":8,"upgrades":{"age_grow":1,"into":"adult"}},
            {"type":"MONSTER","id":"adult","copy-from":"passive","hp":16,"upgrades":{"age_grow":2,"into_group":"grown"}},
            {"type":"monstergroup","name":"grown","default":"elder"},
            {"type":"MONSTER","id":"elder","copy-from":"passive","hp":32},
            {"type":"martial_art","id":"training","allow_melee":true,"techniques":["sweep","disarm","spin","wide","impale"]},
            {"type":"technique","id":"sweep","unarmed_allowed":true,"stun_dur":2,"down_dur":1},
            {"type":"technique","id":"disarm","unarmed_allowed":true,"disarms":true},
            {"type":"technique","id":"spin","unarmed_allowed":true,"aoe":"spin"},
            {"type":"technique","id":"wide","unarmed_allowed":true,"aoe":"wide"},
            {"type":"technique","id":"impale","unarmed_allowed":true,"aoe":"impale"}
        ]);
        Catalog::from_json(&rows.to_string()).unwrap()
    })
}
fn empty<'a>(d: &'a Catalog, row: &str, x: u16) -> World<'a> {
    let spec: MapSpec = serde_json::from_value(if d.terrain("ground").is_some() {
        json!({"rows":vec![row;5],"fill_ter":"ground","terrain":{"#":"wall"}})
    } else {
        json!({"rows":vec![row;5],"fill_ter":"t_floor"})
    })
    .unwrap();
    World::new(spec.build(d).unwrap(), p(x)).unwrap()
}
fn setup(x: u16, row: &str, enemies: &[(Point, &str)], advanced: bool) -> World<'static> {
    let d = data();
    let mut w = empty(d, row, x);
    w.set_survivor(Survivor {
        strength: 20,
        dexterity: 20,
        melee: 10,
        ..Survivor::new(d)
    })
    .unwrap();
    w.enable_injuries().unwrap();
    w.seed_combat(42);
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_lifecycle(51).unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    if advanced {
        w.enable_advanced_tactics().unwrap();
    }
    w.enable_martial_arts(10, &["training"]).unwrap();
    w.set_martial_style(Some("training")).unwrap();
    for &(at, id) in enemies {
        w.spawn_monster(at, id).unwrap();
    }
    w
}
fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn restored(w: &World<'_>, mut fresh: World<'static>) -> World<'static> {
    fresh
        .restore_snapshot(&serde_json::from_value(save(w)).unwrap(), |_| {
            Ok(empty(data(), "......", 1))
        })
        .unwrap();
    assert_eq!(save(&fresh), save(w));
    fresh
}
fn rejects(mut fresh: World<'static>, state: Value) {
    let old = save(&fresh);
    assert!(fresh
        .restore_snapshot(&serde_json::from_value(state).unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(save(&fresh), old);
}

/// A parked monster catches up across direct and group upgrades. Earlier
/// campaigns stop after one stage, and a forged stage date is rejected.
#[test]
fn elapsed_growth_replays_each_stage() {
    const DAY: u32 = 24 * 360_000;
    for advanced in [false, true] {
        let start = || setup(1, "......", &[(p(2), "young")], advanced);
        let mut w = start();
        w.enter_zone("far", Some(empty(data(), "......", 1)))
            .unwrap();
        w.advance_time(3 * DAY).unwrap();
        let mut w = restored(&w, start());
        w.enter_zone("valley", None).unwrap();
        let m = &w.monsters()[0];
        assert_eq!(
            (m.kind.id(), m.hp),
            if advanced {
                ("elder", 32)
            } else {
                ("adult", 16)
            }
        );
        let w = restored(&w, start());
        let mut state = save(&w);
        let history = &mut state["lifecycle"]["zones"]["valley"]["changed"]["0"];
        if advanced {
            assert_eq!(history["stages"], json!([1, 3]));
        } else {
            assert!(history.get("stages").is_none());
        }
        history["stages"] = json!([1, 2]);
        let before = save(&start());
        let mut fresh = start();
        assert!(fresh
            .restore_snapshot(&serde_json::from_value(state).unwrap(), |_| Ok(empty(
                data(),
                "......",
                1
            )))
            .is_err());
        assert_eq!(save(&fresh), before);
    }
}

/// A far scout relays the heard location across two sight links. After
/// sound and short-term memory expire, a resumed pack keeps walking.
#[test]
fn a_pack_investigates_a_distant_noise_without_tracking_the_player() {
    let row = ".".repeat(48);
    let start = || {
        setup(
            0,
            &row,
            &[
                (p(26), "scout"),
                (p(32), "follower"),
                (p(38), "follower"),
                (p(39), "stranger"),
            ],
            true,
        )
    };
    let mut w = start();
    w.emit_sound(p(3), 120).unwrap();
    for actor in &w.monsters()[..3] {
        assert_eq!(actor.rally_destination(0), Some(p(3)));
    }
    assert_eq!(w.monsters()[3].rally_destination(0), None);
    w.advance_time(900).unwrap();
    let mut copy = restored(&w, start());
    for x in [&mut w, &mut copy] {
        x.advance_time(1200).unwrap();
    }
    assert_eq!(save(&w), save(&copy));
    assert!(w.monsters()[2].position.x <= 18);
    assert_eq!(w.monsters()[3].position, p(39));
    let mut state = save(&w);
    state["zones"][0]["monsters"][0]["timers"]["rally"] = json!([{"x":49,"y":2},4000]);
    rejects(start(), state);
}

/// Visible links cannot cross a wall. Ordinary footsteps and legacy
/// campaigns do not create persisted long-distance destinations.
#[test]
fn quiet_sounds_and_walls_limit_the_relay() {
    for advanced in [true, false] {
        let mut w = setup(
            0,
            ".......#.......",
            &[(p(5), "scout"), (p(9), "follower")],
            advanced,
        );
        w.emit_sound(p(1), 80).unwrap();
        assert_eq!(w.monsters()[0].rally_destination(0), None);
        w.emit_sound(p(1), 120).unwrap();
        assert_eq!(
            w.monsters()[0].rally_destination(0),
            advanced.then_some(p(1))
        );
        assert_eq!(w.monsters()[1].rally_destination(0), None);
    }
}

/// The inherited, replaced and deleted attacks each spend their actual
/// move costs and store a validated deadline through a snapshot.
#[test]
fn warnings_have_distinct_ranges_costs_and_sound() {
    for (id, gap, kind, moves, cooldown, volume) in [
        ("caller", 13, SpecialAttack::ShriekAlert, 150, 60, 120),
        ("wolf", 4, SpecialAttack::Howl, 200, 10, 100),
        ("snake", 4, SpecialAttack::Rattle, 20, 6, 60),
    ] {
        let start = || setup(1, "................", &[(p(1 + gap), id)], true);
        let mut w = start();
        w.advance_time(moves - 1).unwrap();
        assert_eq!(w.last_special_attack(), None);
        w.advance_time(1).unwrap();
        assert_eq!(w.last_special_attack(), Some(kind));
        assert_eq!(w.last_special_attacker(), Some(id));
        let mut wrong = save(&w);
        wrong["tactics"]["last_attacker"] = json!("passive");
        rejects(start(), wrong);
        assert_eq!(
            w.monsters()[0].special_ready_at(kind),
            Some(u64::from(moves) + cooldown * 100)
        );
        assert_eq!(w.sound_at(p(1 + gap)), volume);
        let w = restored(&w, start());
        let mut state = save(&w);
        state["zones"][0]["monsters"][0]["timers"]["ready"]
            [serde_json::to_value(kind).unwrap().as_str().unwrap()] = json!(999_999);
        rejects(start(), state);
    }
}

/// Acid uses the typed damage pipeline. Projectile attacks have a source
/// and a range, whereas adjacent vomit is paid as a separate contact attack.
#[test]
fn acid_requires_a_clear_lane_and_uses_typed_combat() {
    for (id, gap, attack, moves, source) in [
        (
            "acid",
            6,
            SpecialAttack::Acid,
            300,
            AttackSource::Projectile,
        ),
        ("barf", 1, SpecialAttack::AcidBarf, 80, AttackSource::Melee),
    ] {
        let start = || setup(1, ".........", &[(p(1 + gap), id)], true);
        let mut w = start();
        w.advance_time(moves).unwrap();
        assert_eq!(w.last_special_attack(), Some(attack));
        let report = &w.combat_report().unwrap().attacks[0];
        assert_eq!(report.source, source);
        assert_eq!(report.attacker, Combatant::Monster(id.into()));
        assert_eq!(report.damage[0].kind, DamageType::Acid);
        restored(&w, start());
    }
    for (row, actors) in [
        ("....#....", vec![(p(7), "acid")]),
        (".........", vec![(p(7), "acid"), (p(4), "passive")]),
    ] {
        let mut w = setup(1, row, &actors, true);
        w.emit_sound(p(1), 120).unwrap();
        w.advance_time(100).unwrap();
        assert_ne!(w.monsters()[0].position, p(7));
        assert_eq!(w.last_special_attack(), None);
    }
}

/// A smash must stop before a resident, vehicle, wall or monster, without
/// moving the blocker or letting the survivor occupy the same square.
#[test]
fn smash_respects_occupied_squares() {
    let npcs = CommunityCatalog::from_json(
        &json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"guard","name_suffix":"guard","class":"helper","faction":"camp"}
        ])
        .to_string(),
    )
    .unwrap();
    let cars = VehicleCatalog::from_json(
        &json!([
            {"type":"vehicle_part","id":"wheel","item":"wheel","durability":40},
            {"type":"vehicle","id":"cart","parts":[{"x":1,"y":0,"part":"wheel"}]}
        ])
        .to_string(),
    )
    .unwrap();
    for blocker in ["wall", "monster", "npc", "car", "empty"] {
        let mut w = setup(
            5,
            if blocker == "wall" {
                "...#....."
            } else {
                "........."
            },
            &[(p(6), "brute")],
            true,
        );
        match blocker {
            "monster" => w.spawn_monster(p(3), "passive").unwrap(),
            "npc" => {
                w.enable_community(&npcs).unwrap();
                w.spawn_npc("guard", p(3)).unwrap();
            }
            "car" => {
                w.enable_vehicles(&cars, Calendar::default()).unwrap();
                w.spawn_vehicle("cart", p(4), West, 0).unwrap();
            }
            _ => {}
        }
        w.advance_time(100).unwrap();
        assert_eq!(w.last_special_attack(), Some(SpecialAttack::Smash));
        assert_eq!(
            w.player(),
            if blocker == "empty" { p(2) } else { p(4) },
            "{blocker}"
        );
    }
}

/// Removing the primary target must not change the identities of pending
/// targets. Each area has its own geometry and never hits the neutral actor.
#[test]
fn area_attacks_charge_once_and_survive_slot_removal() {
    for (technique, count) in [("wide", 3), ("spin", 4), ("impale", 2)] {
        let start = || {
            setup(
                2,
                ".......",
                &[
                    (p(3), "weak"),
                    (Point { x: 3, y: 1 }, "weak"),
                    (Point { x: 3, y: 3 }, "weak"),
                    (p(1), "weak"),
                    (p(4), "weak"),
                    (Point { x: 2, y: 1 }, "passive"),
                ],
                true,
            )
        };
        let mut w = start();
        w.set_technique(Some(technique)).unwrap();
        let price = w.attack_cost();
        assert_eq!(w.apply(Action::Step(East)), Outcome::Killed);
        assert_eq!(w.elapsed_moves(), u64::from(price));
        assert_eq!(
            w.combat_report().unwrap().attacks.len(),
            count,
            "{technique}"
        );
        assert!(w
            .monsters()
            .iter()
            .any(|m| m.kind.id() == "passive" && m.hp == 120));
        assert_eq!(w.kills() as usize, count);
        assert_eq!(w.corpses().count(), count);
        restored(&w, start());
    }
}

/// A stunned monster loses its turn and cannot bank movement credit.
/// STUN_IMMUNE and flying targets retain normal behavior.
#[test]
fn timed_status_expires_without_a_burst_of_banked_actions() {
    for immune in [false, true] {
        let start = || {
            setup(
                1,
                "......",
                &[(p(2), if immune { "immune" } else { "target" })],
                true,
            )
        };
        let mut w = start();
        w.set_technique(Some("sweep")).unwrap();
        assert_eq!(w.apply(Action::Step(East)), Outcome::Hit);
        assert_eq!(
            w.monsters()[0].stunned_until(),
            if immune { 0 } else { 200 }
        );
        assert_eq!(w.monsters()[0].down_until(), if immune { 0 } else { 100 });
        let mut w = restored(&w, start());
        let mut bad = save(&w);
        bad["zones"][0]["monsters"][0]["timers"] =
            json!({"ready":{},"holding_until":0,"stunned_until":30000});
        rejects(start(), bad);
        w.advance_time(199 - w.elapsed_moves() as u32).unwrap();
        assert_eq!(w.damage_taken() > 0, immune);
        if !immune {
            w.advance_time(100).unwrap();
            assert_eq!(w.damage_taken(), 0);
            w.advance_time(1).unwrap();
            assert!(w.damage_taken() > 0);
        }
    }
}

/// A disarmed monster keeps its pre-rolled death loot but never supplies
/// its physical weapon a second time, even after restoring and reviving.
#[test]
fn weapon_group_drops_only_once() {
    for disarm in [false, true] {
        let start = || setup(1, "......", &[(p(2), "armed")], true);
        let mut w = start();
        assert!(w.monsters()[0].armed());
        if disarm {
            w.set_technique(Some("disarm")).unwrap();
            assert_eq!(w.apply(Action::Step(East)), Outcome::Hit);
            assert!(w.monsters()[0].disarmed());
            assert_eq!(w.items_at(p(2)), &[(data().item_kind("club").unwrap(), 1)]);
            w = restored(&w, start());
        }
        for _ in 0..30 {
            if w.apply(Action::Step(East)) == Outcome::Killed {
                break;
            }
        }
        assert_eq!(w.kills(), 1);
        let mut w = restored(&w, start());
        w.enter_zone("far", Some(empty(data(), "......", 1)))
            .unwrap();
        w.advance_time(6 * 360_000).unwrap();
        w.enter_zone("valley", None).unwrap();
        assert!(!w.monsters()[0].armed());
        let w = restored(&w, start());
        assert_eq!(w.items_at(p(2)).len(), 2);
        assert_eq!(
            w.instances()
                .filter(|it| w.item_id(it.kind) == "club")
                .count(),
            1
        );
    }
}

/// New attack clocks and effects may not be smuggled into an old campaign.
#[test]
fn original_campaign_rules_keep_legacy_attacks_and_reject_new_state() {
    let start = || setup(1, "......", &[(p(2), "barf")], false);
    let mut w = start();
    assert!(w.set_technique(Some("sweep")).is_err());
    w.advance_time(100).unwrap();
    assert_eq!(w.last_special_attack(), None);
    let mut state = save(&w);
    state["zones"][0]["monsters"][0]["timers"] =
        json!({"ready":{"acid_barf":100},"holding_until":0});
    rejects(start(), state);
    rejects(start(), save(&setup(1, "......", &[(p(2), "barf")], true)));
}

/// Resolve the BN feral's dedicated pipe group and remove the pipe with
/// a real brawling technique, preserving the ordinary death group.
#[test]
fn real_feral_disarm_uses_actual_groups_and_style() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let d = Catalog::load(&root).unwrap();
    let mut w = empty(&d, "......", 1);
    w.set_survivor(Survivor {
        strength: 20,
        dexterity: 20,
        melee: 10,
        ..Survivor::new(&d)
    })
    .unwrap();
    w.enable_injuries().unwrap();
    w.seed_combat(42);
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_martial_arts(10, &["style_brawling"]).unwrap();
    w.set_martial_style(Some("style_brawling")).unwrap();
    w.set_technique(Some("tec_brawl_disarm_unarmed")).unwrap();
    w.spawn_monster(p(2), "mon_feral_human_pipe").unwrap();
    let loot = w.monsters()[0].death_loot().to_vec();
    for _ in 0..5 {
        w.apply(Action::Step(East));
        if w.monsters()[0].disarmed() {
            break;
        }
    }
    assert!(w.monsters()[0].disarmed());
    assert_eq!(w.items_at(p(2)), &[(d.item_kind("pipe").unwrap(), 1)]);
    assert_eq!(w.monsters()[0].death_loot(), loot);
    let spitter = d.monster_definition("mon_zombie_spitter").unwrap();
    assert_eq!(spitter.tactics.advanced[&SpecialAttack::Acid].cost, 300);
    assert_eq!(spitter.tactics.advanced[&SpecialAttack::Acid].cooldown, 20);
}
