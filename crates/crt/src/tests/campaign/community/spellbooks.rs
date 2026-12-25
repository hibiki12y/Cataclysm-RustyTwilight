//! Spell books and NPCs can grant the same class. Cast the spell selected
//! by real menu keys and compare checkpoints before and after the new rules.
use super::spell_training::{magic_data, powers, reload, with_activity};
use super::style_training::panel;
use super::*;
use crate::controls::{BookLesson, PowersMenu};
use crate::mission::CampaignRules::{self, BookSpellClasses, SpellTraining};
use serde_json::{json, Value};

fn student(rules: CampaignRules, item: Option<&str>) -> Session<'static> {
    let (data, maps) = magic_data();
    Session::new(
        Start {
            seed: Some(42),
            campaign: true,
            campaign_rules: rules,
            survivor: Some(Survivor::new(data)),
            shelter_item: item,
            powers: powers(),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    )
}

fn selected(run: &Session) -> Value {
    run.powers.info(&run.mission.world)
}

fn order(run: &Session<'static>) -> Vec<&'static str> {
    PowersMenu::spells(&run.mission.world)
        .map(|(spell, _)| spell.id.as_str())
        .collect()
}

fn read(run: &mut Session, spell: &str) {
    let index = PowersMenu::lessons(&run.mission.world)
        .iter()
        .position(|row| matches!(row, BookLesson::Manual { spell: id, .. } if *id == spell))
        .unwrap();
    run.replay(&format!("0m{}.", index + 1)).unwrap();
}

/// The introductory pamphlet must leave 0s; on Magic Missile. A second
/// selection checks both bonus rows and their labels after a reload.
#[test]
fn book_spell_classes_ui_keeps_the_original_missile_and_bonus_rows() {
    let mut old = student(SpellTraining, None);
    let mut run = student(BookSpellClasses, None);
    for s in [&mut old, &mut run] {
        s.replay("w0m.saeddvag>0s;").unwrap();
        let info = selected(s);
        assert_eq!(info["spell"], "magic_missile");
        assert_eq!(info["preview"]["cost"], 90);
        assert!(info.get("class_bonus").is_none());
        panel(
            s,
            &[("> 1   Lv 0  Magic Missile", "> 1   Lv 0  Magic Missile")],
        );
    }
    assert_eq!(order(&old), ["magic_missile"]);
    assert_eq!(
        order(&run),
        ["magic_missile", "create_rune_magus", "crystallize_mana"]
    );
    assert_eq!(selected(&old)["preview"], selected(&run)["preview"]);
    let mut run = reload(&run);
    for (id, display) in [
        ("create_rune_magus", "Magus Rune"),
        ("crystallize_mana", "Crystallize Mana"),
    ] {
        run.key('j').unwrap();
        run = reload(&run);
        assert_eq!(selected(&run)["spell"], id);
        assert_eq!(selected(&run)["class_bonus"], true);
        panel(
            &run,
            &[
                ("클래스 보너스", "Class bonus"),
                (display, display),
                ("Q 종료", "Q quit"),
            ],
        );
    }
    run.replay("j;.0s;.0s;.").unwrap();
    let run = reload(&run);
    assert_eq!(
        run.mission
            .world
            .spell_progress("magic_missile")
            .unwrap()
            .xp,
        4881
    );
    let mut replay = student(BookSpellClasses, None);
    replay.replay(run.commands()).unwrap();
    assert_eq!(crate::report(&replay.mission), crate::report(&run.mission));
}

/// Exercise both ground aiming and a self-targeted summon. The selected
/// spell, cost and target must survive a save before the cast in each case.
#[test]
fn book_spell_classes_ui_keeps_ground_aim_and_summons() {
    for (book, input, spell, cost) in [
        ("pyro", "w0m3.0m3.0sl", "burning_hands", 300),
        (
            "spell_scroll_summon_cats",
            "w0m.0s.0s.0s",
            "summon_cats",
            265,
        ),
    ] {
        let mut run = student(BookSpellClasses, Some(book));
        run.replay(input).unwrap();
        let mut run = reload(&run);
        let info = selected(&run);
        assert_eq!(info["spell"], spell);
        assert_eq!(info["preview"]["cost"], cost);
        if spell == "burning_hands" {
            assert_eq!(info["aim"], info["preview"]["target"]);
            panel(&run, &[("좌우상하", "left/right/up/down")]);
        } else {
            assert_eq!(info["product"], "mon_cat");
        }
        run.key('.').unwrap();
        let run = reload(&run);
        let mut replay = student(BookSpellClasses, Some(book));
        replay.replay(run.commands()).unwrap();
        assert_eq!(crate::report(&replay.mission), crate::report(&run.mission));
    }
}

/// A book can teach Crystallize Mana before a class supplies it. Two
/// different classes also share that grant. Neither case may duplicate it.
#[test]
fn book_spell_classes_ui_preserves_direct_study_and_shared_grants() {
    let mut direct = student(BookSpellClasses, Some("spell_scroll_crystallize_mana"));
    direct.replay("w0m.").unwrap();
    assert_eq!(order(&direct), ["crystallize_mana"]);
    read(&mut direct, "magic_missile");
    direct.replay("0s").unwrap();
    let direct = reload(&direct);
    assert_eq!(
        order(&direct),
        ["crystallize_mana", "magic_missile", "create_rune_magus"]
    );
    assert!(selected(&direct).get("class_bonus").is_none());

    let mut both = student(BookSpellClasses, Some("druid_spellbook"));
    both.replay("w0m2.").unwrap();
    read(&mut both, "magic_missile");
    both.replay("0s5").unwrap();
    let both = reload(&both);
    assert_eq!(
        order(&both),
        [
            "druid_veggrasp",
            "magic_missile",
            "create_rune_druid",
            "create_rune_magus",
            "crystallize_mana",
        ]
    );
    assert_eq!(selected(&both)["class_bonus"], true);
    assert_eq!(
        crate::report(&both.mission)["powers"]["magic"]["classes"],
        json!(["DRUID", "MAGUS"])
    );
}

/// An imported spell keeps its own slot when a tutor grants its class.
/// The same lesson under the old rules keeps the original ID order.
#[test]
fn book_spell_classes_ui_keeps_starting_spells_and_legacy_teacher_order() {
    for (rules, crystal) in [
        (SpellTraining, false),
        (BookSpellClasses, false),
        (BookSpellClasses, true),
    ] {
        let mut run = with_activity(rules, 500, |player| {
            if crystal {
                player["magic"]["spellbook"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"id":"crystallize_mana", "xp":0}));
            }
            player["activity"] = json!({
                "type":"ACT_TRAIN", "index":2, "name":"phase_door", "actor":null,
                "moves_total":1_080_000, "moves_left":21, "values":[1]
            });
        });
        run.replay("\"z.0s").unwrap();
        let run = reload(&run);
        let spells = order(&run);
        let expected = if rules == SpellTraining {
            [
                "create_rune_magus",
                "crystallize_mana",
                "magic_missile",
                "phase_door",
            ]
        } else if crystal {
            [
                "crystallize_mana",
                "magic_missile",
                "phase_door",
                "create_rune_magus",
            ]
        } else {
            [
                "magic_missile",
                "phase_door",
                "create_rune_magus",
                "crystallize_mana",
            ]
        };
        assert_eq!(spells, expected);
        assert_eq!(selected(&run)["spell"], expected[0]);
        assert!(selected(&run).get("class_bonus").is_none());
        assert_eq!(
            run.mission.world.is_class_bonus_spell("create_rune_magus"),
            rules == BookSpellClasses
        );
    }
}
