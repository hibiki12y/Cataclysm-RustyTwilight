//! Reuse the active BN litter fixture with a physical carrier, a local
//! lookalike, imported equipment and one identifiable injured cat.
use super::*;
use crate::SpecialAttack;

mod capture;
mod contained;

fn game(far: bool) -> World<'static> {
    let save = source(far, |_| {});
    let mut w = before_carriers(&save);
    w.enable_native_cat_carriers().unwrap();
    w
}

fn source(far: bool, edit: impl FnOnce(&mut serde_json::Value)) -> BnSave {
    rescue_save(CATS, far, NONE, |player| {
        player["player"]["worn"] = json!([{"typeid":"backpack"}]);
        player["player"]["inv"] = json!([{"typeid":"chicken_cage"}]);
        let target = &mut player["active_monsters"][1];
        target["unique_name"] = json!("Hazel");
        target["hp"] = json!(9);
        target["speed"] = json!(37);
        target["inv"] = json!([{"typeid":"rock"}]);
        target["armor_item"] = json!({"typeid":"bandana"});
        target["special_attacks"] = json!({"scratch":{"cooldown":8,"enabled":true}});
        edit(player);
    })
}

fn before_carriers(save: &BnSave) -> World<'static> {
    let d = &data().data;
    let mut w = save.build_nearby(d).unwrap();
    w.enable_lifecycle(42).unwrap();
    w.import_bn_save(save).unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_vehicles(d.vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    save.populate_nearby(&mut w).unwrap();
    rules(&mut w, Some(save), 42);
    w.enable_mission_claims().unwrap();
    w.enable_native_tracker(None).unwrap();
    w.enable_native_horde(None, 42).unwrap();
    w.enable_native_packs(Default::default(), 42).unwrap();
    w.enable_native_city_jobs(Default::default(), None, 42)
        .unwrap();
    w.enable_native_rescue_dogs().unwrap();
    w
}

fn named(w: &World<'_>) -> usize {
    w.monsters()
        .iter()
        .position(|m| w.mission_monster_name(m) == Some("Hazel"))
        .unwrap()
}

fn visit(w: &mut World<'_>) -> String {
    let zone = w
        .zones
        .parked
        .iter()
        .find(|(_, z)| z.monsters.len() == 3)
        .unwrap()
        .0
        .clone();
    w.enter_zone(&zone, None).unwrap();
    let at = w.monsters()[named(w)].position;
    approach(w, at);
    assert_eq!(w.native_cat_action(), Some((7, at, false)));
    zone
}

/// Travel with an injured, equipped BN cat and reload at each step. Its
/// original slot, injury, scratch timer and inventory must survive release.
#[test]
fn native_carrier_keeps_an_imported_cat_and_its_attack_clock() {
    let start = game(true);
    let mut w = start.clone();
    let decoy = w.monsters()[0].position;
    approach(&mut w, decoy);
    assert_eq!(w.native_cat_action(), None);
    let zone = visit(&mut w);
    let i = named(&w);
    w.zombies[i].hp -= 2;
    let cat = w.monsters()[i].clone();
    assert_eq!(cat.native.as_ref().unwrap().items.len(), 2);
    assert_eq!(cat.special_ready_at(SpecialAttack::Scratch), Some(800));
    let slot = cat.spawn_index;
    w.interact_field_at(0).unwrap();
    let mut w = resume(&start, &w);
    assert_eq!(w.monsters().len(), 2);
    assert_eq!(w.kills, 0);
    assert!(w.native_animal_target(7).is_none());
    let cage = w.native_cat_cage(7).unwrap();
    assert_eq!(w.item_id(w.instance(cage).unwrap().kind), "chicken_cage");
    w.enter_zone("valley", None).unwrap();
    let mut w = resume(&start, &w);
    assert!(!w.quest_ready(1));
    assert!(matches!(w.native_cat_action(), Some((7, _, true))));
    w.interact_field_at(0).unwrap();
    let mut w = resume(&start, &w);
    assert_eq!(w.native_cat_cage(7), None);
    let released = &w.monsters()[named(&w)];
    assert_eq!(w.monster_origin(released), (zone.as_str(), slot));
    assert_eq!(released.hp, 7);
    assert_eq!(released.stats, cat.stats);
    assert_eq!(released.native, cat.native);
    assert_eq!(released.loot, cat.loot);
    assert_eq!(released.held, cat.held);
    assert_eq!(released.special_ready_at(SpecialAttack::Scratch), Some(800));
    assert!(w.quest_ready(1));
    let giver = w.npc(1).unwrap().position;
    approach(&mut w, giver);
    let reward = w.interact_npc(1, report()).unwrap();
    assert_eq!(reward.completed.as_deref(), Some(CATS));
    assert_eq!(
        w.item_id(w.instance(reward.received[0]).unwrap().kind),
        "isherwood_herbal_remedies"
    );
    let mut w = resume(&start, &w);
    assert!(w.native_cat_action().is_none());
    assert!(w.interact_npc(1, report()).is_err());
}

