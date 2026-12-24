//! Blows between the survivor, a resident and a monster, their reports and
//! the saves that keep them.
use crt_core::{
    community::{CommunityCatalog, NpcAction},
    Action, AttackReport, BodyPart, Catalog, Combatant, DamageType,
    Direction::East,
    HitResult, MapSpec, Outcome, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::sync::OnceLock;

fn at(x: u16) -> Point {
    Point { x, y: 0 }
}

fn data() -> &'static (Catalog, CommunityCatalog) {
    static DATA: OnceLock<(Catalog, CommunityCatalog)> = OnceLock::new();
    DATA.get_or_init(|| {
        let things = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"MONSTER","id":"dummy","hp":200,"speed":100,"attack_cost":100,"aggression":100,"vision_day":1,
                "vision_night":1,"flags":["IMMOBILE"]},
            {"type":"MONSTER","id":"raider","hp":200,"speed":100,"attack_cost":100,"aggression":100,"vision_night":9,
                "melee_skill":4,"melee_dice":2,"melee_dice_sides":3,"flags":["SEES"]}
        ]);
        let people = json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":9,"respects_u":5},
            {"type":"faction","id":"gang","name":"gang","likes_u":0,"respects_u":0,
                "relations":{"your_followers":{"kill on sight":true}}},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"cook","name_suffix":"cook","class":"helper","faction":"camp"},
            {"type":"npc","id":"thug","name_suffix":"thug","class":"helper","faction":"gang"}
        ]);
        (
            Catalog::from_json(&things.to_string()).unwrap(),
            CommunityCatalog::from_json(&people.to_string()).unwrap(),
        )
    })
}

/// Campaigns from before the waves and from the release before this one.
fn earlier() -> [Option<Wave>; 2] {
    [None, Some(Wave::of_release("0.208.0").unwrap())]
}

