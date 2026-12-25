//! Terminal controls must only inspect an existing roll. Exercise both
//! the populated encounter and a layered outfit collected in the valley.

use super::*;
use crt_core::{Combatant, DamageType, HitResult};

fn combat_session(mut mission: Mission<'_>) -> Session<'_> {
    mission.world.enable_injuries().unwrap();
    mission.world.enable_combat().unwrap();
    Session::new(mission)
}

/// One monster with every damage type and a fragile jacket exercises page
/// boundaries and the correct physical armor ID after the original hit.
#[test]
fn typed_damage_and_armor_wear_pages_keep_the_same_attack() {
    let types: Vec<_> = DamageType::ALL
        .into_iter()
        .map(|kind| serde_json::json!({"damage_type":kind.id(),"amount":2}))
        .collect();
    let data = Catalog::from_json(&serde_json::json!([
        {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
        {"type":"terrain","id":"closed","copy-from":"floor"},
        {"type":"material","id":"fabric","chip_resist":0,"bash_resist":1,"cut_resist":1},
        {"type":"ARMOR","id":"jacket_leather","material":"fabric","material_thickness":3,"flags":["FRAGILE","OUTER"],
         "covers":["torso","head","eyes","arms","legs"],"coverage":100},
        {"type":"MONSTER","id":"mon_zombie","hp":80,"speed":100,"vision_night":4,"melee_skill":100,
         "melee_dice":5,"melee_dice_sides":1,"melee_damage":types}
    ]).to_string()).unwrap();
    let mut mission = arena_with_data(&data, 2, false, None).mission;
    // The second swing lands on the left leg and damages jacket #2.
    mission.world.seed_combat(3);
    mission.world.set_survivor(Survivor::new(&data)).unwrap();
    mission
        .world
        .place_item(Point { x: 1, y: 0 }, Item::Jacket, 1)
        .unwrap();
    let mut game = combat_session(mission);
    game.replay("dv?").unwrap();
    let log = game.mission.world.combat_report().unwrap();
    assert_eq!(log.attacks[0].damage.len(), DamageType::ALL.len());
    let event = log.armor_damage.first().expect("jacket took damage");
    assert_eq!((event.id, event.damage), (2, 2));
    let pages = game.combat_pages();
    assert!(pages >= 3);
    for lang in [Language::Ko, Language::En] {
        let tr = |ko, en| lang.text(ko, en);
        let first = frame(&game, lang);
        assert!(first.contains(tr("타격", "Bash")), "{first}");
        assert!(first.contains(tr("정신", "Psi")), "{first}");
        assert!(first.contains(tr("Q 종료", "Q quit")), "{first}");
        game.key(']').unwrap();
        let second = frame(&game, lang);
        assert!(second.contains(tr("고정", "True")), "{second}");
        assert!(second.contains(tr("명중 판정", "Attack roll")), "{second}");
        game.key(']').unwrap();
        let armor = frame(&game, lang);
        assert!(armor.contains(tr("방어구 손상", "ARMOR DAMAGE")), "{armor}");
        assert!(armor.contains("#2"), "{armor}");
        assert!(armor.contains(tr("재킷", "Jacket")), "{armor}");
        game.replay("[[").unwrap();
        assert_eq!(frame(&game, lang), first);
    }
}

fn prisoner() -> Session<'static> {
    combat_session(prison().mission)
}

/// Before the first attack, the log explains how to fight. All log navigation
/// is free and cannot alter the next roll, movement, equipment or saved actions.
#[test]
fn combat_log_is_opt_in_and_does_not_consume_game_input() {
    let mut legacy = prison();
    assert!(legacy.key('?').is_err());
    let mut game = prisoner();
    let before = crate::report(&game.mission);
    for lang in [Language::Ko, Language::En] {
        let tr = |ko, en| lang.text(ko, en);
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let screen = |session: &Session| sized_frame(session, lang, cols, rows);
            let map = screen(&game);
            assert!(map.contains(tr("? 전투", "? combat")), "{map}");
            assert!(map.contains(tr("명중+0", "Hit+0")), "{map}");
            game.replay("?[]").unwrap();
            assert_eq!(game.mode, Mode::Combat);
            assert_eq!(game.combat_pages(), 1);
            assert_eq!(game.combat_page, 0);
            let page = screen(&game);
            for label in [
                tr("직전 행동 전투 기록", "COMBAT · LAST ACTION"),
                tr("일시 정지", "PAUSED"),
                tr("공격이 없습니다.", "No attacks during the last action."),
                tr("? / Esc 닫기", "? / Esc back"),
                tr("P 저장", "P save"),
                tr("R 재시작", "R restart"),
                tr("Q 종료", "Q quit"),
            ] {
                assert!(page.contains(label), "{label}: {page}");
            }
            for key in ['s', '5', 'f', 'i', '!', '/', ';', ',', 'v', '.'] {
                assert!(game.key(key).is_err());
                assert_eq!(game.mode, Mode::Combat);
            }
            game.key('?').unwrap();
            assert_eq!(screen(&game), map);
        }
    }
    assert_eq!(before, crate::report(&game.mission));
    assert!(game.commands().is_empty());
    let mut other = prisoner();
    game.key('s').unwrap();
    other.key('s').unwrap();
    assert_eq!(crate::report(&game.mission), crate::report(&other.mission));
}

