//! Reduced saves use the species, health and move counters from BN's
//! native field and direct spore contacts. All reloads start from the
//! original forms, including the creatures that died during conversion.
use super::*;
use crt_core::{
    FieldKind::{FungalHaze, FungicidalGas},
    MonsterAttitude, SpecialAttack,
};

fn pos(x: u16) -> Point {
    Point { x, y: 62 }
}

fn source(traits: &[&str], monsters: Value, fields: Value) -> BnSave {
    let files = Files::new();
    let mut row = map();
    row[0]["fields"] = fields;
    files.map(&row);
    files.write(
        "test.sav",
        json!({"turn":43200,"player":{
        "id":1,"name":"Patient","abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
        "stamina":8000,"traits":traits,"active_missions":[7]
    },"active_monsters":monsters}),
    );
    files.load().unwrap()
}

fn game(save: &BnSave, modern: bool) -> World<'static> {
    let mut w = tactical(save);
    w.enable_environment(save.calendar(), 29).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    if modern {
        w.enable_fungal_monsters().unwrap();
    }
    w
}

fn resume(save: &BnSave, w: &World) -> World<'static> {
    let encoded = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    let mut replay = game(save, true);
    replay
        .restore_snapshot(
            &serde_json::from_slice(&encoded).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(
        serde_json::to_vec(&replay.snapshot().unwrap()).unwrap(),
        encoded
    );
    replay
}