/// A corridor with the survivor at its west end. A wave of None is a
/// campaign from before the waves.
fn corridor(wave: Option<Wave>) -> World<'static> {
    let (things, people) = data();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["........"],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(things).unwrap(), at(0)).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.set_survivor(Survivor::new(things)).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_community(people).unwrap();
    w
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn load(mut w: World<'static>, save: Value) -> anyhow::Result<World<'static>> {
    w.restore_snapshot(&serde_json::from_value(save)?, |_| unreachable!())?;
    Ok(w)
}

fn attacks<'a>(w: &'a World<'_>) -> &'a [AttackReport] {
    w.combat_report().map_or(&[], |log| &log.attacks)
}

/// Everything but the reports, the number of the wave, timed-effect
/// symptoms, and resident pain state/rolls, which only games of this wave
/// count.
fn without_reports(w: &World<'_>) -> Value {
    let mut save = save(w);
    save["combat"]["report"] = Value::Null;
    save.as_object_mut().unwrap().remove("wave");
    // Only new campaigns count statistics, and no other such state is here.
    if let Some(features) = save.get_mut("features").and_then(Value::as_object_mut) {
        features.remove("statistics");
        assert!(features.is_empty(), "{features:?}");
        save.as_object_mut().unwrap().remove("features");
    }
    if let Some(needs) = save["needs"].as_object_mut() {
        needs.remove("effect_symptoms");
    }
    if let Some(npcs) = save["community"]["npcs"].as_array_mut() {
        for npc in npcs {
            if let Some(needs) = npc["needs"].as_object_mut() {
                needs.remove("rolls");
            }
            if let Some(features) = npc["features"].as_object_mut() {
                features.remove("survival");
                if features.is_empty() {
                    npc["features"] = Value::Null;
                }
            }
        }
    }
    save
}

/// The survivor and a thug trade blows. Each side of the fight is reported
/// with the health it lost. The game is saved after every blow and goes on
/// from the save. A campaign from before this wave has the same fight and no
/// report, so its save keeps its form.
#[test]
fn a_fight_with_a_resident_is_reported_in_new_games_only() {
    for wave in earlier() {
        fight_a_resident(wave);
    }
}

fn fight_a_resident(before: Option<Wave>) {
    let new = Some(Wave::CURRENT);
    let (mut w, mut old) = (corridor(new), corridor(before));
    for (w, wave, hp) in [(&mut w, new, 8), (&mut old, before, 14)] {
        w.spawn_npc("thug", at(1)).unwrap();
        // Weak enough to lose this fight.
        let mut weak = save(w);
        weak["community"]["npcs"][0]["hp"] = json!(hp);
        *w = load(corridor(wave), weak).unwrap();
    }
    let part_hp = |w: &World<'_>, part: BodyPart| {
        let npc = w.npc(1).unwrap();
        npc.profile()
            .and_then(|p| p.parts.as_ref())
            .and_then(|parts| parts.iter().find(|(p, _)| *p == part.main()))
            .map_or_else(
                || {
                    if part.main() == BodyPart::Torso {
                        npc.hp
                    } else {
                        npc.max_hp()
                    }
                },
                |(_, p)| p.hp,
            )
    };
    let (mut end, mut counters) = (Outcome::Hit, 0);
    for _ in 0..100 {
        let old_parts = BodyPart::MAIN.map(|part| (part, part_hp(&w, part)));
        let theirs = w.hp();
        end = w.apply(Action::Step(East));
        let log = attacks(&w);
        let dealt = |hit: &AttackReport| hit.damage.iter().map(|row| row.dealt).sum::<u16>();
        assert_eq!(log[0].attacker, Combatant::Player);
        assert_eq!(log[0].defender, Combatant::Resident(1));
        if let Some(part) = log[0].part {
            assert!(matches!(
                log[0].result,
                HitResult::Hit | HitResult::Critical
            ));
            let before_hp = old_parts
                .into_iter()
                .find(|(p, _)| *p == part.main())
                .unwrap()
                .1;
            let lost = if w.npc(1).unwrap().alive() {
                before_hp - part_hp(&w, part)
            } else {
                before_hp
            };
            assert_eq!(dealt(&log[0]), lost);
        } else {
            assert!(matches!(log[0].result, HitResult::Dodge | HitResult::Miss));
            assert_eq!(dealt(&log[0]), 0);
        }
        assert_eq!(dealt(&log[0]), w.damage_dealt());
        // An unarmed resident swings faster than the survivor, so a turn may
        // carry zero, one or more counterblows (and limb hits leave vital HP).
        let mut taken = 0;
        for counter in &log[1..] {
            assert_eq!(counter.attacker, Combatant::Resident(1));
            assert_eq!(counter.defender, Combatant::Player);
            if matches!(counter.result, HitResult::Hit | HitResult::Critical) {
                assert_eq!(counter.damage[0].kind, DamageType::Bash);
                let hit = dealt(counter);
                taken += hit;
                counters += usize::from(hit > 0);
            } else {
                assert!(counter.damage.is_empty());
            }
        }
        assert_eq!(taken, w.damage_taken());
        assert!(w.hp() <= theirs);
        w = load(corridor(new), save(&w)).unwrap();
        if !matches!(end, Outcome::Hit | Outcome::Missed) {
            break;
        }
    }
    assert_eq!(end, Outcome::Killed);
    assert!(counters > 1);
    // The report still names the dead.
    assert_eq!(w.npc(1).unwrap().hp, 0);

    // Earlier campaigns have no report and keep their deterministic fight.
    let (mut old_end, mut old_counters) = (Outcome::Hit, 0);
    for _ in 0..100 {
        let theirs = old.hp();
        old_end = old.apply(Action::Step(East));
        assert_eq!(attacks(&old), []);
        if old.hp() < theirs {
            old_counters += 1;
        }
        old = load(corridor(before), save(&old)).unwrap();
        if old_end != Outcome::Hit {
            break;
        }
    }
    assert_eq!(old_end, Outcome::Killed);
    assert!(old_counters > 1);
    assert_eq!(old.npc(1).unwrap().hp, 0);
}

/// A companion strikes a monster beside it. The report names both and takes
/// no more health than the monster had.
#[test]
fn a_companion_and_a_monster_are_both_named() {
    let [oldest, last] = earlier();
    for (wave, reports) in [(oldest, false), (last, false), (Some(Wave::CURRENT), true)] {
        let mut start = corridor(wave);
        start.spawn_monster(at(2), "raider").unwrap();
        let mut w = start.clone();
        w.spawn_npc("cook", at(1)).unwrap();
        w.interact_npc(1, NpcAction::Follow).unwrap();
        // A rolled blow of this release can miss.
        let mut lost = 0;
        for _ in 0..20 {
            let before = w.monsters()[0].hp;
            w.apply(Action::Wait);
            lost = before - w.monsters()[0].hp;
            if lost > 0 {
                break;
            }
        }
        assert!(lost > 0);
        let blows: Vec<_> = attacks(&w)
            .iter()
            .filter(|a| a.attacker == Combatant::Resident(1))
            .collect();
        // A quick swing of this release leaves moves for a second one.
        assert_eq!(!blows.is_empty(), reports);
        let mut dealt = 0;
        for blow in blows {
            assert_eq!(blow.defender, Combatant::Monster("raider".into()));
            dealt += blow.damage.iter().map(|row| row.dealt).sum::<u16>();
        }
        assert_eq!(dealt, if reports { lost } else { 0 });
        assert_eq!(save(&load(start, save(&w)).unwrap()), save(&w));
    }
}