/// Find a strike followed by a counter in the same action. The two pages
/// must describe the actual rolls in order and survive a language/size change.
#[test]
fn attack_and_retaliation_share_one_log_without_losing_a_roll() {
    let mut game = prisoner();
    for _ in 0..12 {
        game.key('s').unwrap();
        if game.mission.world.combat_report().is_some_and(|log| {
            log.attacks.len() >= 2 && matches!(log.attacks[0].attacker, Combatant::Player)
        }) {
            break;
        }
    }
    let actions = game.commands().to_owned();
    let report = crate::report(&game.mission);
    let pages = game.combat_pages();
    assert!(pages >= 2);
    game.key('?').unwrap();
    for index in 0..pages {
        assert_eq!(game.combat_page, index);
        let log = game.mission.world.combat_report().unwrap();
        let attack = &log.attacks[index];
        assert_eq!(matches!(attack.attacker, Combatant::Player), index == 0);
        for lang in [Language::Ko, Language::En] {
            let tr = |ko, en| lang.text(ko, en);
            let result = match attack.result {
                HitResult::Hit => tr("명중", "Hit"),
                HitResult::Dodge => tr("회피", "Dodge"),
                HitResult::Miss => tr("빗나감", "Miss"),
                HitResult::Critical => tr("치명타", "Critical"),
            };
            for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
                let screen = sized_frame(&game, lang, cols, rows);
                for label in [
                    tr("죄수 좀비", "prisoner zombie"),
                    tr("생존자", "You"),
                    tr("[ ] 이전·다음", "[ ] previous / next"),
                    &format!("{}/{pages}", index + 1),
                    &format!("{} {}", tr("명중 판정", "Attack roll"), attack.attack_roll),
                    &format!("{} {}", tr("회피 판정", "Dodge roll"), attack.dodge_roll),
                    result,
                ] {
                    assert!(screen.contains(label), "{label}: {screen}");
                }
                if let Some(part) = attack.part {
                    assert!(screen.contains(lang.body_part(part)), "{screen}");
                }
                for row in &attack.damage {
                    let rendered = screen
                        .lines()
                        .find(|line| line.contains(lang.damage_type(row.kind)))
                        .unwrap();
                    let values: Vec<u16> = rendered
                        .split_whitespace()
                        .filter_map(|s| s.parse().ok())
                        .collect();
                    assert_eq!(values, [row.raw, row.blocked, row.dealt], "{screen}");
                }
            }
        }
        game.key(']').unwrap();
    }
    assert_eq!(game.combat_page, 0);
    game.key('[').unwrap();
    assert_eq!(game.combat_page, pages - 1);
    game.cancel();
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.combat_page, 0);
    assert_eq!(game.commands(), actions);
    assert_eq!(crate::report(&game.mission), report);
}

/// A lethal counter must be inspectable. A restart from the log must clear
/// the fatal roll and return to the original playable encounter.
#[test]
fn terminal_combat_log_is_available_after_death() {
    let mut game = prisoner();
    game.replay(&".".repeat(512)).unwrap();
    assert_eq!(game.mission.phase, Phase::Dead);
    let actions = game.commands().to_owned();
    game.key('?').unwrap();
    for lang in [Language::Ko, Language::En] {
        let page = frame(&game, lang);
        assert!(
            page.contains(lang.text("사망했습니다", "You died")),
            "{page}"
        );
        assert!(
            page.contains(lang.text("명중 판정", "Attack roll")),
            "{page}"
        );
        assert!(!page.contains(lang.text("F 치료", "F treat")));
    }
    assert_eq!(game.commands(), actions);
    game.key('r').unwrap();
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.combat_page, 0);
    assert_eq!(game.mission.phase, Phase::Exploring);
    assert!(game.commands().is_empty());
}

/// A regular shirt, outer jacket and skintight vest can all protect the
/// torso. Check the actual IDs from the carried list and the three shortcuts.
#[test]
fn inventory_distinguishes_three_worn_layers_from_spares() {
    let data = crate::tests::catalog();
    let mission = Mission::valley(
        data,
        42,
        Some(Survivor::new(data)),
        Some("striped_shirt"),
        Default::default(),
    )
    .unwrap();
    let mut game = combat_session(mission);
    game.replay("w=sdvdx").unwrap();
    let worn: Vec<_> = game.mission.world.worn_armor_ids().collect();
    assert_eq!(worn.len(), 3);
    for lang in [Language::Ko, Language::En] {
        let tr = |ko, en| lang.text(ko, en);
        let map = frame(&game, lang);
        assert!(map.contains(tr("착용 3", "Worn 3")), "{map}");
        assert!(map.contains(tr("? 전투", "? log")), "{map}");
        game.replay("i").unwrap();
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let bag = sized_frame(&game, lang, cols, rows);
            for label in [
                tr("일반", "Regular"),
                tr("겉옷", "Outer"),
                tr("속옷", "Underwear"),
                tr("V  벗기", "V  Take off"),
                tr("X  벗기", "X  Take off"),
                tr("Q 종료", "Q quit"),
            ] {
                assert!(bag.contains(label), "{label}: {bag}");
            }
        }
        game.key('i').unwrap();
        for &id in &worn {
            game.replay(&format!(";{id}")).unwrap();
            let item = frame(&game, lang);
            for label in [
                tr("E 벗기", "E take off"),
                tr("손상 0/", "Wear 0/"),
                tr("타격", "Bash"),
                tr("절단", "Cut"),
                tr("관통", "Stab"),
            ] {
                assert!(item.contains(label), "{label}: {item}");
            }
            game.cancel();
        }
    }
}

