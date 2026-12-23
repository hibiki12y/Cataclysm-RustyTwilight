use super::result_text;
use crt_core::{AttackReport, AttackSource, Combatant, HitResult};

fn attack(attacker: Combatant, result: HitResult) -> AttackReport {
    AttackReport {
        trajectory: None,
        spell: None,
        block: None,
        technique: None,
        weapon_attack: None,
        source: AttackSource::Projectile,
        aimed_mount: None,
        attacker,
        unseen_attacker: false,
        defender: Combatant::Monster("mon_zombie".into()),
        result,
        part: None,
        attack_roll: 500,
        dodge_roll: 0,
        retaliation: false,
        damage: Vec::new(),
    }
}

fn text(log: &[AttackReport], graded: bool, grazed: bool, thrown: bool) -> [&'static str; 2] {
    let (ko, en) = result_text(log.iter(), graded, grazed, thrown);
    [ko, en]
}

/// A graded campaign names a critical or grazing shot of the player in both
/// languages. The list of attacks is made by hand and no world is needed.
#[test]
fn a_graded_shot_names_its_grade() {
    use HitResult::{Critical, Hit};
    let mine = |result| attack(Combatant::Player, result);
    assert_eq!(
        text(&[mine(Hit), mine(Critical)], true, false, false),
        ["사격 치명타!", "Critical shot!"]
    );
    assert_eq!(
        text(&[mine(Critical)], true, false, true),
        ["투척 치명타!", "Critical throw!"]
    );
    assert_eq!(
        text(&[mine(Hit)], true, true, false),
        ["사격이 스쳤습니다.", "Grazing shot."]
    );
    assert_eq!(
        text(&[mine(Hit)], true, true, true),
        ["투척이 스쳤습니다.", "Grazing throw."]
    );
    assert_eq!(
        text(&[mine(Hit)], true, false, false),
        ["사격 명중", "Shot hit."]
    );
}

/// The log of one action also holds the monsters' answer. A graded campaign
/// ignores it: a miss followed by an enemy's critical stays a miss. An
/// earlier campaign keeps its old text, which looks at every projectile.
#[test]
fn only_the_players_attack_counts_in_a_graded_campaign() {
    let log = [
        attack(Combatant::Player, HitResult::Miss),
        attack(
            Combatant::Monster("mon_turret".into()),
            HitResult::Critical,
        ),
    ];
    assert_eq!(
        text(&log, true, false, false),
        ["사격 빗나감", "Shot missed."]
    );
    assert_eq!(text(&log, false, false, false), ["사격 명중", "Shot hit."]);
}

/// The longest new line fits the narrow 56 column screen in both languages.
#[test]
fn graded_lines_fit_the_narrow_screen() {
    use unicode_width::UnicodeWidthStr;
    for thrown in [false, true] {
        for (critical, grazed) in [(true, false), (false, true)] {
            let result = if critical {
                HitResult::Critical
            } else {
                HitResult::Hit
            };
            for line in text(&[attack(Combatant::Player, result)], true, grazed, thrown) {
                assert!(line.width() <= usize::from(super::super::MIN_COLS), "{line}");
            }
        }
    }
}
