//! Go through the BN item parser, immutable import and live inventory
//! instead of fabricating a captured actor in the current campaign.
use super::*;

fn original() -> BnSave {
    source(false, |row| {
        let mut cat = row["active_monsters"][1].take();
        cat["tied_item"] = json!({"typeid":"rope_6"});
        cat["battery_item"] = json!({"typeid":"light_battery_cell"});
        row["active_monsters"] = json!([]);
        row["player"]["inv"] = json!([
            {"typeid":"chicken_cage"},
            {"typeid":"chicken_cage","item_vars":{"contained_json":cat.to_string(),"contained_name":"shorthair cat","weight":"4250000"}}
        ]);
    })
}

fn loaded(save: &BnSave) -> World<'static> {
    let mut w = before_carriers(save);
    w.enable_native_cat_carriers().unwrap();
    w.enable_native_caged_animals(save).unwrap();
    w
}

/// No visible littermate exists at import. Only the second cage holds
/// the quest cat. Its body and physical gear add mass but no volume.
#[test]
fn contained_payload_matches_the_physical_inventory_and_mission() {
    let save = original();
    assert!(save.includes_native_cages());
    let normalized: BnSave = serde_json::from_slice(&serde_json::to_vec(&save).unwrap()).unwrap();
    normalized.validate().unwrap();
    let start = loaded(&normalized);
    let mut w = resume(&start, &start);
    assert!(w.monsters().is_empty());
    assert!(!w.quest_ready(1));
    let cage = w.native_cat_cage(7).unwrap();
    assert_eq!(cage, 3);
    assert_eq!(w.caged_cat(2), None);
    assert_eq!(w.caged_cat(3), Some((7, 9)));
    let empty = w.dimensions(w.instance(2).unwrap());
    let full = w.dimensions(w.instance(3).unwrap());
    let gear = ["rock", "bandana"]
        .into_iter()
        .map(|id| w.map.catalog().item_definition(id).unwrap().weight_for(1))
        .sum::<u64>();
    assert_eq!(empty, (250_000, 2500));
    assert_eq!(full, (4_250_000 + gear, 2500));
    let before = w.load();
    w.interact_field_at(0).unwrap();
    let mut w = resume(&start, &w);
    assert_eq!(w.dimensions(w.instance(3).unwrap()), empty);
    assert_eq!(before.weight_mg - w.load().weight_mg, 4_000_000 + gear);
    assert_eq!(before.volume_ml, w.load().volume_ml);
    let cat = &w.monsters()[named(&w)];
    assert_eq!(cat.hp, 9);
    let native = cat.native.as_ref().unwrap();
    assert_eq!(native.items.len(), 4);
    assert_eq!(native.carried_items().len(), 2);
    assert_eq!(native.items[2].id, "rope_6");
    assert_eq!(native.items[3].id, "light_battery_cell");
    assert!(w.quest_ready(1));
    assert_eq!(
        w.interact_npc(1, report()).unwrap().completed.as_deref(),
        Some(CATS)
    );
    let w = resume(&start, &w);
    assert_eq!(w.kills(), 0);
}

/// The cat in the cage is on no map. A conjured shield that it carries gets
/// an id only after the cat is free and dead, and the load check must find
/// its last turn before that. Ids of the import belong to other items.
#[test]
fn a_caged_cat_can_bring_a_conjured_shield() {
    let save = source(false, |row| {
        let mut cat = row["active_monsters"][1].take();
        cat["inv"] = json!([{"typeid":"shield_riot","item_tags":["ETHEREAL_ITEM"],
            "item_vars":{"ethereal":"300"}}]);
        row["active_monsters"] = json!([]);
        row["player"]["inv"] = json!([
            {"typeid":"chicken_cage","item_vars":{"contained_json":cat.to_string()}}
        ]);
    });
    let w = loaded(&save);
    assert!(w.monsters().is_empty());
    let next = w.items.last_id + 1;
    for (id, item, turn, ended) in [
        (next, "shield_riot", 299, false),
        (next, "shield_riot", 300, true),
        (next, "shield_wooden", 300, false),
        (w.items.last_id, "shield_riot", 300, false),
    ] {
        assert_eq!(w.conjuration_ended(id, item, turn), ended, "{id} {item}");
    }
}