/// A miss costs time but must not print a zero-damage hit. A critical strike
/// keeps its own label on the map and in the paused combat log.
#[test]
fn miss_and_critical_feedback_follow_the_actual_roll() {
    let base = prison().mission;
    for (seed, result, ko, en) in [
        (6, HitResult::Miss, "빗나감", "Miss"),
        (11, HitResult::Critical, "치명타", "Critical"),
    ] {
        let mut start = base.clone();
        start.world.seed_combat(seed);
        let mut game = combat_session(start);
        game.key('s').unwrap();
        let log = game.mission.world.combat_report().unwrap();
        assert_eq!(log.attacks[0].result, result);
        assert!(game.mission.world.elapsed_moves() > 0);
        assert_eq!(game.commands(), "s");
        for lang in [Language::Ko, Language::En] {
            let map = frame(&game, lang);
            let label = lang.text(ko, en);
            assert!(map.contains(label) && !map.contains("-0 HP"), "{map}");
            game.key('?').unwrap();
            let page = frame(&game, lang);
            assert!(page.contains(label), "{page}");
            assert_eq!(
                page.contains(lang.text("피해 없음", "No damage.")),
                result == HitResult::Miss
            );
            game.key('?').unwrap();
            assert_eq!(frame(&game, lang), map);
        }
    }
}

