//! Exercise attacks with real action budgets and the ordinary save decoder.
use crt_core::{
    community::CommunityCatalog, vehicles::VehicleCatalog, BodyPart, Calendar, Catalog,
    CombatCondition::*, DamageType, Direction::West, MapSpec, Point, SpecialAttack::*, Survivor,
    World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

fn p(x: u16) -> Point {
    Point { x, y: 2 }
}
fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(||{
        let records=json!([
            {"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":".","flags":["TRANSPARENT","FLAT"]},
            {"type":"terrain","id":"wall","name":"wall","move_cost":0,"symbol":"#"},
            {"type":"GENERIC","id":"stone","weight":"1 g","volume":"5 ml"},
            {"type":"MONSTER","abstract":"base","hp":120,"speed":100,"vision_day":20,"vision_night":20,"aggression":100,"morale":100,"melee_skill":50,"melee_dice":1,"melee_dice_sides":1,"flags":["SEES"]},
            {"type":"MONSTER","id":"still","copy-from":"base","speed":0,"flags":["IMMOBILE"]},
            {"type":"MONSTER","id":"hunter","copy-from":"base","special_attacks":[{"type":"leap","cooldown":6,"max_range":5,"min_consider_range":3,"max_consider_range":7,"move_cost":0}]},
            {"type":"MONSTER","id":"grounded","copy-from":"hunter","delete":{"special_attacks":["leap"]}},
            {"type":"MONSTER","id":"impaler","copy-from":"base","special_attacks":[["impale",13]]},
            {"type":"MONSTER","id":"injector","copy-from":"impaler","special_attacks":[{"id":"inject","move_cost":100}]},
            {"type":"MONSTER","id":"stretcher","copy-from":"base","special_attacks":["stretch_attack"]},
            {"type":"MONSTER","id":"grabber","copy-from":"base","grab_strength":3,"special_attacks":[["RANGED_PULL",10]]},
            {"type":"MONSTER","id":"dragger","copy-from":"base","special_attacks":[["GRAB_DRAG",6]]},
            {"type":"MONSTER","id":"bile","copy-from":"base","special_attacks":[["BOOMER",50]]},
            {"type":"MONSTER","id":"stunner","copy-from":"base","special_attacks":[["SHRIEK_ALERT",5],["SHRIEK_STUN",10]]},
            {"type":"MONSTER","id":"officer","copy-from":"base","special_attacks":[["TAZER",6]]},
            {"type":"MONSTER","id":"executor","copy-from":"base","special_attacks":["execute",["GRAB",7]]},
            {"type":"monster_attack","id":"impale","attack_type":"melee","cooldown":20,"move_cost":150,"min_mul":1,"body_parts":[["hand_l",1]],"damage_max_instance":[{"damage_type":"stab","amount":10}],"effects":[{"id":"bleed","duration":100},{"id":"downed","duration":3}]},
            {"type":"monster_attack","id":"inject","attack_type":"melee","cooldown":30,"move_cost":200,"body_parts":[["arm_r",1]],"damage_max_instance":{"damage_type":"stab","amount":5},"effects":[{"id":"poison","duration":30},{"id":"venom_weaken","duration":20},{"id":"bouldering","duration":2}]},
            {"type":"monster_attack","id":"stretch_attack","attack_type":"melee","max_range":3,"min_range":2,"damage_max_instance":[{"damage_type":"cut","amount":12}]},
            {"type":"monster_attack","id":"execute","attack_type":"melee","requires_grab":true,"min_mul":1,"damage_max_instance":[{"damage_type":"stab","amount":3},{"damage_type":"heat","amount":5}]}
        ]);
        Catalog::from_json(&records.to_string()).unwrap()
    })
}
fn empty(row: &str) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(
        json!({"rows":vec![row;5],"fill_ter":"floor","terrain":{"#":"wall"}}),
    )
    .unwrap();
    World::new(spec.build(data()).unwrap(), p(1)).unwrap()
}
fn start(row: &str, id: &str, x: u16, enabled: bool) -> World<'static> {
    let mut w = empty(row);
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.seed_combat(42);
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    if enabled {
        w.enable_combat_effects().unwrap();
    }
    w.enable_senses(Calendar::default()).unwrap();
    w.spawn_monster(p(x), id).unwrap();
    w
}
const ROOM: &str = "..........";
fn game(id: &str, x: u16) -> World<'static> {
    start(ROOM, id, x, true)
}
fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn resume(w: &World<'_>, mut fresh: World<'static>) -> World<'static> {
    fresh
        .restore_snapshot(&serde_json::from_value(save(w)).unwrap(), |_| {
            Ok(empty(ROOM))
        })
        .unwrap();
    assert_eq!(save(&fresh), save(w));
    fresh
}
fn reject(mut w: World<'static>, state: Value) {
    let before = save(&w);
    assert!(w
        .restore_snapshot(&serde_json::from_value(state).unwrap(), |_| Ok(empty(ROOM)))
        .is_err());
    assert_eq!(save(&w), before);
}