/// A friendly resident beats a harmless monster beside a sleeper, or one square
/// farther away. The survivor sleeps on as in earlier campaigns, and the
/// morning has no report of it. The same first blow is on record for a
/// survivor who waits.
#[test]
fn a_resident_in_a_fight_does_not_wake_the_survivor() {
    for x in [1, 2] {
        let begin = |wave| {
            let mut w = corridor(wave);
            w.enable_needs().unwrap();
            w.spawn_monster(at(x + 1), "dummy").unwrap();
            w.spawn_npc("cook", at(x)).unwrap();
            w
        };
        let rest = |wave| {
            let mut w = begin(wave);
            w.sleep(60 * 100).unwrap();
            assert_eq!(w.elapsed_moves(), 60 * 100);
            assert!(w.monsters().first().map_or(0, |m| m.hp) < 200);
            assert_eq!(attacks(&w), []);
            without_reports(&w)
        };
        // The rolled blows of this release change the fight, not the sleep.
        rest(Some(Wave::CURRENT));
        let new = rest(Some(Wave::of_release("0.209.0").unwrap()));
        for wave in earlier() {
            assert_eq!(rest(wave), new);
        }
        let mut awake = begin(Some(Wave::CURRENT));
        awake.advance_time(100).unwrap();
        assert_eq!(attacks(&awake)[0].attacker, Combatant::Resident(1));
    }
}

/// The report of a fight with a monster keeps the saved form of the earlier
/// releases in both kinds of game, to the letter.
#[test]
fn a_report_about_a_monster_keeps_its_saved_form() {
    let mut saves = Vec::new();
    let [oldest, last] = earlier();
    for wave in [oldest, last, Some(Wave::CURRENT)] {
        let mut start = corridor(wave);
        start.spawn_monster(at(1), "raider").unwrap();
        let mut w = start.clone();
        while w.damage_taken() == 0 {
            w.apply(Action::Step(East));
        }
        saves.push(serde_json::to_string(attacks(&w)).unwrap());
        load(start, save(&w)).unwrap();
    }
    assert_eq!(saves[0], saves[1]);
    assert_eq!(saves[0], saves[2]);
    // The output of the code before residents had reports.
    assert_eq!(
        saves[0],
        concat!(
            r#"[{"attacker":"player","defender":{"monster":"raider"},"result":"miss","part":null,"#,
            r#""attack_roll":-13,"dodge_roll":0,"retaliation":false,"damage":[]},"#,
            r#"{"attacker":{"monster":"raider"},"defender":"player","result":"hit","part":"leg_r","#,
            r#""attack_roll":46,"dodge_roll":10,"retaliation":false,"#,
            r#""damage":[{"kind":"bash","raw":4,"blocked":0,"dealt":4}]}]"#
        )
    );
}

/// A save cannot name a resident or a vehicle that does not exist, and an
/// earlier campaign cannot have such a report at all.
#[test]
fn a_report_with_an_unknown_name_is_refused() {
    let new = Some(Wave::CURRENT);
    let mut w = corridor(new);
    w.spawn_npc("thug", at(1)).unwrap();
    w.apply(Action::Step(East));
    let saved = save(&w);
    assert!(load(corridor(new), saved.clone()).is_ok());
    for (field, name, reason) in [
        ("attacker", json!({"resident":0}), "unknown resident"),
        ("defender", json!({"resident":2}), "unknown resident"),
        ("defender", json!({"vehicle":1}), "unknown vehicle"),
        ("unseen_attacker", json!(true), "invalid unseen attacker"),
    ] {
        let mut forged = saved.clone();
        forged["combat"]["report"]["attacks"][0][field] = name;
        let error = load(corridor(new), forged).unwrap_err().to_string();
        assert!(error.contains(reason), "{error}");
    }
    for wave in earlier() {
        let mut old = corridor(wave);
        old.spawn_npc("thug", at(1)).unwrap();
        old.apply(Action::Step(East));
        let mut forged = save(&old);
        forged["combat"]["report"] = saved["combat"]["report"].clone();
        let error = load(corridor(wave), forged).unwrap_err().to_string();
        assert!(error.contains("unknown resident"), "{error}");
    }
}
