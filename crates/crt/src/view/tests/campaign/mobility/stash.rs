//! Select and split real imported items. A save in the middle of a number
//! must behave the same way as entering it without leaving the menu.
use super::leash::{pen_with, reload};
use super::*;
use crate::{checkpoint, mission::CampaignRules};
use crt_core::{Direction, PetStashChoice};
use serde_json::json;

fn loaded(name: &str, rules: CampaignRules, contents: usize) -> Session<'static> {
    pen_with(
        name,
        Start {
            campaign_rules: rules,
            ..Start::default()
        },
        |save| {
            save["active_monsters"].as_array_mut().unwrap().truncate(1);
            let dog = &mut save["active_monsters"][0];
            dog["storage_item"] = json!({"typeid":"fanny"});
            dog["inv"] = json!(vec![json!({"typeid":"rock","charges":1}); contents]);
            save["player"]["worn"] = json!([{"typeid":"backpack"},{"typeid":"jacket_leather"}]);
            save["player"]["inv"] = json!([
                {"typeid":"bandages","charges":3},
                {"typeid":"9mm","charges":50},
                {"typeid":"chocolate","charges":3},
                {"typeid":"rope_6","charges":1},
                {"typeid":"rock","charges":1}
            ]);
        },
    )
}

fn focus(s: &mut Session<'_>, kind: &str) -> u64 {
    let items = s.mission.world.pet_stash_items(Direction::East);
    for _ in 0..items.len() {
        let id = s.mobility.stash.as_ref().unwrap().cursor;
        let w = &s.mission.world;
        if w.item_id(w.instance(id).unwrap().kind) == kind {
            return id;
        }
        s.key(']').unwrap();
    }
    panic!("missing {kind}");
}

/// Split a stack, reload in the middle of typing and add one whole item.
/// Replaying the canonical command must preserve every selected count.
#[test]
fn a_multi_item_selection_restores_the_cursor_and_quantity() {
    let mut s = loaded("stash-split", CampaignRules::NativePetStash, 0);
    let initial = s.mission.clone();
    s.replay("_6a").unwrap();
    shows(&s, &[("M 여러 물품", "M Multi")]);
    s.key('m').unwrap();
    let ammo = focus(&mut s, "9mm");
    s.key('1').unwrap();
    let mut s = reload(&s);
    s.key('2').unwrap();
    shows(
        &s,
        &[(
            "Backspace 마지막 숫자 지우기",
            "Backspace delete last digit",
        )],
    );
    s.replay("\u{8}2").unwrap();
    let selected = &s.mobility.stash.as_ref().unwrap().selected;
    assert_eq!(
        selected,
        &[PetStashChoice {
            id: ammo,
            count: 12
        }]
    );
    let before = s.mobility.clone();
    assert!(s.key('9').is_err());
    assert_eq!(s.mobility, before);
    focus(&mut s, "rock");
    s.replay(" ").unwrap();
    shows(
        &s,
        &[
            ("넣을 묶음 2", "Stacks to store 2"),
            ("제외 0", "Skipped 0"),
        ],
    );
    let mut s = reload(&s);
    s.key('.').unwrap();
    shows(&s, &[("가방에 넣은 묶음 2", "Stacks stored 2")]);
    let w = &s.mission.world;
    let bag = w.pet_bag(&w.monsters()[0]).unwrap();
    assert_eq!(bag.contents.len(), 2);
    assert!(bag
        .contents
        .iter()
        .any(|i| i.kind == "9mm" && i.count == 12));
    assert!(bag
        .contents
        .iter()
        .any(|i| i.kind == "rock" && i.count == 1));
    assert!(w
        .pet_stash_items(Direction::East)
        .iter()
        .any(|item| item.id == ammo && item.count == 38));
    let mut direct = Session::new(initial);
    direct.replay(s.commands()).unwrap();
    let (data, _) = populated_catalog();
    assert_eq!(
        checkpoint::encode(data, &s).unwrap(),
        checkpoint::encode(data, &direct).unwrap()
    );
}

/// With 250 ml free, the rope stays in hand and two bandages fit. The
/// confirmation should charge only for accepted items and leave the bag on.
#[test]
fn an_oversized_choice_can_be_skipped_but_never_confirmed_alone() {
    let mut s = loaded("stash-limit", CampaignRules::NativePetStash, 11);
    s.replay("_6am").unwrap();
    let rope = focus(&mut s, "rope_6");
    s.key('x').unwrap();
    assert!(s.key('.').is_err());
    assert_eq!(s.commands(), "");
    focus(&mut s, "bandages");
    s.key('2').unwrap();
    shows(
        &s,
        &[
            ("넣을 묶음 1", "Stacks to store 1"),
            ("제외 1", "Skipped 1"),
            ("102 행동력", "102 moves"),
        ],
    );
    let mut s = reload(&s);
    s.key('.').unwrap();
    let w = &s.mission.world;
    assert_eq!(w.elapsed_moves(), 102);
    assert!(w
        .pet_stash_items(Direction::East)
        .iter()
        .any(|item| item.id == rope));
    let bag = w.pet_bag(&w.monsters()[0]).unwrap();
    assert_eq!(bag.volume_ml, 2806);
    assert_eq!(
        bag.contents
            .iter()
            .find(|item| item.kind == "bandages")
            .unwrap()
            .count,
        2
    );
}

/// Reject duplicate or stale physical ids and quantities beyond the stack.
/// Cancel back to the same bag. A 193 checkpoint still offers single storage.
#[test]
fn cancelled_and_invalid_selections_never_replace_the_original_bag_menu() {
    let mut s = loaded("stash-cancel", CampaignRules::NativePetStash, 0);
    s.replay("_6a").unwrap();
    let original = s.mobility.clone();
    s.replay("mx").unwrap();
    let choice = s.mobility.stash.as_ref().unwrap().selected[0];
    for extra in [
        choice,
        PetStashChoice {
            id: u64::MAX,
            count: 1,
        },
    ] {
        let mut invalid = s.mobility.clone();
        invalid.stash.as_mut().unwrap().selected.push(extra);
        assert!(!invalid.valid(&s.mission, s.mode));
    }
    let mut invalid = s.mobility.clone();
    invalid.stash.as_mut().unwrap().cursor = u64::MAX;
    assert!(!invalid.valid(&s.mission, s.mode));
    let mut invalid = s.mobility.clone();
    invalid.stash.as_mut().unwrap().selected[0].count = u16::MAX;
    assert!(!invalid.valid(&s.mission, s.mode));
    s.replay("x\u{1b}").unwrap();
    assert_eq!(s.mobility, original);
    assert_eq!(s.mission.world.elapsed_moves(), 0);
    let mut old = loaded("stash-legacy", CampaignRules::NativeMountStairs, 0);
    old.replay("_6a").unwrap();
    assert!(old.key('m').is_err());
    screens(&old, |lang, screen| {
        assert!(!screen.contains(lang.text("M 여러 물품", "M Multi")))
    });
    old.key('s').unwrap();
    assert!(old.mobility.stash.is_none());
}