/// A release on the first map needs no visitor slot. A forged slot, extra
/// original or invalid timer cannot turn a held cat into another creature.
#[test]
fn native_carrier_first_turn_and_forged_sources() {
    let start = game(false);
    let mut w = start.clone();
    let i = named(&w);
    let cat = w.monsters()[i].clone();
    approach(&mut w, cat.position);
    assert_eq!(w.elapsed_moves(), 0);
    w.interact_field_at(0).unwrap();
    let mut w = resume(&start, &w);
    assert_eq!(w.monsters().len(), 3);
    for (key, value) in [
        ("origin", json!([2403, 2403, 0])),
        ("slot", json!(cat.spawn_index + 1)),
        ("hp", json!(10)),
        ("timers/ready/scratch", json!(0)),
        ("timers/ready/scratch", json!(u64::MAX)),
        ("cage", json!(0)),
    ] {
        refuses(&start, &w, &format!("/cat_trips/7/{key}"), value);
    }
    let mut duplicate = w.clone();
    duplicate.zombies.insert(i, cat.clone());
    let mut copy = start.clone();
    assert!(copy
        .restore_snapshot(&duplicate.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(bytes(&copy), bytes(&start));
    w.interact_field_at(0).unwrap();
    let w = resume(&start, &w);
    assert_eq!(w.monsters()[named(&w)].spawn_index, cat.spawn_index);
    assert_eq!(w.monsters().len(), 4);
    assert!(w.native_cat_action().is_none());
}

/// A death before capture or after migration must fail the original quest.
/// A surviving captive can still be freed after another littermate dies.
#[test]
fn native_carrier_accounts_for_each_death_once() {
    let start = game(true);
    let mut w = start.clone();
    visit(&mut w);
    w.apply(Action::Wait);
    let mut lost = w.clone();
    assert!(lost.kill_monster(named(&lost)));
    let lost = resume(&start, &lost);
    assert!(lost.native_cat_action().is_none());
    assert_eq!(
        lost.npc(1).unwrap().quest.as_ref().unwrap().status,
        QuestStatus::Failed
    );
    w.interact_field_at(0).unwrap();
    let mut litter = w.clone();
    assert!(litter.kill_monster(0));
    let mut litter = resume(&start, &litter);
    litter.enter_zone("valley", None).unwrap();
    litter.interact_field_at(0).unwrap();
    let litter = resume(&start, &litter);
    assert_eq!(litter.monsters()[named(&litter)].hp, 9);
    assert_eq!(
        litter.npc(1).unwrap().quest.as_ref().unwrap().status,
        QuestStatus::Failed
    );
    w.enter_zone("valley", None).unwrap();
    w.interact_field_at(0).unwrap();
    let mut w = resume(&start, &w);
    let death = w.monsters()[named(&w)].position;
    assert!(w.kill_monster(named(&w)));
    let mut w = resume(&start, &w);
    assert_eq!(w.kills, 1);
    for expected in ["rock", "bandana"] {
        assert_eq!(
            w.instances()
                .filter(|it| it.position == Some(death) && w.item_id(it.kind) == expected)
                .count(),
            1
        );
    }
    refuses(&start, &w, "/native_actions/7/0/when", json!(0));
    assert_eq!(
        w.npc(1).unwrap().quest.as_ref().unwrap().status,
        QuestStatus::Failed
    );
    assert!(w.interact_npc(1, report()).is_err());
}

mod payload;
