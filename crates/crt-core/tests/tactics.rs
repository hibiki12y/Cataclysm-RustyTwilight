//! Combat, timers and pursuit with opt-in BN monster attacks.

use crt_core::{
    Action, Calendar, Catalog,
    Direction::West,
    MapSpec, Outcome, Point,
    SpecialAttack::{Bite, Grab, Scratch, Shriek},
    Survivor, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}
fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(||Catalog::from_json(&json!([
        {"type":"terrain","id":"ground","name":"ground","move_cost":2,"symbol":".","flags":["TRANSPARENT","FLAT"]},
        {"type":"terrain","id":"door","name":"door","move_cost":0,"symbol":"+","bash":{"str_min":6,"str_max":6,"ter_set":"ground","items":[{"item":"wood","count":1}]}},
        {"type":"GENERIC","id":"wood","weight":"1 g","volume":"5 ml"},
        {"type":"MONSTER","abstract":"walker","hp":60,"speed":100,"vision_day":10,"vision_night":10,"aggression":100,"morale":100,"melee_skill":30,"melee_dice":2,"melee_dice_sides":2,"flags":["SEES","HEARS","BASHES","GROUP_BASH"]},
        {"type":"MONSTER","id":"grabber","copy-from":"walker","special_attacks":[["GRAB",7],{"type":"bite","cooldown":5}],"grab_strength":0},
        {"type":"MONSTER","id":"scratcher","copy-from":"grabber","delete":{"special_attacks":["GRAB","bite"]},"extend":{"special_attacks":[["scratch",20]]}},
        {"type":"MONSTER","id":"screamer","copy-from":"walker","special_attacks":[["SHRIEK",7]]},
        {"type":"MONSTER","id":"basher","copy-from":"walker"},
        {"type":"MONSTER","id":"other","copy-from":"walker"},
        {"type":"MONSTER","id":"ally","copy-from":"walker","default_faction":"pack"},
        {"type":"MONSTER","id":"blind","copy-from":"ally","flags":["GROUP_BASH"]}
    ]).to_string()).unwrap())
}
fn setup(row: &str, enemies: &[(u16, &str)]) -> World<'static> {
    let data = data();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":[row],"fill_ter":"ground","terrain":{"+":"door"}}))
            .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), p(1)).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_monster_tactics().unwrap();
    for &(x, id) in enemies {
        w.spawn_monster(p(x), id).unwrap();
    }
    w
}
fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// Read mixed object and pair syntax and the inherited bash strength from a
/// real classic zombie. Ensure both custom deletes and additions are applied.
#[test]
fn real_bn_attacks_and_overrides() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let d = Catalog::load_for_mission(&root).unwrap();
    let zombie = d.monster_definition("mon_zombie").unwrap();
    let moves = &zombie.tactics.attacks;
    assert_eq!(
        (
            moves[&Grab].cooldown,
            moves[&Bite].cooldown,
            moves[&Scratch].cooldown
        ),
        (7, 5, 20)
    );
    assert_eq!(
        zombie.bashing_strength(),
        u16::from(zombie.melee_dice) * u16::from(zombie.melee_dice_sides)
    );
    let edited = &data().monster_definition("scratcher").unwrap().tactics;
    assert_eq!(edited.attacks.len(), 1);
    assert_eq!(edited.attacks[&Scratch].cost, 150);
}

/// Compare BN's default zombie grip to an explicit zero and a stronger
/// species so that omissions cannot silently make all grabs harder to break.
#[test]
fn grab_strength_preserves_default_and_explicit_values() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let bn = Catalog::load_for_mission(&root).unwrap();
    assert_eq!(
        bn.monster_definition("mon_zombie").unwrap().grab_strength(),
        1
    );
    assert_eq!(
        bn.monster_definition("mon_zombie_brute")
            .unwrap()
            .grab_strength(),
        2
    );
    assert_eq!(
        data()
            .monster_definition("grabber")
            .unwrap()
            .grab_strength(),
        0
    );
}

