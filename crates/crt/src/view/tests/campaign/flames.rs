//! The room is dark, so only creatures within two squares are in sight.
//! Import burning and explosive creatures, then fight them with ordinary
//! keys. Compare the map, the messages and the report with the world.
mod explosives;
mod incendiaries;
use super::mobility::leash::{pen_with, reload};
use super::*;
use crate::mission::CampaignRules;
use crt_core::{AttackSource, Combatant, FieldKind, FlameOutcome};
use serde_json::{json, Value};

fn enemy(id: &str, at: [i32; 3], hp: u16, fire: u32) -> Value {
    let mut row = json!({"typeid":id,"pos_abs":at,"hp":hp,"speed":1});
    if fire > 0 {
        row["effects"] = json!({"onfire":{"12":{"bp":"num_bp","eff_type":"onfire",
            "duration":fire,"intensity":1}}});
    }
    row
}

fn arena(name: &str, rules: CampaignRules, enemies: Vec<Value>) -> Session<'static> {
    let start = Start {
        campaign_rules: rules,
        ..Start::default()
    };
    pen_with(name, start, |raw| {
        raw["player"]["skills"] = json!({"melee":8,"unarmed":8});
        raw["active_monsters"] = json!(enemies);
    })
}

/// Attack until the target falls. A miss costs time but must not end the test.
fn slay(s: &mut Session) {
    let kills = s.mission.world.kills();
    for _ in 0..30 {
        s.key('d').unwrap();
        if s.mission.world.kills() > kills {
            return;
        }
    }
    panic!("target survived");
}

fn colored(s: &Session, cols: u16, rows: u16) -> String {
    View {
        language: Language::En,
        color: true,
    }
    .frame(s, cols, rows)
}

/// One of two zombies is on fire. Only that one is red on the map, named
/// in the sidebar and timed in the threat list and the JSON report. Reload
/// midway and wait until the fire is out: every mark must disappear.
#[test]
fn a_burning_monster_is_marked_until_its_fire_goes_out() {
    let mut s = arena(
        "burning",
        CampaignRules::default(),
        vec![
            enemy("mon_zombie", [3, 2, 0], 80, 3),
            enemy("mon_zombie", [4, 3, 0], 80, 0),
        ],
    );
    let mut last = u64::MAX;
    for turn in 0..2 {
        let world = &s.mission.world;
        let left = world.monsters()[0].burning_until() - world.elapsed_moves();
        assert!(left > 0 && left < last, "{turn}");
        last = left;
        let report = crate::report(&s.mission);
        let actors = report["monsters"].as_array().unwrap();
        assert_eq!(actors.len(), 2);
        assert_eq!(actors[0]["burning_moves"], left);
        assert!(actors[1].get("burning_moves").is_none());
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let screen = colored(&s, cols, rows);
            assert_eq!(screen.matches(";48;5;88mZ\x1b[0m").count(), 1, "{screen}");
            assert_eq!(screen.matches("mZ\x1b[0m").count(), 2, "{screen}");
        }
        screens(&s, |lang, screen| {
            assert!(screen.contains(lang.text("  불붙음", "  On fire")));
            // The wide map has room for the mark without any color.
            let wide = screen.lines().any(|line| line.width() > 60);
            assert_eq!(screen.matches("Z▲").count(), usize::from(wide), "{screen}");
        });
        s.key('@').unwrap();
        let (ko, en) = (
            format!("불붙음 {}s", seconds(left)),
            format!("On fire {}s", seconds(left)),
        );
        shows(&s, &[(&ko, &en)]);
        s.key('@').unwrap();
        s = reload(&s);
        s.key('.').unwrap();
    }
    s.replay("....").unwrap();
    assert_eq!(s.mission.world.monsters().len(), 2);
    let report = crate::report(&s.mission);
    assert!(!report.to_string().contains("burning_moves"));
    assert!(report.get("flame_deaths").is_none());
    assert!(!colored(&s, 80, 24).contains("48;5;88"));
    screens(&s, |lang, screen| {
        assert!(!screen.contains(lang.text("불붙음", "On fire")), "{screen}");
        assert!(!screen.contains('▲'), "{screen}");
    });
}

/// The two results of an unlit gasoline death depend on the time of the
/// kill. Find both, then check the message against the fire on the ground.
/// The message survives a reload and leaves with the next action.
#[test]
fn gasoline_reports_whether_it_caught_fire() {
    let start = arena(
        "gasoline",
        CampaignRules::default(),
        vec![enemy("mon_gas_zombie", [3, 2, 0], 1, 0)],
    );
    let site = start.mission.world.monsters()[0].position;
    let mut seen = Vec::new();
    for wait in 0..24 {
        let mut s = Session::new(start.mission.clone());
        s.replay(&".".repeat(wait)).unwrap();
        slay(&mut s);
        let [death] = s.mission.world.flame_deaths() else {
            panic!("one gasoline death expected");
        };
        let outcome = death.outcome;
        if seen.contains(&outcome) {
            continue;
        }
        seen.push(outcome);
        let lit = s
            .mission
            .world
            .fields_at(site)
            .any(|(kind, _)| kind == FieldKind::Fire);
        let text = match outcome {
            FlameOutcome::Ignited => (
                "gasoline zombie: 죽으면서 불길에 휩싸였습니다!",
                "gasoline zombie: bursts into flames as it dies!",
            ),
            FlameOutcome::Fizzled => (
                "gasoline zombie: 불꽃이 사그라졌습니다.",
                "gasoline zombie: flames sputter and die out.",
            ),
            FlameOutcome::Exploded => panic!("the zombie was not burning"),
        };
        assert_eq!(lit, outcome == FlameOutcome::Ignited);
        shows(&s, &[text]);
        assert_eq!(
            crate::report(&s.mission)["flame_deaths"],
            json!([{"monster":"mon_gas_zombie","outcome":outcome}])
        );
        let mut s = reload(&s);
        shows(&s, &[text]);
        s.key('?').unwrap();
        shows(&s, &[text]);
        s.key('?').unwrap();
        s.key('.').unwrap();
        screens(&s, |lang, screen| {
            assert!(!screen.contains(lang.text(text.0, text.1)), "{screen}");
        });
    }
    assert_eq!(seen.len(), 2);
}