/// Contact defenses have no hit roll. A shock from the bare-handed strike
/// should use its own page for each affected arm, with no synthetic zero rolls.
#[test]
fn contact_retaliation_identifies_both_arms_and_electricity() {
    let data = Catalog::from_json(r#"[
        {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
        {"type":"terrain","id":"closed","copy-from":"floor"},
        {"type":"MONSTER","id":"mon_zombie","hp":80,"speed":100,"vision_night":4,
         "melee_dice":5,"melee_dice_sides":1,"special_when_hit":["ZAPBACK",100]}
    ]"#).unwrap();
    let mut mission = arena_with_data(&data, 1, false, None).mission;
    mission.world.set_survivor(Survivor::new(&data)).unwrap();
    let mut game = combat_session(mission);
    game.replay("d?").unwrap();
    assert_eq!(game.combat_pages(), 3);
    for part in [BodyPart::ArmL, BodyPart::ArmR] {
        game.key(']').unwrap();
        for lang in [Language::Ko, Language::En] {
            let page = frame(&game, lang);
            assert!(
                page.contains(lang.text("접촉 반격", "Contact retaliation")),
                "{page}"
            );
            assert!(page.contains(lang.body_part(part)), "{page}");
            assert!(page.contains(lang.text("전기", "Electric")), "{page}");
            assert!(!page.contains(lang.text("명중 판정", "Attack roll")));
        }
    }
}

/// A multi-byte name must not crowd the defender or outcome off the screen.
/// Start with a shattered leg and inspect an incoming strike at both sizes.
#[test]
fn long_names_keep_the_defender_and_result_visible_when_badly_hurt() {
    let data = Catalog::from_json(r#"[
        {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
        {"type":"terrain","id":"closed","copy-from":"floor"},
        {"type":"MONSTER","id":"long","name":"오랫동안 지하 연구소에 갇혀 있던 방호복 차림의 변이 생존자 in a battered suit",
         "symbol":"M","speed":100,"hp":80,"vision_night":3,"aggression":100,"morale":100,
         "melee_skill":100,"melee_dice":1,"melee_dice_sides":1}
    ]"#).unwrap();
    let mut mission = arena_with_data(&data, 34, false, None).mission;
    mission.world.set_survivor(Survivor::new(&data)).unwrap();
    mission
        .world
        .spawn_monster(Point { x: 1, y: 0 }, "long")
        .unwrap();
    let mut game = combat_session(mission);
    game.mission
        .world
        .injure_with(BodyPart::LegR, u16::MAX, crt_core::InjuryKind::Cut)
        .unwrap();
    game.key('.').unwrap();
    for lang in [Language::Ko, Language::En] {
        let tr = |ko, en| lang.text(ko, en);
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let map = sized_frame(&game, lang, cols, rows);
            assert!(map.contains(tr("골절 1", "Break 1")), "{map}");
            game.key('?').unwrap();
            let panel = sized_frame(&game, lang, cols, rows);
            let row = panel
                .lines()
                .find(|line| line.contains(" → "))
                .expect("attack heading");
            assert!(row.contains("오랫동안") && row.contains('…'), "{panel}");
            assert!(row.contains(tr("→ 생존자", "→ You")), "{panel}");
            assert!(row.contains(tr("명중", "Hit")), "{panel}");
            assert!(panel.contains(tr("Q 종료", "Q quit")), "{panel}");
            game.key('?').unwrap();
            assert_eq!(sized_frame(&game, lang, cols, rows), map);
        }
    }
}

/// Three blows wear and then destroy the riot shield in the imported demo.
/// Check the same physical block on the narrow map and both combat pages.
#[test]
fn shield_wear_does_not_truncate_the_block_on_the_map() {
    use crate::mission::Start;
    use crt_core::{BnSave, WeaponWear};
    use serde_json::json;
    use std::fs;

    let (data, maps) = populated_catalog();
    let dir = std::env::temp_dir().join(format!("crt-shield-log-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::create_dir_all(dir.join("maps/0.0.0")).unwrap();
    let path = dir.join("test.sav");
    let disabled = json!({"enabled":false,"cooldown":0});
    let native = json!({"turn":43200,"player":{
        "name":"Explorer","id":1,"abs_pos":[2,2,0],"str_max":8,"dex_max":8,
        "int_max":8,"per_max":8,"stamina":8000,"skills":{"melee":{"level":10}},
        "worn":[{"typeid":"shield_riot","damaged":2000,"item_vars":{"lateral":"2"}}]
    },"active_monsters":[{"typeid":"mon_zombie","pos_abs":[3,2,0],"hp":41,"speed":100,
        "special_attacks":{"GRAB":disabled,"bite":disabled,"scratch":disabled}}]});
    fs::write(&path, format!("# version 30\n{native}")).unwrap();
    fs::write(
        dir.join("maps/0.0.0/0.0.0.map"),
        json!([{"version":30,"coordinates":[0,0,0],"terrain":[["t_floor",144]]}]).to_string(),
    )
    .unwrap();
    let save = BnSave::load_world(&path, data);
    fs::remove_dir_all(dir).unwrap();
    let save = save.unwrap();
    let start = Start {
        campaign: true,
        seed: Some(42),
        bn_import: Some(&save),
        weapon_wear: WeaponWear::Always,
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    for (part, prevented, wear) in [
        (BodyPart::Torso, 5, Some(3)),
        (BodyPart::ArmR, 4, Some(4)),
        (BodyPart::LegL, 8, None),
    ] {
        game.key('.').unwrap();
        for lang in [Language::Ko, Language::En] {
            let target = lang.body_part(part);
            let amount = format!("#1 {} {prevented} {target}", lang.text("막음", "blocked"));
            let (warning, state) = match wear {
                Some(n) => (
                    lang.text("방어구 손상", "Armor wear"),
                    format!("{} {n}", lang.text("손상", "Wear")),
                ),
                None => (
                    lang.text("방어구 파괴", "Armor destroyed"),
                    lang.text("파괴", "Destroyed").to_owned(),
                ),
            };
            let item = format!("#1   {state}   {}", lang.text("진압 방패", "riot shield"));
            for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
                let screen = |s: &Session| sized_frame(s, lang, cols, rows);
                let map = screen(&game);
                assert!(
                    map.lines()
                        .any(|l| l.contains(&amount) && l.contains(warning)),
                    "{map}"
                );
                game.key('?').unwrap();
                let attack = screen(&game);
                assert!(
                    attack.contains(target)
                        && attack.contains(&format!("{prevented}  #1  shield_riot")),
                    "{attack}"
                );
                game.key(']').unwrap();
                let armor = screen(&game);
                assert!(armor.contains(&item), "{armor}");
                for page in [attack, armor] {
                    assert!(page.ends_with(lang.text("Q 종료", "Q quit")), "{page}");
                }
                game.key('?').unwrap();
                assert_eq!(screen(&game), map);
            }
        }
    }
}

/// A follower hits a zombie while the survivor only waits. The line under the
/// map must name both of them, or it reads like a blow of the survivor. Import
/// the three side by side, press the wait key and read the narrow and the
/// common screen in both languages. The blow kills the zombie, or its own
/// attack on the follower would be the last one.
#[test]
fn a_fight_of_a_follower_is_not_shown_as_the_survivors() {
    use crate::mission::Start;
    use crt_core::BnSave;
    use serde_json::json;
    use std::fs;

    let (data, maps) = populated_catalog();
    let dir = std::env::temp_dir().join(format!("crt-follower-blow-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::create_dir_all(dir.join("maps/0.0.0")).unwrap();
    let path = dir.join("test.sav");
    let native = json!({"turn":43200,"player":{"name":"Explorer","id":1,"abs_pos":[2,2,0],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000},
        "active_monsters":[{"typeid":"mon_zombie","pos_abs":[4,3,0],"hp":1,"speed":100}]});
    fs::write(&path, format!("# version 30\n{native}")).unwrap();
    fs::write(
        dir.join("maps/0.0.0/0.0.0.map"),
        json!([{"version":30,"coordinates":[0,0,0],"terrain":[["t_floor",144]]}]).to_string(),
    )
    .unwrap();
    let region = json!({"layers":vec![json!([["field",32400]]);21],
        "npcs":[{"name":"Neighbor","id":2,"abs_pos":[3,3,0],"my_fac":"no_faction",
            "myclass":"NC_SCAVENGER","attitude":3,"str_max":9,"inv":[],
            "chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR"},
            "body":{"torso":{"hp_cur":80,"hp_max":87}}}]});
    fs::write(dir.join("o.0.0"), format!("# version 30\n{region}")).unwrap();
    let save = BnSave::load_world(&path, data);
    fs::remove_dir_all(dir).unwrap();
    let save = save.unwrap();
    let start = Start {
        campaign: true,
        seed: Some(42),
        bn_import: Some(&save),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    // The resident rolls to hit, so the 1 HP zombie may dodge or answer first.
    let last = (0..10)
        .find_map(|_| {
            game.key('.').unwrap();
            let last = game.mission.world.combat_report()?.attacks.last()?.clone();
            (matches!(last.attacker, Combatant::Resident(_))
                && matches!(last.defender, Combatant::Monster(_)))
            .then_some(last)
        })
        .expect("resident hits the zombie");
    assert!(matches!(last.attacker, Combatant::Resident(_)), "{last:?}");
    assert!(matches!(last.defender, Combatant::Monster(_)), "{last:?}");
    for lang in [Language::Ko, Language::En] {
        let sides = format!("Neighbor → {}", lang.text("좀비", "Zombie"));
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let map = sized_frame(&game, lang, cols, rows);
            assert!(
                map.lines().any(|line| {
                    line.contains(lang.text("주민 싸움", "Resident fight")) && line.contains(&sides)
                }),
                "{sides} missing in {map}"
            );
        }
    }
}

/// A campaign with the natural body whose two traits strike at each blow.
fn horned(data: &Catalog, seed: u64) -> Session<'_> {
    let mut mission = arena_with_data(data, 1, false, None).mission;
    let world = &mut mission.world;
    world.set_survivor(Survivor::new(data)).unwrap();
    world.seed_combat(seed);
    world.enable_wave(crt_core::Wave::CURRENT).unwrap();
    world.enable_injuries().unwrap();
    world.enable_mutations(&["tusks", "zapper"]).unwrap();
    world.enable_combat().unwrap();
    Session::new(mission)
}

/// What: the log page and the map message of natural attacks. Why: a player
/// must see which extra strike did what, in both languages and at both sizes.
/// How: strike with two sure attacks, one with a known and one with an unknown
/// text, then read the message and the pages.
#[test]
fn natural_attacks_have_their_own_pages_and_names() {
    let attack = |text: &str, amount: u8| {
        serde_json::json!({"attack_text_u":text,"attack_text_npc":"%1$s %2$s","chance":1,
            "base_damage":{"damage_type":"bash","amount":amount}})
    };
    let data = Catalog::from_json(&serde_json::json!([
        {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
        {"type":"terrain","id":"closed","copy-from":"floor"},
        {"type":"mutation","id":"tusks","attacks":attack("You gore %s with your tusks", 7)},
        {"type":"mutation","id":"zapper","attacks":attack("You zap %s", 5)},
        {"type":"MONSTER","id":"mon_zombie","hp":500,"speed":100,"vision_night":4,
         "melee_dice":1,"melee_dice_sides":1}
    ]).to_string()).unwrap();
    let mut game = (0..200)
        .find_map(|seed| {
            let mut game = horned(&data, seed);
            game.key('d').unwrap();
            let log = game.mission.world.combat_report()?;
            let landed = log
                .attacks
                .iter()
                .take(3)
                .all(|a| a.result == HitResult::Hit);
            landed.then_some(game)
        })
        .expect("three hits");
    for lang in [Language::Ko, Language::En] {
        let tr = |ko, en| lang.text(ko, en);
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let map = sized_frame(&game, lang, cols, rows);
            assert!(map.contains(tr("변이 +12", "Natural +12")), "{map}");
        }
    }
    game.key('?').unwrap();
    for lang in [Language::Ko, Language::En] {
        let tr = |ko, en| lang.text(ko, en);
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let first = sized_frame(&game, lang, cols, rows);
            for label in [
                tr("변이 공격", "Natural attack"),
                tr("엄니 들이받기", "Tusks"),
                tr("명중 판정", "Attack roll"),
                tr("타격", "Bash"),
            ] {
                assert!(first.contains(label), "{label}: {first}");
            }
            game.key(']').unwrap();
            let second = sized_frame(&game, lang, cols, rows);
            assert!(second.contains("You zap "), "{second}");
            assert!(!second.contains("%s"), "{second}");
            game.key(']').unwrap();
            let blow = sized_frame(&game, lang, cols, rows);
            assert!(!blow.contains(tr("변이 공격", "Natural attack")), "{blow}");
            game.replay("[[").unwrap();
        }
    }
}

/// What: the names of the shipped attack texts. Why: a new text in the data
/// would show in English in the Korean game. How: read every `attack_text_u`
/// of the data and the bundled mods.
#[test]
fn every_shipped_attack_text_has_a_name() {
    let mut folders = vec![std::path::PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../data"
    ))];
    let mut found = 0;
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            for part in text.split("\"attack_text_u\"").skip(1) {
                let Some(value) = part.split('"').nth(1) else {
                    continue;
                };
                let name = crate::view::natural::name(Language::Ko, value, "X");
                assert!(!name.contains('X'), "{value} in {path:?}");
                found += 1;
            }
        }
    }
    assert!(found >= 36, "{found}");
}

