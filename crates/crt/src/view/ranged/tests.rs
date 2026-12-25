use super::{result_text, shooters};
use crate::{
    controls::Session,
    mission::{Mission, Phase},
    view::{Language, View, MIN_COLS, MIN_ROWS},
};
use crt_core::{
    Action, AttackReport, AttackSource, Catalog, Combatant, HitResult, MapSpec, Outcome, Point,
    Survivor, Wave, World,
};

fn attack(attacker: Combatant, result: HitResult) -> AttackReport {
    AttackReport {
        mutation: None,
        effects: Vec::new(),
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

/// A turret that hits another monster in the same action must not make the
/// survivor's miss read as a hit. Two reports, one of each. A campaign without
/// fights between monsters keeps its old line.
#[test]
fn a_turrets_hit_is_not_the_survivors_shot() {
    let log = [
        attack(Combatant::Player, HitResult::Miss),
        attack(Combatant::Monster("mon_turret".into()), HitResult::Hit),
    ];
    let line = |fights| result_text(shooters(log.iter(), fights), false, false, false).1;
    assert_eq!(line(true), "Shot missed.");
    assert_eq!(line(false), "Shot hit.");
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
        attack(Combatant::Monster("mon_turret".into()), HitResult::Critical),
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
                assert!(line.width() <= usize::from(MIN_COLS), "{line}");
            }
        }
    }
}

fn graded_mission(data: &Catalog, wave: Option<Wave>) -> Session<'_> {
    let spec: MapSpec = serde_json::from_value(serde_json::json!({"rows": vec![".".repeat(20); 6],
            "fill_ter": "floor"}))
    .unwrap();
    let mut world = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    if let Some(wave) = wave {
        world.enable_wave(wave).unwrap();
    }
    world.set_survivor(Survivor::new(data)).unwrap();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world.enable_ranged().unwrap();
    world.seed_combat(42);
    let at = Point { x: 0, y: 1 };
    for name in ["pistol", "round"] {
        let id = world.place_single_by_id(at, name).unwrap();
        world.apply(Action::Pickup(id));
        if name == "pistol" {
            world.apply(Action::ToggleInstance(id));
        }
    }
    assert_eq!(world.apply(Action::Reload), Outcome::Reloaded);
    world.spawn_monster(Point { x: 1, y: 0 }, "dummy").unwrap();
    Session::new(Mission {
        compatibility: None,
        campaign: None,
        injury_start: None,
        sector: None,
        sector_battery: None,
        world,
        encounter: None,
        valley: None,
        survival: true,
        battery: Point { x: 6, y: 0 },
        relay: Point { x: 15, y: 0 },
        limit: 10_000,
        phase: Phase::FindBattery,
        last: None,
        diary: Default::default(),
    })
}

/// A shot at one square with a steady seed is critical in a graded campaign:
/// the line under the map says so in Korean and English at both screen sizes.
/// An earlier campaign keeps "Shot hit.".
#[test]
fn the_screen_names_a_critical_shot() {
    let data = Catalog::from_json(
        r#"[
            {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"GUN","id":"pistol","weight":"1 kg","volume":"1 L","ammo":"test","clip_size":4,
             "skill":"pistol","bashing":2,"dispersion":18,"recoil":30,"range":14,"reload":80},
            {"type":"AMMO","id":"round","ammo_type":"test","weight":"10 g","volume":"1 ml","count":4,
             "damage":{"damage_type":"bullet","amount":25},"recoil":120},
            {"type":"MONSTER","id":"dummy","hp":500,"speed":100,"flags":["IMMOBILE"],"aggression":0,
             "melee_dice":1,"melee_dice_sides":1}
        ]"#,
    )
    .unwrap();
    let old = Wave::of_release("0.209.0").unwrap();
    for (wave, ko, en) in [
        (Wave::CURRENT, "사격 치명타!", "Critical shot!"),
        (old, "사격 명중", "Shot hit."),
    ] {
        let mut session = graded_mission(&data, Some(wave));
        let aim = Point { x: 1, y: 0 };
        for _ in 0..70 {
            if session.mission.world.shot_preview(aim).unwrap().aim_cost == 0 {
                break;
            }
            session.mission.apply(Action::Aim(aim));
        }
        session.mission.apply(Action::Shoot(aim));
        for (language, text) in [(Language::Ko, ko), (Language::En, en)] {
            for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
                let view = View {
                    language,
                    color: false,
                };
                let screen = view.frame(&session, cols, rows);
                assert!(screen.contains(text), "{text}\n{screen}");
            }
        }
    }
}

/// What: shot grade labels (`Critical shot!`, `Grazing shot.`) are suppressed
/// when the impact tile is unseen. Why: matches BN FoW gating (`#44` P0-1).
/// How: pass `seen = false` and `seen = true` to `super::result_text_seen` for
/// critical and grazing player projectile reports.
#[test]
fn unseen_impact_hides_critical_and_grazing_grades() {
    use super::result_text_seen;
    let crit = [attack(Combatant::Player, HitResult::Critical)];
    let hit = [attack(Combatant::Player, HitResult::Hit)];
    assert_eq!(
        result_text_seen(crit.iter(), true, false, false, |_| false).1,
        "Shot hit."
    );
    assert_eq!(
        result_text_seen(crit.iter(), true, false, false, |_| true).1,
        "Critical shot!"
    );
    assert_eq!(
        result_text_seen(hit.iter(), true, true, false, |_| false).1,
        "Shot hit."
    );
    assert_eq!(
        result_text_seen(hit.iter(), true, true, false, |_| true).1,
        "Grazing shot."
    );
}