/// Nobody strikes the zombie that dies of its own fire during a wait. The
/// map and the empty combat log must still explain where the blaze started.
#[test]
fn a_burning_gasoline_zombie_explodes_without_an_attack() {
    let mut s = arena(
        "blaze",
        CampaignRules::default(),
        vec![enemy("mon_gas_zombie", [4, 4, 0], 1, 9)],
    );
    s.key('.').unwrap();
    let world = &s.mission.world;
    assert!(world.monsters().is_empty());
    assert_eq!(world.kills(), 0);
    assert!(world.combat_report().is_none());
    assert_eq!(world.flame_deaths()[0].outcome, FlameOutcome::Exploded);
    let text = (
        "gasoline zombie: 폭발하며 불길이 번집니다!",
        "gasoline zombie: explodes and spreads fire!",
    );
    shows(&s, &[text]);
    s.key('?').unwrap();
    shows(&s, &[text, ("공격이 없습니다", "No attacks")]);
    shows(&reload(&s), &[text]);
}

/// Several deaths share one line. The largest fire comes first with the
/// number of other fires, even at the smallest terminal width.
#[test]
fn simultaneous_fires_lead_with_the_largest() {
    let mut s = arena(
        "chain",
        CampaignRules::default(),
        vec![
            enemy("mon_gas_zombie", [4, 4, 0], 1, 9),
            enemy("mon_gas_zombie", [4, 0, 0], 1, 9),
        ],
    );
    s.key('.').unwrap();
    assert_eq!(s.mission.world.flame_deaths().len(), 2);
    shows(
        &s,
        &[("불길이 번집니다!  +1", "explodes and spreads fire!  +1")],
    );
}

/// Kill an unstable raptor by hand. Every page about its blast names the
/// raptor instead of an anonymous explosion, also after a reload.
#[test]
fn the_combat_log_names_the_monster_that_exploded() {
    let id = "mon_spawn_raptor_unstable";
    let mut s = arena(
        "raptor",
        CampaignRules::default(),
        vec![enemy(id, [3, 2, 0], 1, 0)],
    );
    slay(&mut s);
    s.key('?').unwrap();
    let mut s = reload(&s);
    let attacks = s.mission.world.combat_report().unwrap().attacks.clone();
    let mut blasts = 0;
    for attack in &attacks {
        if attack.source == AttackSource::Blast {
            blasts += 1;
            assert_eq!(attack.attacker, Combatant::Monster(id.into()));
            assert_eq!(attack.defender, Combatant::Player);
            shows(
                &s,
                &[
                    (
                        "unstable flesh-raptor → 생존자",
                        "unstable flesh-raptor → You",
                    ),
                    ("폭발 피해", "Blast damage"),
                ],
            );
            screens(&s, |lang, screen| {
                assert!(!screen.contains(lang.text("폭발 →", "Blast →")), "{screen}");
            });
        }
        s.key(']').unwrap();
    }
    assert_eq!(blasts, BodyPart::MAIN.len());
}

/// v0.205 has no burning deaths. Its gasoline zombie keeps an ordinary
/// corpse and must not gain a message when the new client opens it.
#[test]
fn an_older_campaign_reports_no_flames() {
    let mut s = arena(
        "unlit",
        CampaignRules::DeathSpawns,
        vec![enemy("mon_gas_zombie", [3, 2, 0], 1, 0)],
    );
    slay(&mut s);
    let s = reload(&s);
    assert!(s.mission.world.flame_deaths().is_empty());
    assert_eq!(s.mission.world.corpses().count(), 1);
    assert!(crate::report(&s.mission).get("flame_deaths").is_none());
    screens(&s, |_, screen| {
        assert!(!screen.contains("gasoline zombie:"), "{screen}");
    });
}

/// The window draws its own map. Its hover text and footer must describe
/// the same fire as the terminal, before and after the explosion.
#[test]
fn the_tile_view_names_a_burning_monster_and_its_explosion() {
    use crate::{
        client::status::Status,
        view::{flames::on_fire, snapshot::Snapshot},
    };
    let mut s = arena(
        "window",
        CampaignRules::default(),
        vec![enemy("mon_gas_zombie", [4, 4, 0], 1, 9)],
    );
    let target = &s.mission.world.monsters()[0];
    assert!(on_fire(&s.mission.world, target));
    let site = target.position;
    for language in [Language::Ko, Language::En] {
        let view = View {
            language,
            color: false,
        };
        let label = view.inspect(&s.mission, site);
        assert_eq!(
            label,
            format!(
                "gasoline zombie  1 HP  {}",
                language.text("불붙음", "On fire")
            )
        );
        assert!(Snapshot::new(&s, Status::default(), language)
            .flames
            .is_none());
    }
    s.key('.').unwrap();
    for (language, text) in [
        (Language::Ko, "gasoline zombie: 폭발하며 불길이 번집니다!"),
        (Language::En, "gasoline zombie: explodes and spreads fire!"),
    ] {
        assert_eq!(
            Snapshot::new(&s, Status::default(), language)
                .flames
                .unwrap()
                .trim(),
            text
        );
    }
}
