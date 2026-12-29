use super::*;
use crate::{
    controls::{gear_testing::game, Session},
    mission::CampaignRules,
};
use crt_core::{Action, Outcome};

/// The sections of an item without the colour marks, with `--` for a rule.
fn told_in(run: &Session, id: u64, language: Language) -> String {
    let it = run.mission.world.instance(id).unwrap();
    let view = View {
        language,
        color: false,
    };
    let sections = view.item_information(&run.mission, it, "Text.");
    let lines: Vec<_> = sections.into_iter().map(|lines| lines.join("\n")).collect();
    let mut text = lines.join("\n--\n");
    while let (Some(from), Some(to)) = (text.find('<'), text.find('>')) {
        text.replace_range(from..=to, "");
    }
    text
}

fn told(id: &str, language: Language) -> String {
    let (run, ids) = game(CampaignRules::default(), &[id]);
    told_in(&run, ids[0], language)
}

/// The window follows `item::info`: basics, description, melee figures and
/// qualities, each behind a rule. A knife has them all, so its whole text is
/// compared, once with the words of each language.
#[test]
fn a_knife_tells_its_figures_in_the_order_of_bright_nights() {
    assert_eq!(
        told("knife_combat", Language::En),
        "Material: Plastic, Steel\n\
         Volume: 0.500 L  Weight: 0.56 kg\n\
         Category: WEAPONS\n--\nText.\n--\n\
         Melee damage: Bash: 2  Pierce: 18  To-hit bonus: +1\n\
         Moves per attack: 82\nStamina Cost: 84\n--\n\
         Has level 19 butchering quality.\n\
         Has level 1 cutting quality.\n\
         Has level 1 fine cutting quality."
    );
    let ko = told("knife_combat", Language::Ko);
    assert!(ko.contains("부피: 0.500 L  무게: 0.56 kg\n분류: 무기\n--\n"));
    assert!(ko.contains("근접 피해: 타격 피해:2  관통 피해:18  추가 명중률:+1\n"));
    assert!(ko.contains("공격 당 행동력 소모: 82\n지구력 소모량: 84\n"));
    assert!(ko.contains("1단계 cutting 기능."));
}

/// Garments tell storage, the covered parts, the layer, warmth, coverage,
/// encumbrance and protection. A shield covers one side and a mask only the
/// mouth, which the rules keep apart from the other parts.
#[test]
fn garments_tell_what_they_cover_and_how_they_protect() {
    let jeans = told("jeans", Language::En);
    assert!(
        jeans.ends_with(
            "Storage: 0.50 L\n--\nCovers: The legs.\nLayer: Normal.\nWarmth: 10\n--\n\
             Coverage: 95% (for all parts)\n\
             Encumbrance: 16 (for all parts) (poor fit)\n\
             Protection: Bash: 3  Cut: 3  Ballistic: 3\n  \
             Acid: 0  Fire: 0  Environmental: 0"
        ),
        "{jeans}"
    );
    assert!(told("shield_riot", Language::En).contains("Covers: Either arm. Either hand.\n"));
    assert!(told("ear_plugs", Language::En).contains("Covers: Nothing.\n"));
    assert!(told("mask_dust", Language::Ko).contains("부위: 입.\n착용 방식:일반.\n"));
}

/// Food, containers and lifting tools have sections of their own.
#[test]
fn food_containers_and_jacks_tell_their_own_figures() {
    assert!(told("apple", Language::En)
        .ends_with("Calories (kcal): 95  Quench: 3\nEnjoyability: 3\nHealthy: 1\nPortions: 1"));
    assert!(told("jar_glass_sealed", Language::Ko)
        .contains("이 용기는 방수이며, 상하는 것을 방지하고, 용량이 0.50 리터입니다."));
    assert!(told("jack", Language::En)
        .ends_with("Has level 16 jacking quality and is rated at 8000 kg."));
}

/// Shells tell each pellet. A loaded gun adds its own figures to those of
/// the round, and an empty one leaves the section out, because its default
/// ammunition is not known here. The gun is loaded by the usual action.
#[test]
fn a_loaded_gun_adds_the_figures_of_its_round() {
    let ids = ["shot_00", "remington_870"];
    let (mut run, ids) = game(CampaignRules::default(), &ids);
    let shells = told_in(&run, ids[0], Language::En);
    assert!(
        shells.ends_with(
            "Damage: 16x5  Armor-pierce: 24\nRange: 20  Dispersion: 20\n\
             Pellet count: 5\nRecoil: 2500"
        ),
        "{shells}"
    );
    assert!(!told_in(&run, ids[1], Language::En).contains("Ranged damage"));
    let world = &mut run.mission.world;
    world.wield_starting_item(ids[1]).unwrap();
    assert_eq!(world.apply(Action::Reload), Outcome::Reloaded);
    let gun = told_in(&run, ids[1], Language::En);
    let order = [
        "Ranged damage: ",
        "x5\nMaximum range: ",
        "Armor-pierce: ",
        "Dispersion: ",
        "Sight dispersion: ",
        "Effective recoil: ",
        "Reload time: ",
        "Skill used: Shotguns",
    ];
    let at: Vec<_> = order.iter().map(|text| gun.find(text)).collect();
    assert!(at.iter().all(Option::is_some), "{gun}");
    assert!(at.windows(2).all(|pair| pair[0] < pair[1]), "{gun}");
}
