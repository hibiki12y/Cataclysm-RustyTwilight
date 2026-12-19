//! Check BN's layer and dressing order through live equipment and saves.
use crt_core::{
    Action, BnSave, BodyPart, Catalog, MapSpec, Outcome, Point, Side, Survivor, WeaponWear, World,
};
use serde_json::json;
use std::{path::Path, sync::OnceLock};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn game(import: Option<&BnSave>) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
    if let Some(save) = import {
        w.prepare_shields().unwrap();
        w.import_bn_save(save).unwrap();
    } else {
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
    }
    w.seed_combat(42);
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_weapon_attacks().unwrap();
    w.enable_martial_arts(0, &[]).unwrap();
    w.enable_martial_techniques().unwrap();
    w.enable_martial_selection().unwrap();
    w.enable_equipment_blocks().unwrap();
    w.set_weapon_wear(WeaponWear::Always);
    w
}

fn wear(w: &mut World<'_>, id: u64) {
    let kind = w.instance(id).unwrap().kind;
    assert_eq!(w.apply(Action::ToggleInstance(id)), Outcome::Worn(kind));
}

fn check(w: &World<'_>, start: &World<'_>, order: &[u64], blocker: u64) {
    assert_eq!(w.worn_armor_ids().collect::<Vec<_>>(), order);
    assert_eq!(w.blocking_instance(), Some(blocker));
    let mut copy = start.clone();
    let bytes = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    copy.restore_snapshot(&serde_json::from_slice(&bytes).unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(copy.blocking_instance(), Some(blocker));
    assert_eq!(
        serde_json::to_vec(&copy.snapshot().unwrap()).unwrap(),
        bytes
    );
}

/// Rewear and replace protection on the same layer. The last piece wins even
/// if it is weaker or has a lower physical id. Gloves remain in their old slot.
#[test]
fn same_layer_tracks_dressing_order_through_swaps_and_drops() {
    let start = game(None);
    let mut w = start.clone();
    let [guard, riot, gloves, paper, wood, chitin, metal] = [
        "2byarm_guard",
        "shield_riot",
        "gloves_leather",
        "armguard_paper",
        "shield_wooden",
        "armguard_chitin",
        "armguard_metal",
    ]
    .map(|name| {
        w.give_starting_item(data().item_kind(name).unwrap())
            .unwrap()
    });
    wear(&mut w, riot);
    wear(&mut w, guard);
    wear(&mut w, gloves);
    check(&w, &start, &[gloves, riot, guard], guard);
    assert_eq!(w.projectile_block_chance(BodyPart::Torso), 52);
    assert_eq!(
        w.apply(Action::SetShieldSide(riot, Side::Right)),
        Outcome::ShieldSide(Side::Right)
    );
    assert_eq!(w.arm_encumbrance(Side::Left), 25);
    assert_eq!(w.arm_encumbrance(Side::Right), 35);
    wear(&mut w, paper);
    check(&w, &start, &[gloves, riot, paper], paper);
    assert_eq!(w.projectile_block_chance(BodyPart::Torso), 0);
    wear(&mut w, wood);
    check(&w, &start, &[paper, gloves, wood], wood);
    assert!(matches!(
        w.apply(Action::ToggleInstance(paper)),
        Outcome::Removed(_)
    ));
    wear(&mut w, paper);
    check(&w, &start, &[gloves, wood, paper], paper);
    for id in [metal, chitin] {
        wear(&mut w, id);
    }
    check(&w, &start, &[metal, chitin, gloves, wood, paper], paper);
    for id in [paper, wood] {
        let kind = w.instance(id).unwrap().kind;
        assert_eq!(
            w.apply(Action::Drop {
                id,
                count: 1,
                position: Point { x: 0, y: 0 }
            }),
            Outcome::Dropped(kind)
        );
        if id == paper {
            check(&w, &start, &[metal, chitin, gloves, wood], wood);
        }
    }
    check(&w, &start, &[metal, chitin, gloves], metal);
}

/// BN worn order carries the tie. Break the outer piece in a real zombie
/// attack and check that the surviving armor, side and last hit all reload.
#[test]
fn imported_guard_and_shield_fall_back_to_each_other_after_breaking() {
    for shield_first in [true, false] {
        let mut worn = [
            json!({"typeid":"shield_riot","item_vars":{"lateral":"2"}}),
            json!({"typeid":"2byarm_guard","item_vars":{"lateral":"1"}}),
        ];
        if !shield_first {
            worn.reverse();
        }
        worn[0]["damaged"] = json!(1000);
        worn[1]["damaged"] = json!(4000);
        let raw = json!({"turn":90062,"player":{"name":"Guard","str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":7654,"worn":worn}});
        let save = BnSave::parse(&format!("# version 30\n{raw}"), data()).unwrap();
        let mut start = game(Some(&save));
        start
            .spawn_monster(Point { x: 0, y: 0 }, "mon_zombie")
            .unwrap();
        let mut w = start.clone();
        let [inner, outer]: [u64; 2] = w.worn_armor_ids().collect::<Vec<_>>().try_into().unwrap();
        assert_eq!(w.shield_side(), Some(Side::Right));
        assert_eq!(
            w.shield_instance(),
            Some(if shield_first { inner } else { outer })
        );
        assert_eq!(w.armor_damage(inner), Some(1));
        assert_eq!(w.armor_damage(outer), Some(4));
        check(&w, &start, &[inner, outer], outer);
        for _ in 0..40 {
            w.apply(Action::Wait);
            if w.instance(outer).is_none() {
                break;
            }
        }
        assert!(w.instance(outer).is_none());
        let log = w.combat_report().unwrap();
        assert!(log
            .armor_damage
            .iter()
            .any(|d| d.id == outer && d.destroyed));
        assert!(log
            .attacks
            .iter()
            .any(|a| a.block.as_ref().is_some_and(|b| b.id == outer)));
        check(&w, &start, &[inner], inner);
        assert_eq!(w.shield_side(), shield_first.then_some(Side::Right));
    }
}