/// Two factions beside a survivor whom only the brawlers care about.
fn faction_catalog() -> Catalog {
    let beast = |id: &str, name: &str, faction: &str, aggression: i32| {
        serde_json::json!({
            "type":"MONSTER","id":id,"name":name,"default_faction":faction,"hp":200,"speed":100,
            "attack_cost":100,"aggression":aggression,"morale":100,"vision_day":40,
            "vision_night":40,"melee_skill":50,"melee_dice":4,"melee_dice_sides":1,
            "volume":"62500 ml","flags":["SEES"]
        })
    };
    let data = serde_json::json!([
        {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
        {"type":"terrain","id":"closed","copy-from":"floor"},
        {"type":"MONSTER_FACTION","name":"roaches","hate":"prey"},
        beast("roach", "giant cockroach", "roaches", -5),
        beast("long", "monstrously overgrown armored cockroach", "roaches", -5),
        beast("zombie", "zombie", "prey", -5),
        beast("angry", "brawler", "brawlers", 100),
    ]);
    Catalog::from_json(&data.to_string()).unwrap()
}

/// The survivor is at (0, 0) of the arena.
fn faction_session<'a>(data: &'a Catalog, monsters: &[(&str, u16)]) -> Session<'a> {
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows":vec![".".repeat(40); 14],"fill_ter":"floor"
    }))
    .unwrap();
    let mut mission = arena(39, false, None).mission;
    let mut world = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    world.enable_wave(crt_core::Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world.enable_lifecycle(42).unwrap();
    for &(id, x) in monsters {
        world.spawn_monster(Point { x, y: 0 }, id).unwrap();
    }
    mission.world = world;
    Session::new(mission)
}

