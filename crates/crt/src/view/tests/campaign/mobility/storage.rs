//! Choose original BN slots and player item ids through the same bag panel.
use super::leash::{pen_with, reload};
use super::*;
use crate::{checkpoint, mission::CampaignRules};
use crt_core::{PetBagAction, PetBagSlot};
use serde_json::{json, Value};

fn stash(name: &str, start: Start<'_>, items: Value) -> Session<'static> {
    pen_with(name, start, |save| {
        save["active_monsters"].as_array_mut().unwrap().truncate(1);
        let dog = &mut save["active_monsters"][0];
        dog["storage_item"] = json!({"typeid":"fanny"});
        dog["inv"] = items;
        save["player"]["worn"] = json!([{"typeid":"jacket_leather"}]);
        save["player"]["inv"] =
            json!([{"typeid":"rock","charges":1},{"typeid":"rope_6","charges":1}]);
    })
}

fn transfers(s: &Session, keys: &str) {
    screens(s, |lang, screen| {
        let (context, actions) = lang.actions(s);
        assert!(context);
        for key in ['s', 't', 'd'] {
            assert_eq!(
                actions.iter().any(|&(k, _)| k == key),
                keys.contains(key),
                "{actions:?}\n{screen}"
            );
        }
    });
}

/// Follow BN's two-item route. The second item can be taken for free,
/// stored again, then dropped at the owner's feet with the first.
#[test]
fn moving_a_rope_twice_keeps_the_same_physical_item_and_bag() {
    let mut s = stash("transfer", Start::default(), json!([]));
    let initial = s.mission.clone();
    s.replay("_6a").unwrap();
    transfers(&s, "s");
    s.key('s').unwrap();
    shows(&s, &[("#2 rock", "#2 rock"), ("112 행동력", "112 moves")]);
    transfers(&s, "");
    s.key(']').unwrap();
    shows(
        &s,
        &[
            ("#3 short rope", "#3 short rope"),
            ("118 행동력", "118 moves"),
        ],
    );
    s.key('[').unwrap();
    let mut s = reload(&s);
    s.key('.').unwrap();
    shows(
        &s,
        &[("동물 가방에 넣었습니다.", "Item stored in the pet bag.")],
    );
    assert_eq!(s.mission.world.elapsed_moves(), 112);
    s.replay("_6as._6a").unwrap();
    assert_eq!(s.mission.world.elapsed_moves(), 230);
    shows(
        &s,
        &[
            ("610/3000 ml", "610/3000 ml"),
            ("T 꺼내기", "T Take"),
            ("D 모두 내려놓기", "D Drop all"),
        ],
    );
    let selected = s.mobility.clone();
    s.replay("t]").unwrap();
    shows(
        &s,
        &[
            ("> #3 short rope", "> #3 short rope"),
            ("0 행동력", "0 moves"),
        ],
    );
    let mut invalid = s.mobility.clone();
    invalid.bag.as_mut().unwrap().action = Some(PetBagAction::Take(PetBagSlot::Stored(2)));
    assert!(!invalid.valid(&s.mission, s.mode));
    s.replay("[\u{1b}").unwrap();
    assert_eq!(s.mobility, selected);
    s.replay("]t").unwrap();
    let mut s = reload(&s);
    s.key('.').unwrap();
    shows(
        &s,
        &[("동물 가방에서 꺼냈습니다.", "Item taken from the pet bag.")],
    );
    assert_eq!(s.mission.world.elapsed_moves(), 230);
    assert_eq!(s.mission.world.instance(3).unwrap().position, None);
    s.replay("_6as._6ad").unwrap();
    shows(
        &s,
        &[
            (
                "내용물만 발밑에 놓습니다.",
                "Drop the contents and keep the bag fitted.",
            ),
            ("200 행동력", "200 moves"),
        ],
    );
    let mut s = reload(&s);
    s.key('.').unwrap();
    shows(
        &s,
        &[(
            "내용물을 발밑에 놓았습니다.",
            "Contents placed at your feet.",
        )],
    );
    assert_eq!(s.commands(), "_6as._6as._6at]._6as._6ad.");
    let w = &s.mission.world;
    assert_eq!(w.elapsed_moves(), 548);
    for id in [2, 3] {
        assert_eq!(w.instance(id).unwrap().position, Some(w.player()));
    }
    let bag = w.pet_bag(&w.monsters()[0]).unwrap();
    assert!(bag.contents.is_empty() && bag.native_bag);
    let mut direct = Session::new(initial);
    direct.replay(s.commands()).unwrap();
    let (data, _) = populated_catalog();
    assert_eq!(
        checkpoint::encode(data, &s).unwrap(),
        checkpoint::encode(data, &direct).unwrap()
    );
}

/// Original slots are stable even with repeated item kinds. Inspect the
/// last item of a long list, cancel, and then take just that native slot.
#[test]
fn taking_the_last_native_item_does_not_renumber_its_neighbours() {
    let mut s = stash(
        "native-transfer",
        Start::default(),
        json!(vec![json!({"typeid":"rock","charges":1}); 10]),
    );
    s.replay("_6a[").unwrap();
    transfers(&s, "std");
    shows(
        &s,
        &[("내용물   10/10", "Contents   10/10"), ("> rock", "> rock")],
    );
    let before = s.mobility.clone();
    s.replay("d\u{1b}s\u{1b}").unwrap();
    assert_eq!(s.mobility, before);
    s.key('t').unwrap();
    let mut s = reload(&s);
    assert_eq!(
        s.mobility.bag.unwrap().action,
        Some(PetBagAction::Take(PetBagSlot::Native(9)))
    );
    s.key('.').unwrap();
    assert_eq!(s.commands(), "_6at[.");
    let s = reload(&s);
    let w = &s.mission.world;
    assert_eq!(w.elapsed_moves(), 0);
    let bag = w.pet_bag(&w.monsters()[0]).unwrap();
    assert_eq!(bag.contents.len(), 9);
    assert!(bag
        .contents
        .iter()
        .enumerate()
        .all(|(i, m)| m.slot == PetBagSlot::Native(i)));
}

/// At 3 L the bag cannot take another item, but removing the contents
/// stays available. Older games can only remove the entire bag.
#[test]
fn a_full_or_legacy_bag_never_offers_a_new_deposit() {
    for (label, start, keys) in [
        ("full", Start::default(), "td"),
        (
            "legacy",
            Start {
                campaign_rules: CampaignRules::NativePetBags,
                ..Start::default()
            },
            "",
        ),
    ] {
        let mut s = stash(
            label,
            start,
            json!(vec![json!({"typeid":"rock","charges":1}); 12]),
        );
        s.replay("_6a").unwrap();
        transfers(&s, keys);
        shows(&s, &[("3000/3000 ml", "3000/3000 ml")]);
        for key in "std".chars().filter(|&k| !keys.contains(k)) {
            assert!(s.key(key).is_err());
        }
        assert!(s.commands().is_empty());
        assert_eq!(s.mission.world.elapsed_moves(), 0);
    }
}

/// A pet bag takes a filled sack with its whole volume and weight, 1900 ml
/// and 1654 g, names how many items are in it and drops it with all of them.
#[test]
fn a_filled_sack_goes_into_the_pet_bag_whole() {
    let mut s = pen_with("filled-sack", Start::default(), |save| {
        save["active_monsters"].as_array_mut().unwrap().truncate(1);
        save["active_monsters"][0]["storage_item"] = json!({"typeid":"fanny"});
        save["player"]["inv"] = json!([]);
    });
    let w = &mut s.mission.world;
    let south = w.player().neighbor(crt_core::Direction::South).unwrap();
    let sack = super::super::item_names::filled_sack(w, south);
    w.apply(crt_core::Action::Pickup(sack));
    assert_eq!(w.instance(sack).unwrap().position, None);
    let inside: Vec<_> = w.nested(sack).map(|n| (n.id, n.parent)).collect();
    let pet = &w.monsters()[0];
    let empty = w.pet_bag(pet).unwrap();
    w.interact_pet_bag(crt_core::Direction::East, PetBagAction::Store(sack))
        .unwrap();
    let full = w.pet_bag(&w.monsters()[0]).unwrap();
    assert_eq!(full.volume_ml - empty.volume_ml, 1900);
    assert_eq!(full.weight_mg - empty.weight_mg, 1_654_000);
    s.replay("_6at").unwrap();
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("내용물 4개", "4 items")),
            "{screen}"
        );
    });
    s.replay("\u{1b}_6ad.").unwrap();
    let w = &s.mission.world;
    assert_eq!(w.instance(sack).unwrap().position, Some(w.player()));
    let after: Vec<_> = w.nested(sack).map(|n| (n.id, n.parent)).collect();
    assert_eq!(after, inside);
}