/// Load the real BN tables and verify named attacks and leap variant costs
/// survive inheritance without becoming available to older campaigns.
#[test]
fn real_monsters_resolve_named_attacks() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let d = Catalog::load(&root).unwrap();
    let hunter = d.monster_definition("mon_zombie_hunter").unwrap();
    assert!(hunter
        .tactics
        .available(true, true)
        .any(|(&k, _)| k == Leap));
    assert!(!hunter
        .tactics
        .available(true, false)
        .any(|(&k, _)| k == Leap));
    for (kind, cost) in [
        (Impale, 150),
        (LongSwipe, 150),
        (Stretch, 200),
        (Sting, 260),
        (Leap, 0),
    ] {
        assert!(
            d.monster_definitions().any(|m| m
                .tactics
                .available(true, true)
                .any(|(&k, t)| k == kind && t.cost == cost)),
            "{kind:?}"
        );
    }
}

/// A free leap can run once even with one move of credit. Its clock is
/// restored, and deleted, distant and pre-upgrade leaps never run.
#[test]
fn leap_obeys_range_clock_and_era() {
    let mut w = game("hunter", 7);
    w.advance_time(1).unwrap();
    assert_eq!(w.last_special_attack(), Some(Leap));
    assert_eq!(w.monsters()[0].position, p(2));
    assert_eq!(w.monsters()[0].special_ready_at(Leap), Some(601));
    let mut resumed = resume(&w, game("hunter", 7));
    w.advance_time(99).unwrap();
    resumed.advance_time(99).unwrap();
    assert_eq!(save(&resumed), save(&w));
    for (kind, x, enabled) in [
        ("hunter", 7, false),
        ("hunter", 9, true),
        ("hunter", 3, true),
        ("grounded", 7, true),
    ] {
        let mut w = start(ROOM, kind, x, enabled);
        w.advance_time(1).unwrap();
        assert_eq!(w.monsters()[0].position, p(x));
        assert_eq!(w.last_special_attack(), None);
    }
    let old = start(ROOM, "hunter", 7, false);
    let mut forged = save(&old);
    forged["zones"][0]["monsters"][0]["timers"] = json!({"ready":{"leap":10},"holding_until":0});
    reject(old, forged);
    reject(start(ROOM, "hunter", 7, false), save(&resumed));
}

/// A delayed weighted stab causes bleeding only on the selected arm and
/// applies a time-limited movement penalty. Forged deadlines fail atomically.
#[test]
fn contact_wounds_and_clocks_round_trip() {
    let mut w = game("impaler", 2);
    let normal = w.speed();
    w.advance_time(149).unwrap();
    assert!(w.combat_report().is_none());
    w.advance_time(1).unwrap();
    let report = &w.combat_report().unwrap().attacks[0];
    assert_eq!(report.part, Some(BodyPart::ArmL));
    assert_eq!(report.damage[0].kind, DamageType::Stab);
    assert_eq!(report.damage[0].raw, 10);
    assert_eq!(
        w.injuries().unwrap().part(BodyPart::ArmL).bleed_seconds,
        100
    );
    assert_eq!(w.combat_conditions()[&Downed], 300);
    assert_eq!(w.monsters()[0].special_ready_at(Impale), Some(1450));
    assert!(w.speed() < normal);
    let mut after = resume(&w, game("impaler", 2));
    after.advance_time(300).unwrap();
    assert!(after.combat_conditions().is_empty());
    for deadline in [150, 451, u64::MAX] {
        let mut forged = save(&w);
        forged["tactics"]["effects"]["conditions"]["downed"] = json!(deadline);
        reject(game("impaler", 2), forged);
    }
}

/// Venom stays with the survivor when the attacker is parked. Compare
/// one long wait with shorter waits across the final poison tick.
#[test]
fn poison_crosses_zone_boundaries_and_expires() {
    let mut w = game("injector", 2);
    w.advance_time(100).unwrap();
    assert_eq!(w.combat_conditions()[&Poisoned], 3000);
    assert_eq!(w.combat_conditions()[&Weakened], 2000);
    assert_eq!(w.combat_conditions()[&Unsteady], 200);
    w.enter_zone("safe", Some(empty(ROOM))).unwrap();
    let before = w.injuries().unwrap().part(BodyPart::Torso).hp;
    let mut other = resume(&w, game("injector", 2));
    w.advance_time(3000).unwrap();
    for _ in 0..30 {
        other.advance_time(100).unwrap();
    }
    assert_eq!(w.injuries().unwrap().part(BodyPart::Torso).hp, before - 6);
    assert_eq!(
        other.injuries().unwrap().part(BodyPart::Torso).hp,
        before - 6
    );
    assert!(w.combat_conditions().is_empty() && other.combat_conditions().is_empty());
}