/// A blow between monsters is named as such, so it does not read like an
/// attack of the survivor. Long names are cut and the damage stays at both
/// sizes. An attack on the survivor takes the line from it.
#[test]
fn a_fight_between_monsters_has_its_own_summary() {
    let data = faction_catalog();
    for (hunter, name) in [("roach", "giant cockroach"), ("long", "monstrously")] {
        let mut game = faction_session(&data, &[(hunter, 5), ("zombie", 6)]);
        game.mission.world.advance_time(100).unwrap();
        for lang in [Language::Ko, Language::En] {
            for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
                let shown = sized_frame(&game, lang, cols, rows);
                let head = lang.text("몬스터끼리 싸움 1", "Monsters fighting 1");
                let line = shown.lines().find(|l| l.contains(head));
                let line = line.unwrap_or_else(|| panic!("{shown}"));
                assert!(line.contains('→'), "{line}");
                assert!(line.contains(lang.text("타격 4", "Bash 4")), "{line}");
                assert!(cols < 80 || line.contains(name), "{line}");
            }
        }
    }
    let mut game = faction_session(&data, &[("angry", 1), ("roach", 5), ("zombie", 6)]);
    game.mission.world.advance_time(100).unwrap();
    let log = game.mission.world.combat_report().unwrap();
    assert_eq!(log.attacks.len(), 2);
    for lang in [Language::Ko, Language::En] {
        let shown = frame(&game, lang);
        assert!(
            shown.contains(lang.text("공격 횟수 1", "Attacks 1")),
            "{shown}"
        );
        assert!(
            !shown.contains(lang.text("몬스터끼리", "Monsters fighting")),
            "{shown}"
        );
    }
}

/// A blow between a monster and a resident shows `주민 싸움` / `Resident fight`
/// with both names shortened to fit 56x21 and 80x24 while preserving arrow,
/// damage type, and number.
#[test]
fn resident_fight_summary_fits_both_sizes_and_languages() {
    let beast = |id: &str, name: &str| {
        serde_json::json!({
            "type":"MONSTER","id":id,"name":name,"default_faction":"roaches","hp":200,"speed":100,
            "attack_cost":100,"aggression":100,"morale":100,"vision_day":40,
            "vision_night":40,"melee_skill":50,"melee_dice":4,"melee_dice_sides":1,
            "volume":"62500 ml","flags":["SEES"]
        })
    };
    let data = Catalog::from_json(
        &serde_json::json!([
            {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"terrain","id":"closed","copy-from":"floor"},
            beast("roach", "giant cockroach"),
        ])
        .to_string(),
    )
    .unwrap();
    let comm = crt_core::community::CommunityCatalog::from_json(
        &serde_json::json!([
            {"type": "faction", "id": "human_fac", "name": "Humans", "likes_u": 0, "respects_u": 0},
            {"type": "npc_class", "id": "guard_class", "name": "Security", "job_description": "g",
                "bonus_dex": -8},
            {"type": "npc", "id": "guard", "name_unique": "security guard", "class": "guard_class",
                "faction": "human_fac"},
            {"type": "npc", "id": "long_guard", "name_unique": "extraordinarily long security guard",
                "class": "guard_class", "faction": "human_fac"},
        ])
        .to_string(),
    )
    .unwrap();
    for (tpl, name) in [
        ("guard", "security guard"),
        ("long_guard", "extraordinarily"),
    ] {
        let mut game = faction_session(&data, &[("roach", 5)]);
        game.mission.world.enable_community(&comm).unwrap();
        game.mission
            .world
            .spawn_npc(tpl, Point { x: 6, y: 0 })
            .unwrap();
        game.mission.world.advance_time(100).unwrap();
        for lang in [Language::Ko, Language::En] {
            for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
                let shown = sized_frame(&game, lang, cols, rows);
                let head = lang.text("주민 싸움", "Resident fight");
                let line = shown
                    .lines()
                    .find(|l| l.contains(head))
                    .unwrap_or_else(|| panic!("{shown}"));
                assert!(line.contains('→'), "{line}");
                assert!(line.contains(lang.text("타격", "Bash")), "{line}");
                assert!(line.contains('4'), "{line}");
                assert!(line.width() <= usize::from(cols), "{line}");
                assert!(cols < 80 || line.contains("giant cockroach"), "{line}");
                assert!(cols < 80 || line.contains(name), "{line}");
            }
        }
    }
}

