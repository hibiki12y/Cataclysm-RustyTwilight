use super::*;
use crate::{
    controls::{gear_testing::game, Session},
    mission::CampaignRules,
    translate::Tongue,
};
use crt_core::{crafting::RecipeCatalog, Action, BodyPart, Described, Outcome};
use serde_json::json;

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
/// qualities, each behind a rule. A combat knife is also a bayonet, so its
/// figures are compared up to the repair section in both languages.
#[test]
fn a_knife_tells_its_figures_in_the_order_of_bright_nights() {
    assert_eq!(
        told("knife_combat", Language::En)
            .split_once("\n--\nRepair using ")
            .unwrap()
            .0,
        "Material: Plastic, Steel\n\
         Volume: 0.500 L  Weight: 0.56 kg\n\
         Category: WEAPONS\n\
         Weapon Category: Knives\n--\nText.\n--\n\
         Melee damage: Bash: 2  Pierce: 18  To-hit bonus: +1\n\
         Moves per attack: 82\nStamina Cost: 84\n\
         Typical damage per second:\nBest: 13.20  Vs. Agile: 5.77  Vs. Armored: 0.56\n--\n\
         Techniques when wielded: Rapid Strike: 75% movecost\n--\n\
         Average melee damage:\nCritical hit chance 7% - 24%\n\
         Bashing: 4  Critical bash: 6\nPiercing: 12  Critical pierce: 12\n\
         Moves per attack: 74\n--\n\
         Base throw damage: Pierce: 14\n\
         Throw damage: Bash: 2  Pierce: 14\n\
         Throw range: 16\nMoves per throw: 74\nStamina cost: 84\n--\n\
         Used on:\n  Category: [Submachine Guns] or [Rifles] or [Machine Guns] \
         or [Gatling Guns] or [Shotguns] or [Crossbows]\nLocation: underbarrel\n--\n\
         Has level 19 butchering quality.\n\
         Has level 1 cutting quality.\n\
         Has level 1 fine cutting quality."
    );
    let ko = told("knife_combat", Language::Ko);
    assert!(ko.contains("부피: 0.500 L  무게: 0.56 kg\n분류: 무기\n무기 분류: "));
    assert!(ko.contains("근접 피해: 타격 피해:2  관통 피해:18  추가 명중률:+1\n"));
    assert!(ko.contains("공격 당 행동력 소모: 82\n지구력 소모량: 84\n"));
    assert!(ko.contains("장비 시 기술: "));
    assert!(ko.contains(
        "기본 투척 피해: 관통 피해: 14\n투척 피해: 타격 피해: 2  관통 피해: 14\n투척 사거리: 16\n"
    ));
    assert!(ko.contains("1단계 cutting 기능."));
}