/// Long attacks and leaps cannot cross the same wall, bystander, monster
/// or vehicle. An unobstructed pull drags the survivor and restores its grip.
#[test]
fn line_attacks_check_every_occupied_square() {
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
    for (id, cost, kind) in [
        ("hunter", 1, Leap),
        ("grabber", 150, RangedPull),
        ("stretcher", 100, Stretch),
    ] {
        for blocker in ["wall", "monster", "npc", "vehicle", "none"] {
            let mut w = start(
                if blocker == "wall" {
                    "..#......."
                } else {
                    ROOM
                },
                id,
                4,
                true,
            );
            match blocker {
                "monster" => w.spawn_monster(p(2), "still").unwrap(),
                "npc" => {
                    w.enable_community(&npcs).unwrap();
                    w.spawn_npc("guard", p(2)).unwrap();
                }
                "vehicle" => {
                    w.enable_vehicles(&cars, Calendar::default()).unwrap();
                    w.spawn_vehicle("cart", p(3), West, 0).unwrap();
                }
                _ => {}
            }
            w.advance_time(cost).unwrap();
            if blocker == "none" {
                assert_eq!(w.last_special_attack(), Some(kind), "{id}");
                if kind == RangedPull {
                    assert_eq!(w.player(), p(3));
                    assert!(resume(&w, game(id, 4)).grabbed());
                }
            } else {
                assert_eq!(w.last_special_attack(), None, "{id}: {blocker}");
                assert_eq!(w.player(), p(1));
            }
        }
    }
}

/// Compare an unobstructed drag with a wall directly behind the attacker.
/// A separate execution attack cannot trigger before its own grab lands.
#[test]
fn drag_and_grab_require_physical_contact() {
    for (row, x) in [(ROOM, 2), ("...#......", 1)] {
        let mut w = start(row, "dragger", 2, true);
        w.advance_time(100).unwrap();
        assert_eq!(w.player(), p(x));
        assert_eq!(w.monsters()[0].position, p(x + 1));
        assert!(resume(&w, start(row, "dragger", 2, true)).grabbed());
    }
    let mut w = game("executor", 2);
    w.advance_time(100).unwrap();
    assert_eq!(w.last_special_attack(), Some(Grab));
    w.advance_time(100).unwrap();
    assert_eq!(w.last_special_attack(), Some(Execute));
    let hits = &w.combat_report().unwrap().attacks[0].damage;
    assert_eq!(
        hits.iter().map(|u| u.kind).collect::<Vec<_>>(),
        [DamageType::Stab, DamageType::Heat]
    );
}

/// Bile affects player vision only. Its expiry restores normal sight even
/// after a checkpoint. Tasers and a follow-up shriek have distinct effects.
#[test]
fn bile_taser_and_shriek_use_separate_defenses() {
    let mut w = game("bile", 4);
    assert!(w.can_see(p(4)));
    w.advance_time(250).unwrap();
    assert_eq!(w.combat_conditions()[&Blinded], 1200);
    assert!(w.can_see(p(2)) && !w.can_see(p(4)));
    let mut w = resume(&w, game("bile", 4));
    w.enter_zone("safe", Some(empty(ROOM))).unwrap();
    w.advance_time(1200).unwrap();
    assert!(w.can_see(p(4)));
    let mut w = game("officer", 2);
    w.advance_time(200).unwrap();
    assert_eq!(
        w.combat_report().unwrap().attacks[0].damage[0].kind,
        DamageType::Electric
    );
    let mut w = game("stunner", 3);
    w.advance_time(150).unwrap();
    assert_eq!(w.monsters()[0].special_ready_at(ShriekAlert), Some(6150));
    assert_eq!(w.last_special_attack(), Some(ShriekStun));
    assert!((6000..=12000).contains(&w.combat_conditions()[&Dazed]));
}

/// BN ends a haul where a monster grabs, and a drag starts with a grab.
#[test]
fn a_drag_ends_a_haul() {
    // The monster under test arrives after the haul is on.
    let mut w = game("still", 9);
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let kind = data().item_kind("stone").unwrap();
    let stone = w.give_starting_item(kind).unwrap();
    w.apply(crt_core::Action::Drop {
        id: stone,
        count: 1,
        position: p(1),
    });
    assert!(w.toggle_haul().unwrap(), "{:?}", w.haul_check());
    w.spawn_monster(p(2), "dragger").unwrap();
    for _ in 0..40 {
        if w.grabbed() {
            break;
        }
        w.apply(crt_core::Action::Wait);
    }
    assert!(w.grabbed());
    assert!(!w.hauling());
    assert!(w.haul_report().unwrap().stopped);
}