/// A contact blow that inflicts an effect puts the translated effect name
/// after the lost HP and before the attacker in the message log, with no raw
/// BN id leaking, in both languages at 56x21 and 80x24.
#[test]
fn contact_blow_names_effects_in_message_log() {
    let data = Catalog::from_json(&serde_json::json!([
        {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT","FLAT"]},
        {"type":"terrain","id":"closed","copy-from":"floor"},
        {"type":"effect_type","id":"venom_dmg","name":["Poisoned Wound"],
         "max_duration":"37 m 30 s","max_intensity":125,"int_dur_factor":"18 s"},
        {"type":"effect_type","id":"poison","name":["Poisoned"],"max_duration":"30 m"},
        {"type":"effect_type","id":"slimed","name":["Slimed"]},
        {"type":"MONSTER","id":"mon_centipede_small","name":"centipede","hp":15,"speed":115,"vision_night":6,
         "aggression":100,"morale":100,"melee_skill":5,"melee_dice":2,"melee_dice_sides":6,"flags":["SEES"],
         "special_attacks":[{"type":"bite","cooldown":10,"move_cost":115,
                             "damage_max_instance":[{"damage_type":"stab","amount":2,"armor_penetration":8}],
                             "min_mul":3,"max_mul":5.4,
                             "effects":[{"id":"venom_dmg","duration":250,"affect_hit_bp":true}]}]},
        {"type":"MONSTER","id":"triple","name":"small centipede","hp":15,"speed":115,"vision_night":6,
         "aggression":100,"morale":100,"melee_skill":5,"melee_dice":2,"melee_dice_sides":6,"flags":["SEES"],
         "special_attacks":[{"type":"bite","cooldown":10,"move_cost":100,
                             "damage_max_instance":[{"damage_type":"stab","amount":6}],
                             "effects":[{"id":"venom_dmg","duration":250,"affect_hit_bp":true},
                                        {"id":"poison","duration":180},
                                        {"id":"slimed","duration":40}]}]}
    ]).to_string()).unwrap();
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows": vec![".".repeat(12); 5],
        "fill_ter": "floor"
    }))
    .unwrap();
    for (monster, ids) in [
        ("mon_centipede_small", vec!["venom_dmg"]),
        ("triple", vec!["venom_dmg", "poison", "slimed"]),
    ] {
        let mut hit_session = None;
        for seed in 1..=60 {
            let mut mission = arena(11, false, None).mission;
            let mut world = World::new(spec.build(&data).unwrap(), Point { x: 2, y: 2 }).unwrap();
            world.enable_wave(crt_core::Wave::CURRENT).unwrap();
            world.set_survivor(Survivor::new(&data)).unwrap();
            world.enable_injuries().unwrap();
            world.seed_combat(seed);
            world.enable_combat().unwrap();
            world.enable_monster_tactics().unwrap();
            world.enable_advanced_tactics().unwrap();
            world.enable_combat_effects().unwrap();
            world.enable_needs().unwrap();
            world.enable_disease_progression().unwrap();
            world.enable_parasites().unwrap();
            world
                .enable_environment(crt_core::Calendar::default(), seed)
                .unwrap();
            world.enable_lifecycle(seed).unwrap();
            world.spawn_monster(Point { x: 3, y: 2 }, monster).unwrap();
            mission.world = world;
            let mut s = Session::new(mission);
            s.key('.').unwrap();
            if s.mission.world.combat_report().is_some_and(|log| {
                log.attacks
                    .iter()
                    .any(|a| ids.iter().all(|id| a.effects.iter().any(|e| e == id)))
            }) {
                hit_session = Some(s);
                break;
            }
        }
        let game = hit_session.unwrap_or_else(|| panic!("{monster} hit with {ids:?}"));
        let news = crate::view::messages::news(&game, true, false);
        for lang in [Language::Ko, Language::En] {
            let first = lang.text("독에 부은 상처", "Poisoned Wound");
            let line = news
                .iter()
                .map(|m| m.text(lang))
                .find(|t| t.contains(first))
                .unwrap_or_else(|| panic!("missing {first} in {news:?}"));
            let hp_pos = line.find("HP").expect("HP in blow line");
            let mut last_pos = hp_pos;
            for id in &ids {
                assert!(!line.contains(id), "leaked {id} in {line}");
                let word = crate::view::effects::name(lang, id, 1);
                let rel = line[last_pos..]
                    .find(word)
                    .unwrap_or_else(|| panic!("missing {word} after {last_pos} in {line}"));
                last_pos += rel + word.len();
            }
            for cols in [MIN_COLS, 80] {
                let fitted = fit_name(line, (cols - 2).into());
                assert!(
                    fitted.contains(first) || cols == MIN_COLS && ids.len() > 1,
                    "{fitted}"
                );
            }
        }
    }
}