/// A grab stops walking and boundary crossings. Resuming the save and
/// breaking free uses the same rolls, and an unblocked bite marks a wound.
#[test]
fn a_grab_and_bite_survive_an_atomic_resume() {
    let start = || setup(".....", &[(2, "grabber")]);
    let mut w = start();
    w.apply(Action::Wait);
    assert_eq!(w.last_special_attack(), Some(Grab));
    assert!(w.grabbed());
    assert_eq!(w.monsters()[0].special_ready_at(Grab), Some(800));
    assert_eq!(w.apply(Action::Step(West)), Outcome::Blocked);
    assert_eq!(w.elapsed_moves(), 100);
    assert!(w.enter_zone("barn", Some(setup(".....", &[]))).is_err());
    let mut other = start();
    other
        .restore_snapshot(
            &serde_json::from_value(save(&w)).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    for x in [&mut w, &mut other] {
        assert!(x.break_grab().unwrap());
        assert_eq!(x.last_special_attack(), Some(Bite));
        assert!(x.injuries().unwrap().parts().any(|(_, h)| h.bitten));
        assert_eq!(x.apply(Action::Step(West)), Outcome::Moved);
    }
    assert_eq!(save(&w), save(&other));
}

/// A 150-move attack waits for credit, then waits for the BN cooldown
/// before a second scratch, without freezing the attacker's ordinary melee.
#[test]
fn scratch_spends_credit_and_starts_a_clock() {
    let mut w = setup("....", &[(2, "scratcher")]);
    w.advance_time(149).unwrap();
    assert_eq!(w.last_special_attack(), None);
    w.advance_time(1).unwrap();
    assert_eq!(w.last_special_attack(), Some(Scratch));
    assert_eq!(w.damage_taken(), 8);
    assert_eq!(w.monsters()[0].special_ready_at(Scratch), Some(2150));
    w.advance_time(100).unwrap();
    assert_eq!(w.last_special_attack(), None);
    assert!(w.damage_taken() <= 4);
}

/// A shriek must enter the ordinary sound field even though the monster
/// has not reached melee range, and it spends its own movement credit.
#[test]
fn a_shriek_attracts_attention_before_melee() {
    let mut w = setup("......", &[(4, "screamer")]);
    w.advance_time(240).unwrap();
    assert_eq!(w.last_special_attack(), Some(Shriek));
    assert_eq!(w.sound_at(p(4)), 120);
    assert_eq!(w.monsters()[0].position, p(4));
}

/// A blocked group hears a call behind a door. The second monster contributes
/// half its strength. An unrelated faction or a gap gives no such assistance.
#[test]
fn pack_bashing_uses_a_connected_column_and_leaves_debris() {
    for (helper, breaks) in [
        ((4, "basher"), true),
        ((5, "basher"), false),
        ((4, "other"), false),
    ] {
        let start = || setup("..+....", &[(3, "basher"), helper]);
        let mut w = start();
        w.emit_sound(p(1), 120).unwrap();
        w.advance_time(100).unwrap();
        assert_eq!(w.map().at(p(2)).unwrap().move_cost().is_some(), breaks);
        assert_eq!(w.items_at(p(2)).len(), usize::from(breaks));
        let mut copy = start();
        copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(save(&copy), save(&w));
    }
}

/// A blind follower needs a living ally that can actually perceive a threat.
/// Creature memory alone cannot keep refreshing the whole group's target.
#[test]
fn a_pack_shares_firsthand_targets() {
    let mut lone = setup(".......", &[(5, "blind")]);
    let mut pack = setup(".......", &[(3, "ally"), (5, "blind")]);
    lone.advance_time(100).unwrap();
    pack.advance_time(100).unwrap();
    assert_eq!(lone.monsters()[0].position, p(5));
    assert_eq!(pack.monsters()[1].position, p(4));
}

/// Cooldowns cannot be made arbitrarily long by editing a save. A failed
/// restore leaves the candidate's original actors and inventory in place.
#[test]
fn forged_timers_are_rejected() {
    let start = || setup("....", &[(2, "grabber")]);
    let mut played = start();
    played.apply(Action::Wait);
    let mut state = save(&played);
    state["zones"][0]["monsters"][0]["timers"]["ready"]["grab"] = json!(900);
    let mut fresh = start();
    let before = save(&fresh);
    assert!(fresh
        .restore_snapshot(&serde_json::from_value(state).unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(save(&fresh), before);
}

/// A sighted pack member and a blind one can share a target across an
/// open frame, but a working opaque panel must interrupt the signal.
#[test]
fn an_opaque_vehicle_breaks_pack_sight() {
    use crt_core::vehicles::VehicleCatalog;
    for opaque in [false, true] {
        let flags = if opaque { vec!["OPAQUE"] } else { vec![] };
        let cars = VehicleCatalog::from_json(
            &json!([
                {"type":"vehicle_part","id":"panel","item":"frame","durability":40,"flags":flags},
                {"type":"vehicle","id":"cart","parts":[{"x":0,"y":0,"part":"panel"}]}
            ])
            .to_string(),
        )
        .unwrap();
        let mut w = setup("........", &[(3, "ally"), (6, "blind")]);
        w.enable_vehicles(&cars, Calendar::default()).unwrap();
        w.spawn_vehicle("cart", p(4), West, 0).unwrap();
        w.advance_time(100).unwrap();
        assert_eq!(w.monsters()[1].position, p(if opaque { 6 } else { 5 }));
    }
}

/// BN's mattack::grab ends a haul, so the pile stays where it lies.
#[test]
fn a_grab_ends_a_haul() {
    let mut w = setup(".....", &[]);
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let wood = w.map().catalog().item_kind("wood").unwrap();
    let id = w.give_starting_item(wood).unwrap();
    w.apply(Action::Drop {
        id,
        count: 1,
        position: p(1),
    });
    assert!(w.toggle_haul().unwrap(), "{:?}", w.haul_check());
    w.spawn_monster(p(2), "grabber").unwrap();
    for _ in 0..40 {
        if w.grabbed() {
            break;
        }
        w.apply(Action::Wait);
    }
    assert!(w.grabbed());
    assert!(!w.hauling());
}