/// Garments tell storage, the covered parts, the layer, warmth, coverage,
/// encumbrance and protection. A shield covers one side and a mask only the
/// mouth, which the rules keep apart from the other parts.
#[test]
fn garments_tell_what_they_cover_and_how_they_protect() {
    let jeans = told("jeans", Language::En);
    assert!(
        jeans.contains(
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
    assert!(told("mask_dust", Language::Ko).contains("부위: 입.\n착용 방식:보통.\n"));
}

/// Examine a bat on the seed-42 starter. Keep its raw figures apart from
/// the survivor's average and the three BN reference opponents, in both locales.
#[test]
fn a_bat_shows_its_typical_damage_and_the_cost_of_a_throw() {
    let en = told("bat", Language::En);
    assert!(
        en.contains("Best: 11.82  Vs. Agile: 6.68  Vs. Armored: 1.80"),
        "{en}"
    );
    assert!(
        en.contains("Techniques when wielded: Block: Medium blocking ability"),
        "{en}"
    );
    assert!(
        en.contains("Average melee damage:\nCritical hit chance 9% - 30%"),
        "{en}"
    );
    assert!(en.contains("Base throw damage: Bash: 27\nThrow damage: Bash: 32\nThrow range: 6\nMoves per throw: 102\nStamina cost: 120"), "{en}");
    let ko = told("bat", Language::Ko);
    assert!(ko.contains("기본 투척 피해: 타격 피해: 27"), "{ko}");
    assert!(ko.contains("투척 피해: 타격 피해: 32"), "{ko}");
    assert!(ko.contains("투척 사거리: 6"), "{ko}");
}

/// Reproduce the BN bat card with a strong, dexterous thrower. The same
/// copy costs 111 moves before the survivor's swing adjustments.
#[test]
fn a_practiced_thrower_sees_the_bn_bat_figures() {
    use crate::controls::gear_testing::game_as;
    use crt_core::character::{Attributes, CharacterOptions};
    let character = CharacterOptions {
        // No starting gear. A pack or long shirt also changes the numbers.
        profession: "naked".into(),
        stats: Attributes {
            strength: 9,
            dexterity: 11,
            perception: 9,
            ..Default::default()
        },
        skills: [("throw".into(), 3)].into(),
        freeform: true,
        ..Default::default()
    };
    let (run, ids) = game_as(
        CampaignRules::default(),
        Default::default(),
        Some(&character),
        &["bat"],
    );
    let en = told_in(&run, ids[0], Language::En);
    for block in [
        "Weapon Category: Clubs",
        "Moves per attack: 111",
        "Typical damage per second:\nBest: 13.44  Vs. Agile: 7.62  Vs. Armored: 2.53",
        "Average melee damage:\nCritical hit chance 10% - 32%\nBashing: 13  Critical bash: 19\nMoves per attack: 88",
        "Base throw damage: Bash: 27\nThrow damage: Bash: 36\nThrow range: 7\nMoves per throw: 90\nStamina cost: 117",
    ] {
        assert!(en.contains(block), "{block}: {en}");
    }
    let ko = told_in(&run, ids[0], Tongue::bundled_korean());
    for block in [
        "예상 DPS:\n최적: 13.44  재빠른 적 상대: 7.62  보호구를 입은 적 상대: 2.53",
        "장비 시 기술: 막기: 중급 방어기능",
        "치명타 확률 10% - 32%",
        "투척당 행동력 소모: 90\n지구력 소모량: 117",
    ] {
        assert!(ko.contains(block), "{block}: {ko}");
    }
}

/// A wearable without a melee attack still has a throw cost. A load over
/// the strength limit has no throw section, even when it has a melee attack.
#[test]
fn item_estimates_omit_unavailable_actions() {
    let briefs = told("briefs", Language::En);
    assert!(!briefs.contains("Typical damage per second:"), "{briefs}");
    assert!(!briefs.contains("Average melee damage:"), "{briefs}");
    assert!(briefs.contains("Moves per throw: "), "{briefs}");
    let heavy = told("anvil", Language::En);
    assert!(!heavy.contains("Throw range:"), "{heavy}");
    assert!(!heavy.contains("Moves per throw:"), "{heavy}");
}

/// Food, containers and lifting tools have sections of their own.
#[test]
fn food_containers_and_jacks_tell_their_own_figures() {
    assert!(told("apple", Language::En).contains(
        "Calories (kcal): 95  Quench: 3\nEnjoyability: 3\nHealthy: 1\nPortions: 1\n\
         * This food is perishable, and at room temperature has an estimated \
         nominal shelf life of 6 days.\n\
         * Current storage conditions do not protect this item from rot."
    ));
    assert!(told("jar_glass_sealed", Language::Ko)
        .contains("이 용기는 방수이며, 상하는 것을 방지하고, 용량이 0.50 리터입니다."));
    assert!(told("jack", Language::En)
        .contains("Has level 16 jacking quality and is rated at 8000 kg."));
}

/// Shells tell each pellet. A loaded gun adds its own figures to those of
/// the round and names the round as its contents, and an empty one says that it
/// assumes its default round. The gun is loaded by the usual action.
#[test]
fn a_loaded_gun_adds_the_figures_of_its_round() {
    let ids = ["shot_00", "remington_870"];
    let (mut run, ids) = game(CampaignRules::default(), &ids);
    let shells = told_in(&run, ids[0], Language::En);
    assert!(
        shells.contains(
            "Damage: 16x5  Armor-pierce: 24\nRange: 20  Dispersion: 20\n\
             Pellet count: 5\nRecoil: 2500"
        ),
        "{shells}"
    );
    let empty = "Weapon is not loaded, so stats below assume the default ammo: ";
    assert!(told_in(&run, ids[1], Language::En).contains(empty));
    let world = &mut run.mission.world;
    world.wield_starting_item(ids[1]).unwrap();
    assert_eq!(world.apply(Action::Reload), Outcome::Reloaded);
    let gun = told_in(&run, ids[1], Language::En);
    assert!(!gun.contains(empty), "{gun}");
    let inside = "Contents of this item:\n12ga 00 shot ×1\n";
    assert!(gun.contains(inside), "{gun}");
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

/// Rounds, magazines and guns name their ammunition type and how much fits.
/// The figures of an empty gun are those of its default round.
#[test]
fn ammunition_tells_its_type_and_an_empty_gun_its_default_round() {
    let round = told("9mm", Language::En);
    assert!(
        round.contains("Ammunition type: 9x19mm\nDamage: "),
        "{round}"
    );
    let magazine = told("glockmag", Language::En);
    let room = "Capacity: 15 rounds of 9x19mm\nReload time: 100 moves per round";
    assert!(magazine.contains(room), "{magazine}");
    assert!(told("glockmag", Language::Ko)
        .contains("장탄량:9x19mm 15발\n재장전 시간: 한 발 당 100 행동력"));
    let gun = told("glock_19", Language::En);
    assert!(
        gun.contains(
            "Weapon is not loaded, so stats below assume the default ammo: 9x19mm JHP\n\
             Ranged damage: -1+31 = 30\nMaximum range: 14\n"
        ),
        "{gun}"
    );
    let end = "Skill used: Handguns\nType: 9x19mm\n--\nCompatible magazines: ";
    assert!(gun.contains(end), "{gun}");
    assert!(told("remington_870", Language::En).contains("Capacity: 5 rounds of 12 gauge shot"));
}

/// A gun part tells what it changes and where it fits. On a gun it is told as
/// a part of that gun.
#[test]
fn a_gun_part_tells_where_it_fits() {
    let part = told("suppressor", Language::En);
    assert!(
        part.contains(
            "Handling modifier: +5\n--\nUsed on:\n  Category: [Pistols] or \
             [Submachine Guns] or [Rifles] or [Machine Guns] or [Gatling Guns]\n\
             Location: muzzle"
        ),
        "{part}"
    );
}

/// A book tells the skill, the reading time and its recipes. The colours of
/// the recipes stand for known, too hard, and possible to learn.
#[test]
fn a_book_tells_its_skill_and_its_recipes() {
    let book = told("cookbook", Language::En);
    assert!(
        book.contains(
            "It can be understood by beginners.\nCan bring Cooking skill to 3.\n\
             Your current Cooking skill is 0.\n\
             Requires intelligence of 4 to easily read.\n\
             A chapter of this book takes 10 minutes to read.\n--\n\
             This book contains "
        ),
        "{book}"
    );
    assert!(book.contains(" crafting recipes: bread, broth, "), "{book}");
    assert!(told("cookbook", Language::Ko).contains("이 책에 실린 제작법 "));
}

/// What: the reason why nothing can be wielded is Korean in the browser. Why:
/// its language is a loaded one and not `Language::Ko`, so the text was
/// English. How: break both arms and ask for the reason of a carried item.
#[test]
fn a_loaded_korean_tells_why_nothing_can_be_wielded() {
    let (mut run, ids) = game(CampaignRules::default(), &["knife_combat"]);
    let world = &mut run.mission.world;
    for arm in [BodyPart::ArmL, BodyPart::ArmR] {
        world.injure(arm, 200).unwrap();
    }
    let it = world.instance(ids[0]).unwrap();
    let why = |language| {
        let view = View {
            language,
            color: false,
        };
        view.item_denial(&run, "wield", it).expect("a reason")
    };
    let korean = why(crate::translate::Tongue::bundled_korean());
    assert_eq!(korean, why(Language::Ko));
    assert!(korean.starts_with("뭔가 들고 싶다면"), "{korean}");
    assert!(why(Language::En).starts_with("You need at least one arm"));
}

/// The browser without a language file uses the bundled Korean names. None of
/// the words that the new lines take from the game data may stay English.
#[test]
fn bundled_korean_names_the_rounds_guns_and_places() {
    let korean = crate::translate::Tongue::bundled_korean();
    for (id, words) in [
        ("remington_870", ["12게이지"; 2]),
        ("suppressor", ["총구", "권총"]),
        ("ear_plugs", ["플라스틱"; 2]),
    ] {
        let text = told(id, korean);
        println!("{text}");
        for word in words {
            assert!(text.contains(word), "{word}: {text}");
        }
    }
    let (run, ids) = game(CampaignRules::default(), &["ear_plugs"]);
    let world = &run.mission.world;
    let kind = world.instance(ids[0]).unwrap().kind;
    let about = korean
        .catalog_description(world.map().catalog(), Described::Item, world.item_id(kind))
        .unwrap();
    assert!(
        about.starts_with("귀에 딱 맞는 산업용 귀마개입니다."),
        "{about}"
    );
}

/// A gun names the magazine in it with its rounds, then every part with its
/// place, as BN `gun_info` and `contents_info` do. A part that the gun is
/// built with has another label. Load a pistol and fit a suppressor by hand;
/// the Glock 18C has its compensator from the factory.
#[test]
fn a_gun_tells_its_magazine_and_its_parts() {
    let ids = ["glock_19", "glockmag", "9mm", "suppressor"];
    let (mut run, ids) = game(CampaignRules::default(), &ids);
    let bare = told_in(&run, ids[0], Language::En);
    assert!(
        !bare.contains("Magazine: ") && !bare.contains("Mod: "),
        "{bare}"
    );
    run.mission.world.wield_starting_item(ids[0]).unwrap();
    for _ in 0..3 {
        run.mission.apply(Action::Reload);
    }
    run.mission.apply(Action::InstallGunMod(ids[3]));
    let gun = told_in(&run, ids[0], Language::En);
    let rounds = run.mission.world.ranged_weapon(ids[0]).unwrap().rounds;
    assert!(rounds > 0);
    for line in [
        "Magazine: Glock magazine\n".to_owned(),
        "Mod: suppressor (muzzle)\nA suppressor considerably".to_owned(),
        format!("Contents of this item:\nGlock magazine ({rounds}/15)\n"),
    ] {
        assert!(gun.contains(&line), "{line}: {gun}");
    }
    let ko = told_in(&run, ids[0], Tongue::bundled_korean());
    assert!(ko.contains("장탄량: 글록 탄창\n"), "{ko}");
    assert!(ko.contains("개조: 소음기 (총구)\n"), "{ko}");
}

/// A manual of a martial art names the style and calls its time a training
/// session, while another book has chapters.
#[test]
fn a_manual_names_its_martial_art() {
    let manual = told("manual_karate", Language::En);
    let style = "Some sort of martial arts training manual.\nYou can learn Karate style from it.\n";
    assert!(manual.contains(style), "{manual}");
    assert!(manual.contains("A training session with this book takes "));
    assert!(!manual.contains("A chapter of this book"));
    let ko = told("manual_karate", Tongue::bundled_korean());
    assert!(ko.contains("일종의 무술 훈련 지도서입니다.\n"), "{ko}");
    assert!(ko.contains("가라테(을)를 배울 수 있습니다."), "{ko}");
}

/// A recipe with a level below zero is hidden: the book hints at it and does
/// not name it until it is known. No book of the stock data has one, but a mod
/// can, so the test brings its own recipes and then learns the hidden one.
#[test]
fn a_book_hints_at_a_hidden_recipe() {
    let recipes = json!([
        {"type":"BOOK","id":"manual_karate","time":"1 m","required_level":0},
        {"type":"recipe","result":"knife_combat","time":"30 s","skill_used":"cutting","difficulty":2,"book_learn":[["manual_karate",-1]]},
        {"type":"recipe","result":"machete","time":"30 s","skill_used":"cutting","book_learn":[["manual_karate",1]]}
    ]);
    let recipes = RecipeCatalog::from_json(&recipes.to_string()).unwrap();
    let (mut run, ids) = game(CampaignRules::default(), &["manual_karate"]);
    run.mission.campaign.as_mut().unwrap().recipes = Some(Box::leak(Box::new(recipes)));
    let hint = "It might help you figuring out some more recipes.";
    let text = told_in(&run, ids[0], Language::En);
    assert!(
        text.contains("contains 1 crafting recipe: machete\n"),
        "{text}"
    );
    assert!(
        text.contains(hint) && !text.contains("combat knife"),
        "{text}"
    );
    let campaign = run.mission.campaign.as_mut().unwrap();
    campaign.learned.insert("knife_combat".into());
    let text = told_in(&run, ids[0], Language::En);
    assert!(text.contains("contains 2 crafting recipes: "), "{text}");
    assert!(
        text.contains("combat knife") && !text.contains(hint),
        "{text}"
    );
}

/// Price a seed-42 survivor's knife, sidearm and 20 tablets. The pack of
/// aspirin is only one tenth of its priced stack and cannot be repaired.
#[test]
fn examine_prices_the_actual_pack_and_names_suitable_repairs() {
    let (run, ids) = game(
        CampaignRules::default(),
        &["knife_combat", "glock_19", "aspirin"],
    );
    for (id, prices) in ids.iter().zip([
        "Price: $100.00  Barter value: $12.50",
        "Price: $690.00  Barter value: $25.00",
        "Price: $0.50  Barter value: $5.00",
    ]) {
        let text = told_in(&run, *id, Language::En);
        assert!(text.contains(prices), "{text}");
    }
    let ko = told_in(&run, ids[0], Tongue::bundled_korean());
    assert!(
        ko.contains("가격: $100.00  거래 가치: $12.50") && ko.contains("수리하려면"),
        "{ko}"
    );
    let gun = told_in(&run, ids[1], Language::En);
    assert!(
        gun.contains("Repair using ") && gun.contains("firearm repair kit"),
        "{gun}"
    );
    assert!(
        gun.contains("You know of nothing you could craft with it."),
        "{gun}"
    );
    let pills = told_in(&run, ids[2], Language::En);
    assert!(pills.contains("* This item is not repairable."), "{pills}");
    assert!(!pills.contains("Disassembly takes"), "{pills}");
    let rag = told("rag", Language::En);
    assert!(
        rag.contains("Price: $0.00") && !rag.contains("Barter value:"),
        "{rag}"
    );
}

/// The disassembly card needs the reversed requirements, duration and
/// recoverable parts even when the survivor lacks a tool to cut the socks.
#[test]
fn examine_explains_how_to_disassemble_a_pair_of_socks() {
    let text = told("socks", Language::En);
    assert!(
        text.contains("Disassembly takes about 30 seconds"),
        "{text}"
    );
    assert!(
        text.contains("cutting") && text.contains("might yield: 1 rag."),
        "{text}"
    );
}

/// A component can occur in two groups. List its product once, hide
/// unknown products and exclude recipes that use the knife only as a tool.
#[test]
fn examine_lists_only_known_recipes_using_the_item_as_a_component() {
    let recipes = json!([
        {"type":"recipe","result":"machete","time":"1 m","skill_used":"fabrication","difficulty":10,
         "components":[[["knife_combat",1]],[["knife_combat",1]]]},
        {"type":"recipe","result":"pillow","time":"1 m","tools":[[["knife_combat",-1]]]}
    ]);
    let recipes = RecipeCatalog::from_json(&recipes.to_string()).unwrap();
    let (mut run, ids) = game(CampaignRules::default(), &["knife_combat"]);
    let campaign = run.mission.campaign.as_mut().unwrap();
    campaign.recipes = Some(Box::leak(Box::new(recipes)));
    campaign.learned.insert("pillow".into());
    let before = told_in(&run, ids[0], Language::En);
    assert!(
        before.ends_with("You know of nothing you could craft with it."),
        "{before}"
    );
    run.mission
        .campaign
        .as_mut()
        .unwrap()
        .learned
        .insert("machete".into());
    let after = told_in(&run, ids[0], Language::En);
    assert!(
        after.ends_with("You could use it to craft: machete"),
        "{after}"
    );
    let ko = told_in(&run, ids[0], Tongue::bundled_korean());
    assert!(ko.ends_with("제작 가능한 물품: 마체테"), "{ko}");
}