/// What: unseen monster-vs-monster gunfire and melee behind an opaque wall
/// record no combat report and leak nothing to the HUD, while melee still
/// cleans up safely without panicking in `forget_attack`.
/// Why: matches BN FoW gating (`#44` P0-1, live repro `#66` #2).
/// How: place a `t_wall` column separating the survivor from a shooter bot and
/// zombie (and separately a melee roach and zombie), wait turns, and verify
/// `combat_report()` is `None` and the HUD omits monster-fighting summaries.
#[test]
fn unseen_monster_fight_hides_report_and_handles_unseen_melee() {
    let data = Catalog::from_json(
        &serde_json::json!([
            {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"terrain","id":"wall","name":"wall","symbol":"#","move_cost":0,"flags":["NOITEM"]},
            {"type":"AMMO","id":"556","ammo_type":"556","weight":"10 g","volume":"1 ml","count":100,
                "damage":{"damage_type":"bullet","amount":39}},
            {"type":"GUN","id":"bot_rifle","weight":"2 kg","volume":"2 L","ammo":"556",
                "clip_size":100,"skill":"rifle","range":10,"dispersion":100,"recoil":0,"reload":100},
            {"type":"MONSTER_FACTION","name":"bots","hate":"prey"},
            {"type":"MONSTER_FACTION","name":"roaches","hate":"prey"},
            {"type":"MONSTER","id":"secubot","name":"secubot","default_faction":"bots","hp":200,
                "speed":100,"aggression":100,"morale":100,"vision_day":20,"vision_night":20,
                "melee_skill":10,"melee_dice":1,"melee_dice_sides":1,"flags":["SEES"],
                "starting_ammo":{"556":20},
                "special_attacks":[{"type":"gun","cooldown":1,"gun_type":"bot_rifle","ammo_type":"556",
                    "ranges":[[0,10,"DEFAULT"]],"targeting_cost":0}]},
            {"type":"MONSTER","id":"roach","name":"giant cockroach","default_faction":"roaches",
                "hp":200,"speed":100,"attack_cost":100,"aggression":100,"morale":100,
                "vision_day":20,"vision_night":20,"melee_skill":50,"melee_dice":4,
                "melee_dice_sides":1,"volume":"62500 ml","flags":["SEES"]},
            {"type":"MONSTER","id":"zombie","name":"zombie","default_faction":"prey","hp":200,
                "speed":100,"aggression":-5,"morale":100,"vision_day":20,"vision_night":20,
                "melee_dice":1,"melee_dice_sides":1,"volume":"62500 ml","flags":["SEES"]}
        ])
        .to_string(),
    )
    .unwrap();
    let mut rows = vec![".".repeat(16); 9];
    for row in &mut rows {
        row.replace_range(6..7, "#");
    }
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows": rows,
        "fill_ter": "floor",
        "terrain": { ".": "floor", "#": "wall" }
    }))
    .unwrap();
    for (hunter, hx, zx) in [("secubot", 8, 10), ("roach", 8, 9)] {
        let mut mission = arena(15, false, None).mission;
        let mut world = World::new(spec.build(&data).unwrap(), Point { x: 4, y: 4 }).unwrap();
        world.enable_wave(crt_core::Wave::CURRENT).unwrap();
        world.set_survivor(Survivor::new(&data)).unwrap();
        world.enable_injuries().unwrap();
        world.enable_combat().unwrap();
        world.enable_ranged().unwrap();
        world.enable_monster_tactics().unwrap();
        world.enable_advanced_tactics().unwrap();
        world.enable_combat_effects().unwrap();
        world.enable_weapon_attacks().unwrap();
        world.enable_monster_guns().unwrap();
        world.enable_lifecycle(42).unwrap();
        world.spawn_monster(Point { x: hx, y: 4 }, hunter).unwrap();
        world
            .spawn_monster(Point { x: zx, y: 4 }, "zombie")
            .unwrap();
        let before_hp = world.monsters()[1].hp;
        mission.world = world;
        let mut s = Session::new(mission);
        for _ in 0..6 {
            s.key('.').unwrap();
            assert!(
                s.mission.world.combat_report().is_none(),
                "{hunter} leaked report: {:?}",
                s.mission.world.combat_report()
            );
            for lang in [Language::Ko, Language::En] {
                for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
                    let shown = sized_frame(&s, lang, cols, rows);
                    assert!(
                        !shown.contains(lang.text("몬스터끼리", "Monsters fighting")),
                        "{hunter}\n{shown}"
                    );
                }
            }
        }
        assert!(
            s.mission.world.monsters().get(1).map_or(0, |m| m.hp) < before_hp,
            "{hunter} never actually attacked behind the wall"
        );
    }
}
