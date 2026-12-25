//! Exercise the same item selection and second-helping prompt as live play.
use super::leash::{pen_with, reload};
use super::*;
use crate::{checkpoint, mission::CampaignRules};
use crt_core::Direction;
use serde_json::json;

fn kennel(name: &str, already_fed: bool) -> Session<'static> {
    pen_with(name, Start::default(), |save| {
        save["active_monsters"].as_array_mut().unwrap().truncate(1);
        let pet = &mut save["active_monsters"][0];
        pet["tied_item"] = json!({"typeid":"rope_6_plastic"});
        for (id, seconds) in [("tied", 1), ("leashed", 1), ("well_fed", 1800)] {
            if id != "well_fed" || already_fed {
                pet["effects"][id] =
                    json!({"12":{"eff_type":id,"bp":"num_bp","duration":seconds,"intensity":1}});
            }
        }
        save["player"]["inv"] =
            json!([{"typeid":"catfood"},{"typeid":"dogfood"},{"typeid":"dogfood"}]);
    })
}

fn meal_keys(s: &Session, keys: &str) {
    screens(s, |lang, screen| {
        let (context, actions) = lang.actions(s);
        assert!(context);
        for key in ['w', 'n', 'i', '[', ']', '.'] {
            assert_eq!(
                actions.iter().any(|&(k, _)| k == key),
                keys.contains(key),
                "{actions:?}\n{screen}"
            );
        }
    });
}

/// Choose the second matching meal after a refusal preview. Saving in
/// the picker must preserve its physical id and consume just that meal.
#[test]
fn a_food_selection_survives_reloading_without_feeding_the_survivor() {
    let mut s = kennel("pet-meal", false);
    let start = s.mission.clone();
    s.replay("_6").unwrap();
    shows(
        &s,
        &[("W 먹이 선택", "W Choose food"), ("I 방어구", "I Armor")],
    );
    let previous = s.mobility.clone();
    s.key('w').unwrap();
    meal_keys(&s, "w[].");
    shows(
        &s,
        &[
            ("동물 먹이", "PET FOOD"),
            ("#2 cat food", "#2 cat food"),
            ("이 먹이는 거부합니다.", "This food will be refused."),
        ],
    );
    s.key(']').unwrap();
    shows(
        &s,
        &[
            ("#3 dog food", "#3 dog food"),
            ("남은 분량 1", "Portions 1"),
            ("100 행동력", "100 moves"),
        ],
    );
    s.key('\u{1b}').unwrap();
    assert_eq!(s.mobility, previous);
    assert!(s.commands().is_empty());
    s.replay("w]]").unwrap();
    shows(&s, &[("#4 dog food", "#4 dog food")]);
    let mut invalid = s.mobility.clone();
    invalid.feed.as_mut().unwrap().food = Some(1);
    assert!(!invalid.valid(&s.mission, s.mode));
    invalid = s.mobility.clone();
    invalid.feed.as_mut().unwrap().confirm = true;
    assert!(!invalid.valid(&s.mission, s.mode));
    let mut s = reload(&s);
    s.key('.').unwrap();
    shows(&s, &[("동물에게 먹이를 줬습니다.", "Animal fed.")]);
    assert_eq!(s.commands(), "_6w[.");
    let s = reload(&s);
    let w = &s.mission.world;
    assert_eq!(w.elapsed_moves(), 100);
    assert!(w.instance(4).is_none());
    assert_eq!(
        w.needs().unwrap().stomach_kcal,
        start.world.needs().unwrap().stomach_kcal
    );
    let state = w.pet_feeding(Direction::East).unwrap();
    assert_eq!(state.food_ids, [2, 3]);
    assert_eq!(state.accepted_ids, [3]);
    assert_eq!(state.well_fed_seconds, 86399);
    let mut direct = Session::new(start);
    direct.replay(s.commands()).unwrap();
    let (data, _) = populated_catalog();
    assert_eq!(
        checkpoint::encode(data, &direct).unwrap(),
        checkpoint::encode(data, &s).unwrap()
    );
}

