//! Check the physical selection before and after the pet carries a bag.
use super::leash::{pen_with, reload};
use super::*;
use crate::{checkpoint, mission::CampaignRules};
use crt_core::{PetBagAction, PetBagSlot};
use serde_json::json;

fn pet_bags(name: &str, packed: bool) -> Session<'static> {
    pen_with(name, Start::default(), |save| {
        save["active_monsters"].as_array_mut().unwrap().truncate(2);
        save["player"]["inv"] = json!([{"typeid":"fanny"},{"typeid":"purse"}]);
        if packed {
            let dog = &mut save["active_monsters"][0];
            dog["storage_item"] = json!({"typeid":"backpack"});
            dog["inv"] = json!([{"typeid":"hammer"},{"typeid":"rock"}]);
        }
    })
}

fn actions(s: &Session, keys: &str) {
    screens(s, |lang, screen| {
        let (context, actions) = lang.actions(s);
        assert!(context);
        for key in ['a', '[', ']', '.', 'n', 'j'] {
            assert_eq!(
                actions.iter().any(|&(k, _)| k == key),
                keys.contains(key),
                "{actions:?}\n{screen}"
            );
        }
    });
}

/// Select a carried bag after the worn pack, reload with it highlighted and take it
/// back off. Only the two confirmations should cost time or enter history.
#[test]
fn an_equipped_bag_keeps_its_item_number_when_removed() {
    let mut s = pet_bags("fit-bag", false);
    let initial = s.mission.clone();
    s.replay("_6").unwrap();
    shows(&s, &[("A 가방", "A Bag"), ("Juniper", "Juniper")]);
    s.key('a').unwrap();
    actions(&s, "a[].");
    shows(
        &s,
        &[
            ("동물 가방", "PET BAG"),
            ("가방 달기", "Attach bag"),
            ("#1 backpack", "#1 backpack"),
        ],
    );
    s.key(']').unwrap();
    shows(&s, &[("#2 fanny pack", "#2 fanny pack")]);
    s.key(']').unwrap();
    shows(&s, &[("#3 purse", "#3 purse")]);
    let mut invalid = s.mobility.clone();
    invalid.bag.as_mut().unwrap().action = Some(PetBagAction::Attach(999));
    assert!(!invalid.valid(&s.mission, s.mode));
    assert!(s.commands().is_empty());
    let mut s = reload(&s);
    s.key('.').unwrap();
    shows(&s, &[("가방을 달았습니다.", "Bag attached.")]);
    assert_eq!(s.commands(), "_6a[.");
    assert_eq!(s.mission.world.elapsed_moves(), 200);
    assert!(s.mission.world.instance(3).is_none());
    s.replay("_6a").unwrap();
    actions(&s, "a.");
    shows(
        &s,
        &[
            ("#3   purse", "#3   purse"),
            ("비어 있음", "Empty"),
            ("가방 벗기기", "Remove bag"),
        ],
    );
    let mut s = reload(&s);
    s.key('.').unwrap();
    shows(
        &s,
        &[("가방을 발밑에 놓았습니다.", "Bag placed at your feet.")],
    );
    let w = &s.mission.world;
    assert_eq!(w.elapsed_moves(), 400);
    assert_eq!(w.instance(3).unwrap().position, Some(w.player()));
    assert!(w.instance(2).unwrap().position.is_none());
    let mut direct = Session::new(initial);
    direct.replay(s.commands()).unwrap();
    let (data, _) = populated_catalog();
    assert_eq!(
        checkpoint::encode(data, &s).unwrap(),
        checkpoint::encode(data, &direct).unwrap()
    );
}

/// Viewing another source slot is free. Removing a full original bag
/// drops all three objects once, even after checkpoint reconstruction.
#[test]
fn browsing_and_removing_a_native_bag_keeps_its_inventory_separate() {
    let mut s = pet_bags("full-bag", true);
    s.replay("_6a]").unwrap();
    shows(
        &s,
        &[
            ("원래 가방", "Original bag"),
            ("backpack", "backpack"),
            ("내용물   2/2", "Contents   2/2"),
            ("> rock", "> rock"),
            ("400 행동력", "400 moves"),
        ],
    );
    actions(&s, "a[].");
    let mut bad = s.mobility.clone();
    bad.bag.as_mut().unwrap().inspect = Some(PetBagSlot::Native(2));
    assert!(!bad.valid(&s.mission, s.mode));
    bad = s.mobility.clone();
    bad.pet_name = Some(String::new());
    assert!(!bad.valid(&s.mission, s.mode));
    let mut s = reload(&s);
    assert_eq!(s.mobility.bag.unwrap().inspect, Some(PetBagSlot::Native(1)));
    s.key('.').unwrap();
    let s = reload(&s);
    assert_eq!(s.commands(), "_6a.");
    let w = &s.mission.world;
    assert_eq!(w.elapsed_moves(), 400);
    let mut ground = w
        .instances()
        .filter(|i| i.position == Some(w.player()))
        .map(|i| w.item_id(i.kind))
        .collect::<Vec<_>>();
    ground.sort_unstable();
    assert_eq!(ground, ["backpack", "hammer", "rock"]);
}

/// A friendly stray has no equipment menu. Entering and leaving a
/// genuine pet's screen must remember the chosen leash and ignore rename.
#[test]
fn closing_the_bag_returns_to_the_same_pet_and_rope() {
    let mut s = pen_with("bag-cancel", Start::default(), |_| {});
    s.replay("_2").unwrap();
    assert!(s.key('a').is_err());
    s.replay("6]").unwrap();
    let previous = s.mobility.clone();
    s.key('a').unwrap();
    for key in ['6', 'n', 'j', 'o'] {
        assert!(s.key(key).is_err());
    }
    assert!(s.replay("z41.").is_err());
    s.key('\u{1b}').unwrap();
    assert_eq!(s.mobility, previous);
    shows(
        &s,
        &[
            ("Juniper", "Juniper"),
            ("#3 short plastic rope", "#3 short plastic rope"),
        ],
    );
    assert_eq!(s.mission.world.elapsed_moves(), 0);
    assert!(s.commands().is_empty());
}

/// A v184 save must still permit naming and never offer bag commands.
#[test]
fn old_pet_menus_keep_their_existing_actions() {
    let mut s = pen_with(
        "old-bag",
        Start {
            campaign_rules: CampaignRules::NativePetOrders,
            ..Start::default()
        },
        |_| {},
    );
    s.replay("_6").unwrap();
    actions(&s, "n[]j");
    assert!(s.key('a').is_err());
    s.replay("nJuno._6").unwrap();
    shows(&s, &[("Juno", "Juno")]);
}
