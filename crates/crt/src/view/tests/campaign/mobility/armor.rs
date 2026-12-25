//! Refit a specific suit on an imported dog carrying a bag and a leash.
use super::leash::{pen_with, reload};
use super::*;
use crate::{checkpoint, mission::CampaignRules};
use crt_core::PetArmorAction;
use serde_json::json;

const LEATHER_NAME: &str = "boiled leather small quadruped";
const KEVLAR_NAME: &str = "Kevlar-lined small quadruped";

fn kennel(name: &str, native: bool) -> Session<'static> {
    pen_with(name, Start::default(), |save| {
        let pet = &mut save["active_monsters"][0];
        pet["storage_item"] = json!({"typeid":"fanny"});
        pet["tied_item"] = json!({"typeid":"rope_6_plastic"});
        pet["inv"] = json!([{"typeid":"rock","charges":1}]);
        for id in ["has_bag", "leashed", "tied"] {
            pet["effects"][id] = json!({"12":{"eff_type":id,"bp":"num_bp","duration":1,"permanent":true,"intensity":1}});
        }
        if native {
            pet["armor_item"] = json!({"typeid":"leather_armor_small_quadruped"});
            pet["effects"]["monster_armor"] =
                json!({"12":{"eff_type":"monster_armor","bp":"num_bp","duration":1,"intensity":1}});
            save["player"]["inv"] = json!([]);
        } else {
            save["player"]["inv"] = json!([
                {"typeid":"kevlar_armor_small_quadruped"},
                {"typeid":"leather_armor_small_quadruped"}
            ]);
        }
    })
}

fn armor_keys(s: &Session, keys: &str) {
    screens(s, |lang, screen| {
        let (context, actions) = lang.actions(s);
        assert!(context);
        for key in ['i', 'a', '[', ']', '.'] {
            assert_eq!(
                actions.iter().any(|&(k, _)| k == key),
                keys.contains(key),
                "{actions:?}\n{screen}"
            );
        }
    });
}

/// Pick the second suit, save before fitting it, and remove it again.
/// The selected object belongs at the dog's feet with all other gear intact.
#[test]
fn armor_is_a_separate_slot_and_returns_to_the_pet_tile() {
    let mut s = kennel("suit", false);
    let initial = s.mission.clone();
    s.replay("_6").unwrap();
    shows(&s, &[("A 가방", "A Bag"), ("I 방어구", "I Armor")]);
    let previous = s.mobility.clone();
    s.key('i').unwrap();
    armor_keys(&s, "i[].");
    shows(
        &s,
        &[
            ("동물 방어구", "PET ARMOR"),
            ("772/9000 g", "772/9000 g"),
            (KEVLAR_NAME, KEVLAR_NAME),
        ],
    );
    s.key(']').unwrap();
    shows(
        &s,
        &[
            (LEATHER_NAME, LEATHER_NAME),
            ("+3000 g", "+3000 g"),
            ("200 행동력", "200 moves"),
        ],
    );
    s.key('\u{1b}').unwrap();
    assert_eq!(s.mobility, previous);
    assert!(s.commands().is_empty());
    s.replay("i[").unwrap();
    let mut invalid = s.mobility.clone();
    invalid.armor.as_mut().unwrap().action = Some(PetArmorAction::Equip(999));
    assert!(!invalid.valid(&s.mission, s.mode));
    let mut s = reload(&s);
    s.key('.').unwrap();
    shows(
        &s,
        &[("동물에게 방어구를 입혔습니다.", "Pet armor equipped.")],
    );
    assert_eq!(s.commands(), "_6i].");
    assert_eq!(s.mission.world.elapsed_moves(), 200);
    assert!(s.mission.world.instance(3).is_none());
    s.replay("_6i").unwrap();
    armor_keys(&s, "i.");
    shows(
        &s,
        &[
            ("3772/9000 g", "3772/9000 g"),
            ("타격 +8", "Bash +8"),
            ("절단 +8", "Cut +8"),
            ("관통 +6", "Stab +6"),
            ("탄환 +8", "Bullet +8"),
            ("방어구 벗기기", "Remove armor"),
            ("동물 발밑", "pet's feet"),
        ],
    );
    let mut s = reload(&s);
    s.key('.').unwrap();
    shows(
        &s,
        &[(
            "방어구를 동물 발밑에 놓았습니다.",
            "Armor placed at the pet's feet.",
        )],
    );
    let s = reload(&s);
    let w = &s.mission.world;
    let pet = &w.monsters()[0];
    assert_ne!(pet.position, w.player());
    assert_eq!(w.instance(3).unwrap().position, Some(pet.position));
    assert!(w.instance(2).unwrap().position.is_none());
    assert!(w.pet_leash(pet).unwrap().tied);
    let bag = w.pet_bag(pet).unwrap();
    assert!(bag.native_bag);
    assert_eq!(bag.contents[0].kind, "rock");
    assert_eq!(w.elapsed_moves(), 400);
    let mut direct = Session::new(initial);
    direct.replay(s.commands()).unwrap();
    let (data, _) = populated_catalog();
    assert_eq!(
        checkpoint::encode(data, &s).unwrap(),
        checkpoint::encode(data, &direct).unwrap()
    );
}

/// A native suit can be removed, selected on the ground and fitted
/// again. The new physical id replaces the original equipment slot.
#[test]
fn removing_and_refitting_native_armor_preserves_one_copy() {
    let mut s = kennel("native-suit", true);
    s.replay("_6i").unwrap();
    shows(
        &s,
        &[
            ("원래 방어구", "Original armor"),
            (LEATHER_NAME, LEATHER_NAME),
        ],
    );
    s.replay("._6i").unwrap();
    shows(&s, &[("바닥", "Ground"), ("방어구 입히기", "Equip armor")]);
    let Some(PetArmorAction::Equip(id)) = s.mobility.armor.unwrap().action else {
        panic!("missing dropped armor")
    };
    let mut s = reload(&s);
    s.key('.').unwrap();
    let s = reload(&s);
    let w = &s.mission.world;
    let state = w.pet_armor(&w.monsters()[0]).unwrap();
    assert!(!state.native_armor);
    assert_eq!(state.armor, Some(id));
    assert!(w.instance(id).is_none());
    assert_eq!(w.elapsed_moves(), 400);
}

/// Twelve stones leave exactly 3 kg free. BN requires more than the
/// armor's own weight. A previous ruleset should not expose this menu.
#[test]
fn a_suit_at_the_load_limit_is_not_a_valid_choice() {
    let mut s = pen_with("heavy-suit", Start::default(), |save| {
        save["active_monsters"][0]["inv"] = json!(vec![json!({"typeid":"rock","charges":1}); 12]);
        save["player"]["inv"] = json!([{"typeid":"leather_armor_small_quadruped"}]);
    });
    s.replay("_6i").unwrap();
    armor_keys(&s, "i");
    shows(
        &s,
        &[
            ("6000/9000 g", "6000/9000 g"),
            ("맞는 방어구가 없습니다.", "No suitable armor."),
        ],
    );
    assert!(s.key('.').is_err());
    assert!(s.commands().is_empty());
    assert_eq!(s.mission.world.elapsed_moves(), 0);
    let mut s = pen_with(
        "old-suit",
        Start {
            campaign_rules: CampaignRules::NativePetStairs,
            ..Start::default()
        },
        |_| {},
    );
    s.replay("_6").unwrap();
    assert!(s.key('i').is_err());
    shows(&s, &[("A 가방", "A Bag"), ("N 이름 바꾸기", "N Rename")]);
}