/// The same haze converts a breathing ant while a zombie needs direct
/// contact. Compare both sides of the 100-move boundary with a reload.
#[test]
fn fungus_haze_and_direct_contact_reset_the_right_monster() {
    let save = source(
        &[],
        json!([
            {"typeid":"mon_zombie","pos_abs":[-10,-10,0],"hp":37,"speed":70,"moves":67,
             "special_attacks":{"GRAB":{"cooldown":0,"enabled":false}}},
            {"typeid":"mon_ant","pos_abs":[-9,-10,0],"hp":17,"speed":100,"moves":0}
        ]),
        json!([
            2,
            2,
            ["fd_fungal_haze", 1, 0],
            3,
            2,
            ["fd_fungal_haze", 1, 0]
        ]),
    );
    assert!(!save.has_fungicidal_gas());
    let mut old = game(&save, false);
    old.advance_time(100).unwrap();
    assert_eq!(old.monsters()[1].kind.id(), "mon_ant");
    assert_eq!(old.make_fungus(pos(62)), None);
    assert!(old.add_field(pos(62), FungicidalGas, 1).is_err());
    let mut w = game(&save, true);
    w.advance_time(99).unwrap();
    assert_eq!(w.monsters()[1].position, pos(63));
    assert_eq!(w.monsters()[1].kind.id(), "mon_ant");
    let mut w = resume(&save, &w);
    w.advance_time(1).unwrap();
    let ant = &w.monsters()[1];
    assert_eq!(
        (ant.kind.id(), ant.hp, ant.native_speed()),
        ("mon_ant_fungus", 17, Some(60))
    );
    assert_eq!(w.monsters()[0].kind.id(), "mon_zombie");
    let z = w.monsters()[0].position;
    assert_eq!(w.make_fungus(z), Some(true));
    let monster = &w.monsters()[0];
    assert_eq!(
        (monster.kind.id(), monster.hp, monster.native_speed()),
        ("mon_zombie_fungus", 27, Some(45))
    );
    assert!(!monster.special_disabled(SpecialAttack::Grab));
    let after = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert_eq!(after["zones"][0]["monsters"][0]["credit"], 0);
    assert_eq!(w.make_fungus(z), Some(true));
    assert_eq!(serde_json::to_value(w.snapshot().unwrap()).unwrap(), after);
    let mut w = resume(&save, &w);
    assert!(old
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert!(w
        .restore_snapshot(&old.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    for (field, value) in [
        ("at", json!(101)),
        ("stage", json!(1)),
        ("target", json!("mon_dog")),
    ] {
        let mut forged = after.clone();
        forged["lifecycle"]["zones"]["valley"]["changed"]["0"]["fungus"][field] = value;
        if let Ok(snapshot) = serde_json::from_value(forged) {
            assert!(game(&save, true)
                .restore_snapshot(&snapshot, |_| unreachable!())
                .is_err());
        }
    }
}

/// Direct spores break ordinary pet allegiance. Both Mycus traits keep
/// a pet friendly. The new type must reuse the native slot on reload.
#[test]
fn fungus_keeps_only_mycus_pet_allegiance() {
    for traits in [&[][..], &["THRESH_MYCUS"], &["MYCUS_FRIEND"]] {
        let save = source(
            traits,
            json!([
                {"typeid":"mon_dog","pos_abs":[-10,-10,0],"hp":17,"friendly":-1,"moves":150},
                {"typeid":"mon_cat","pos_abs":[-9,-10,0],"hp":12,"friendly":-1,"moves":150}
            ]),
            json!([]),
        );
        let mut w = game(&save, true);
        for x in [62, 63] {
            assert!(w.fungalize_monster(pos(x)));
        }
        let w = resume(&save, &w);
        for (m, (id, hp, speed)) in w
            .monsters()
            .iter()
            .zip([("mon_fungal_dog", 28, 120), ("mon_fungal_cat", 15, 130)])
        {
            assert_eq!((m.kind.id(), m.hp, m.native_speed()), (id, hp, Some(speed)));
            assert_eq!(
                m.attitude(w.player()) == MonsterAttitude::Friend,
                !traits.is_empty()
            );
        }
    }
}

/// A hallucination, a master and a machine are immune. A vulnerable jabberwock is hurt and stunned only by spores.
#[test]
fn fungus_distinguishes_immunity_failure_and_fungicide() {
    let save = source(
        &[],
        json!([
            {"typeid":"mon_zombie_master","pos_abs":[-10,-10,0],"hp":200},
            {"typeid":"mon_manhack","pos_abs":[-9,-10,0],"hp":10},
            {"typeid":"mon_jabberwock","pos_abs":[-8,-10,0],"hp":400},
            {"typeid":"mon_zombie_scientist","pos_abs":[-7,-10,0],"hp":80,"hallucination":true}
        ]),
        json!([]),
    );
    let mut w = game(&save, true);
    assert_eq!(w.monsters().len(), 4);
    assert!(w.monsters()[3].is_hallucination());
    let before = w.monsters().to_vec();
    assert!(w.fungalize_monster(pos(62)));
    assert!(w.fungicide_monster(pos(63)));
    assert_eq!(w.make_fungus(pos(64)), Some(false));
    assert!(w.fungalize_monster(pos(65)));
    assert_eq!(w.monsters(), before);
    assert!(w.fungalize_monster(pos(64)));
    let m = &w.monsters()[2];
    assert!((350..=375).contains(&m.hp));
    assert!([100, 200, 300].contains(&m.stunned_until()));
    let mut w = resume(&save, &w);
    assert!(w.fungicide_monster(pos(64)));
    assert_eq!(w.kills(), 1);
    assert_eq!(resume(&save, &w).monsters().len(), 3);
}

/// A zero HP result follows the normal death path. Check the fungal
/// corpse and the original physical cargo after restoring the empty slot.
#[test]
fn fungus_truncated_hp_preserves_death_inventory_once() {
    let save = source(
        &[],
        json!([
            {"typeid":"mon_zombie","pos_abs":[-10,-10,0],"hp":1,"inv":[{"typeid":"bat"}],"no_extra_death_drops":true}
        ]),
        json!([]),
    );
    let mut w = game(&save, true);
    assert_eq!(w.make_fungus(pos(62)), Some(true));
    let w = resume(&save, &w);
    assert_eq!((w.kills(), w.monsters().len()), (1, 0));
    assert_eq!(w.corpses().next().unwrap().monster, "mon_zombie_fungus");
    assert_eq!(
        w.instances()
            .filter(|item| item.position == Some(pos(62)) && w.item_id(item.kind) == "bat")
            .count(),
        1
    );
}

/// Legacy id 49 and the named fungicidal gas must reach the same field
/// table. Compare a non-breathing fungus, a machine and a failed haze.
/// All three are stunned, or the hostile neighbours would fight.
#[test]
fn fungus_field_ids_damage_only_their_targets() {
    let save = source(
        &[],
        json!([
            {"typeid":"mon_ant_fungus","pos_abs":[-10,-10,0],"hp":17,
                "effects":{"stunned":{"12":{"bp":"num_bp","eff_type":"stunned","duration":3,"intensity":1}}}},
            {"typeid":"mon_manhack","pos_abs":[-9,-10,0],"hp":10,
                "effects":{"stunned":{"12":{"bp":"num_bp","eff_type":"stunned","duration":3,"intensity":1}}}},
            {"typeid":"mon_jabberwock","pos_abs":[-8,-10,0],"hp":400,
                "effects":{"stunned":{"12":{"bp":"num_bp","eff_type":"stunned","duration":3,"intensity":1}}}}
        ]),
        json!([
            2,
            2,
            [49, 2, 0],
            3,
            2,
            ["fd_fungicidal_gas", 2, 0],
            4,
            2,
            ["fd_fungal_haze", 2, 0]
        ]),
    );
    assert!(save.has_fungicidal_gas());
    let mut w = game(&save, true);
    assert_eq!(w.field_at(pos(62), FungicidalGas), 2);
    assert_eq!(w.field_at(pos(63), FungicidalGas), 2);
    assert_eq!(w.field_at(pos(64), FungalHaze), 2);
    w.advance_time(100).unwrap();
    let w = resume(&save, &w);
    assert!((3..=13).contains(&w.monsters()[0].hp));
    assert_eq!(w.monsters()[1].hp, 10);
    assert!((380..=400).contains(&w.monsters()[2].hp));
    assert_eq!(w.monsters()[2].stunned_until(), 300);
}