/// A saved second-helping prompt must neither spend time twice nor
/// lose an item on a negative reply. Test both answers from one save.
#[test]
fn declining_an_offer_and_feeding_again_both_cost_one_second() {
    let mut s = kennel("pet-full", true);
    s.replay("_6w].").unwrap();
    shows(
        &s,
        &[
            ("00:30:00", "00:30:00"),
            ("이미 배가 부릅니다.", "Already well fed."),
            ("N / Esc 먹이 주지 않기", "N / Esc decline"),
        ],
    );
    meal_keys(&s, ".n");
    assert_eq!(s.mission.world.elapsed_moves(), 0);
    assert!(s.commands().is_empty());
    assert!(s.key(']').is_err());
    let mut invalid = s.mobility.clone();
    invalid.feed.as_mut().unwrap().food = Some(2);
    assert!(!invalid.valid(&s.mission, s.mode));
    let mut decline = reload(&s);
    decline.key('\u{1b}').unwrap();
    shows(
        &decline,
        &[("먹이를 주지 않았습니다.", "Feeding declined.")],
    );
    let decline = reload(&decline);
    assert_eq!(decline.commands(), "_6w].n");
    let w = &decline.mission.world;
    assert_eq!(w.elapsed_moves(), 100);
    let state = w.pet_feeding(Direction::East).unwrap();
    assert_eq!(state.well_fed_seconds, 1799);
    assert_eq!(state.food_ids, [2, 3, 4]);
    let mut accept = reload(&s);
    accept.key('.').unwrap();
    let accept = reload(&accept);
    assert_eq!(accept.commands(), "_6w]..");
    let w = &accept.mission.world;
    assert_eq!(w.elapsed_moves(), 100);
    let state = w.pet_feeding(Direction::East).unwrap();
    assert_eq!(state.well_fed_seconds, 86399);
    assert_eq!(state.food_ids, [2, 4]);
}

/// A dog refuses cat food without consuming it or asking for a refill.
/// Older games keep the original movement controls and cannot open W.
#[test]
fn refused_food_and_old_movement_menus_preserve_the_meal() {
    let mut s = kennel("pet-diet", true);
    s.replay("_6w.").unwrap();
    shows(
        &s,
        &[("동물이 먹이를 거부했습니다.", "Animal refused the food.")],
    );
    let s = reload(&s);
    let w = &s.mission.world;
    assert_eq!(w.elapsed_moves(), 100);
    let state = w.pet_feeding(Direction::East).unwrap();
    assert_eq!(state.food_ids, [2, 3, 4]);
    assert_eq!(state.well_fed_seconds, 1799);
    let mut s = pen_with(
        "pet-feed-old",
        Start {
            campaign_rules: CampaignRules::NativePetArmor,
            ..Start::default()
        },
        |_| {},
    );
    s.replay("_6").unwrap();
    assert!(s.key('w').is_err());
    assert!(s.commands().is_empty());
    shows(&s, &[("I 방어구", "I Armor")]);
}

/// Feeding a wild dog through W must unlock the friendly menu. The
/// empty picker then offers only a way back and costs no extra time.
#[test]
fn wild_animal_becomes_a_pet_after_the_last_portion() {
    let mut s = pen_with("pet-wild", Start::default(), |save| {
        save["active_monsters"] = json!([{"typeid":"mon_dog","pos_abs":[3,2,0],"hp":20,"friendly":0,"unique_name":"Rye"}]);
        save["player"]["inv"] = json!([{"typeid":"dogfood"}]);
    });
    s.replay("_6").unwrap();
    shows(&s, &[("Rye", "Rye"), ("W 먹이 선택", "W Choose food")]);
    s.key('w').unwrap();
    shows(&s, &[("야생 동물", "Wild animal")]);
    s.key('.').unwrap();
    shows(&s, &[("동물을 길들였습니다.", "Animal tamed.")]);
    let mut s = reload(&s);
    s.replay("_6").unwrap();
    shows(&s, &[("N 이름 바꾸기", "N Rename")]);
    s.key('w').unwrap();
    shows(
        &s,
        &[
            ("소지한 먹이가 없습니다.", "No pet food carried."),
            ("유대감 1", "Bond 1"),
            ("23:59:59", "23:59:59"),
        ],
    );
    meal_keys(&s, "w");
    assert!(s.key('.').is_err());
    assert_eq!(s.mission.world.elapsed_moves(), 100);
}

/// The mount shortcut still selects the first matching item. A second
/// helping must wait for the player's answer and replay through W.
#[test]
fn the_mount_shortcut_confirms_the_right_portion() {
    let mut s = pen_with("pet-full-horse", Start::default(), |save| {
        save["active_monsters"] = json!([{"typeid":"mon_horse","pos_abs":[3,2,0],"hp":41,"friendly":-1,"effects":{"pet":{"12":{"eff_type":"pet","bp":"num_bp","duration":1,"intensity":1}},"well_fed":{"12":{"eff_type":"well_fed","bp":"num_bp","duration":3600,"intensity":1}}}}]);
        save["player"]["inv"] = json!([{"typeid":"dogfood"},{"typeid":"cattlefodder"}]);
    });
    s.replay("_6t").unwrap();
    meal_keys(&s, ".n");
    shows(
        &s,
        &[
            ("#3 cattle fodder", "#3 cattle fodder"),
            ("01:00:00", "01:00:00"),
        ],
    );
    assert!(s.commands().is_empty());
    let mut s = reload(&s);
    s.key('n').unwrap();
    let s = reload(&s);
    assert_eq!(s.commands(), "_6w].n");
    assert!(s.mission.world.instance(3).is_some());
    assert_eq!(s.mission.world.elapsed_moves(), 100);
}