/// A changed profile index, duplicate occupant or foreign mission must
/// be rejected when reconstructing a normalized BN checkpoint.
#[test]
fn contained_payload_rechecks_every_profile_slot() {
    let save = original();
    for (field, value) in [
        ("/caged_animals/0/slot", json!(0)),
        ("/caged_animals/0/cat/state/unweighed_attachments", json!(3)),
        ("/caged_animals/0/cat/state/mission/0", json!(98)),
        ("/caged_animals/0/cat/state/mission/1/2", json!(11)),
        (
            "/caged_animals/0/cat/state/evolution/last_updated",
            json!(43201),
        ),
        ("/profile/items/2/id", json!("rock")),
    ] {
        let mut raw = serde_json::to_value(&save).unwrap();
        *raw.pointer_mut(field).unwrap() = value;
        let edited: BnSave = serde_json::from_value(raw).unwrap();
        assert!(edited.validate().is_err(), "{field}");
    }
    let mut raw = serde_json::to_value(&save).unwrap();
    let duplicate = raw["caged_animals"][0].clone();
    raw["caged_animals"].as_array_mut().unwrap().push(duplicate);
    let edited: BnSave = serde_json::from_value(raw).unwrap();
    assert!(edited.validate().is_err());
}

/// Without enough storage, the ordinary outfit path leaves the last
/// carrier on the floor. A carried empty twin must not free its occupant.
#[test]
fn contained_payload_survives_initial_inventory_overflow() {
    let save = source(false, |row| {
        let cat = row["active_monsters"][1].take();
        row["active_monsters"] = json!([]);
        row["player"]["worn"] = json!([]);
        let mut items = vec![json!({"typeid":"chicken_cage"}); 12];
        items.push(json!({"typeid":"chicken_cage","item_vars":{"contained_json":cat.to_string()}}));
        row["player"]["inv"] = json!(items);
    });
    let start = loaded(&save);
    let w = resume(&start, &start);
    let id = w.native_cat_cage(7).unwrap();
    assert!(w.instance(id).unwrap().position.is_some());
    assert_eq!(w.caged_cat(id), Some((7, 9)));
    assert!(w.native_cat_action().is_none());
    assert!(!w.quest_ready(1));
    assert!(w.monsters().is_empty());
}

/// A cached BN display weight can be stale. The animal still turns a
/// wielded 250 g cage into a two-handed item before gear is assigned.
#[test]
fn contained_payload_checks_initial_and_restored_hands() {
    use crate::{Action, Outcome};
    let save = source(false, |row| {
        let cat = row["active_monsters"][1].take();
        row["active_monsters"] = json!([]);
        row["player"]["worn"] = json!([{"typeid":"backpack"},{"typeid":"shield_wooden"}]);
        row["player"]["weapon"] = json!({"typeid":"chicken_cage","item_vars":{"contained_json":cat.to_string(),"weight":"250000"}});
        row["player"]["inv"] = json!([]);
    });
    let start = loaded(&save);
    let mut w = resume(&start, &start);
    let cage = w.native_cat_cage(7).unwrap();
    assert!(w.shield_instance().is_some());
    assert!(w.is_two_handed(cage));
    assert_eq!(w.weapon_instance(), None);
    assert_eq!(w.gear_change(cage), Outcome::HandsBusy);
    w.interact_field_at(0).unwrap();
    assert!(!w.is_two_handed(cage));
    assert!(matches!(
        w.apply(Action::ToggleInstance(cage)),
        Outcome::Wielded(_)
    ));
    let w = resume(&start, &w);
    assert!(w.shield_instance().is_some());
    assert_eq!(w.weapon_instance(), Some(cage));
    assert_eq!(w.caged_cat(cage), None);
}

/// Capture cannot make a one-handed loadout invalid. A second physical
/// cage in the pack can carry the cat without changing the wielded copy.
#[test]
fn contained_payload_skips_only_the_wielded_cage_with_a_shield() {
    for spare in [false, true] {
        let save = source(false, |row| {
            row["player"]["worn"] = json!([{"typeid":"backpack"},{"typeid":"shield_wooden"}]);
            row["player"]["weapon"] = json!({"typeid":"chicken_cage"});
            if !spare {
                row["player"]["inv"] = json!([]);
            }
        });
        let start = loaded(&save);
        let mut w = start.clone();
        let hand = w.weapon_instance().unwrap();
        assert!(w.shield_instance().is_some());
        let at = w.monsters()[named(&w)].position;
        approach(&mut w, at);
        let before = bytes(&w);
        assert_eq!(w.native_cat_action().is_some(), spare);
        if spare {
            w.interact_field_at(0).unwrap();
            let held = w.native_cat_cage(7).unwrap();
            assert_ne!(hand, held);
            assert!(w.is_two_handed(held));
            assert_eq!(w.caged_cat(held), Some((7, 9)));
        } else {
            assert!(w.interact_field_at(0).is_err());
            assert_eq!(bytes(&w), before);
        }
        let w = resume(&start, &w);
        assert_eq!(w.weapon_instance(), Some(hand));
        assert!(!w.is_two_handed(hand));
        assert!(w.shield_instance().is_some());
    }
}

/// Use the only empty cage as a component. Retrying by item type or
/// handing in another cage must leave the captive and its gear intact.
#[test]
fn contained_payload_excludes_occupied_cages_from_consumption() {
    use crate::crafting::{Component, RecipeCatalog, Requirements};
    let start = loaded(&original());
    let mut w = start.clone();
    let kind = w.instance(3).unwrap().kind;
    let mut by_type = start.clone();
    assert!(by_type.consume(kind));
    assert!(by_type.instance(2).is_none());
    assert_eq!(resume(&start, &by_type).caged_cat(3), Some((7, 9)));
    let requirements = Requirements {
        components: vec![vec![Component {
            id: "chicken_cage".into(),
            count: 1,
            recoverable: true,
        }]],
        ..Default::default()
    };
    let recipes = RecipeCatalog::default();
    let usage = w.consume_requirements(&recipes, &requirements, 1).unwrap();
    assert_eq!(usage.components[0].id, 2);
    let mut w = resume(&start, &w);
    assert!(!w.consume(kind));
    assert!(w.consume_requirements(&recipes, &requirements, 1).is_err());
    assert!(w.hand_in("chicken_cage", 1).is_err());
    assert!(!w.can_hand_in_object("chicken_cage"));
    let w = resume(&start, &w);
    assert_eq!(w.native_cat_cage(7), Some(3));
    assert_eq!(w.count(kind), 1);
    assert_eq!(w.caged_cat(3), Some((7, 9)));
}

/// Break the full cage on the initial turn. The release is part of the
/// blow and must restore as exactly one injured cat, never a free kill.
#[test]
fn contained_payload_spills_once_on_the_breaking_blow() {
    use crate::{Action, Outcome};
    let start = loaded(&original());
    let mut w = start.clone();
    let id = w.native_cat_cage(7).unwrap();
    assert!(matches!(
        w.apply(Action::ToggleInstance(id)),
        Outcome::Wielded(_)
    ));
    let limit = w.weapon_condition(id).unwrap().max_damage;
    for _ in 0..limit {
        assert_eq!(w.damage_weapon(id), Some(false));
    }
    let mut w = resume(&start, &w);
    let mut blocked = w.clone();
    while let Some(p) = blocked.near_free(blocked.player, 1) {
        blocked
            .spawn_native_monster(p, "mon_zombie", false)
            .unwrap();
    }
    let pristine = bytes(&blocked);
    assert_eq!(blocked.damage_weapon(id), None);
    assert_eq!(bytes(&blocked), pristine);
    assert_eq!(blocked.caged_cat(id), Some((7, 9)));
    let when = w.elapsed_moves();
    assert_eq!(w.damage_weapon(id), Some(true));
    assert_eq!(w.elapsed_moves(), when);
    assert!(w.instance(id).is_none());
    assert!(w.instance(2).is_some());
    assert!(w.weapon_instance().is_none());
    assert_eq!(w.damage_weapon(id), None);
    let w = resume(&start, &w);
    assert_eq!(w.monsters().len(), 1);
    let cat = &w.monsters()[named(&w)];
    assert_eq!(cat.hp, 9);
    assert_eq!(cat.native.as_ref().unwrap().items.len(), 4);
    assert_eq!(w.kills(), 0);
    assert!(w.quest_ready(1));
    assert_eq!(w.native_cat_cage(7), None);
}
