//! Exercise the two security checks with the real BN analyzer and inventory.
use super::*;
use crate::{character::CharacterProfile, community::AnalyzerResult, Survivor};

const JOB: &str = "MISSION_GET_BLACK_BOX_TRANSCRIPT";

type Lab = (World<'static>, Building<'static>, World<'static>, u64);

fn lab(seed: u64, computers: u8) -> Lab {
    lab_with(seed, computers, |_| {})
}

fn lab_with(seed: u64, computers: u8, survivor: impl FnOnce(&mut World<'_>)) -> Lab {
    let d = data();
    let (rules, owner) = d
        .data
        .community_catalog()
        .unwrap()
        .with_mission_terminals(JOB, None, d.data, d.maps, seed)
        .unwrap();
    let mut route = Building::mission_route(d.data, d.maps, &rules, JOB, seed).unwrap();
    assert_eq!(route.len(), 2);
    assert_eq!(route[1].id, "haz_sar_b_1");
    let b = route.remove(0);
    let mut start = base(&rules, owner.as_deref().unwrap());
    let mut profile = CharacterProfile::valley(Survivor::new(d.data), 1);
    profile.skills.insert("computer".into(), computers);
    start.set_survivor(profile.survivor(d.data)).unwrap();
    start.enable_training(&profile).unwrap();
    survivor(&mut start);
    start.enable_injuries().unwrap();
    start.enable_mission_events(None).unwrap();
    start.enable_mission_rewards().unwrap();
    let mut w = start.clone();
    assert!(!b.available(&w));
    let accepted = w.interact_npc(1, NpcAction::Accept).unwrap();
    assert_eq!(accepted.received.len(), 1);
    let box_id = accepted.received[0];
    assert_eq!(w.item_id(w.instance(box_id).unwrap().kind), "black_box");
    assert!(matches!(
        w.apply(Action::Pickup(box_id)),
        Outcome::PickedUp(_)
    ));
    assert!(b.available(&w));
    w.enter_zone_at(
        &Building::REGION.zone_id(),
        Some(b.fresh(0).unwrap()),
        b.gate(Direction::West).unwrap(),
    )
    .unwrap();
    w.populate_residents(b.sections(0), seed).unwrap();
    while !w.monsters().is_empty() {
        assert!(w.kill_monster(0));
    }
    let view = w.analyzer().unwrap();
    assert_eq!(w.map().at(view.console).unwrap().terrain.id, "t_console");
    assert_eq!(w.map().at(view.scanner).unwrap().terrain.id, "t_floor_blue");
    assert!(w
        .map()
        .route(w.player(), view.scanner, w.distance)
        .is_some());
    let pos = Direction::ALL
        .into_iter()
        .filter_map(|d| view.scanner.neighbor(d))
        .find(|&p| {
            p.x.abs_diff(view.console.x)
                .max(p.y.abs_diff(view.console.y))
                == 1
                && w.map().standing_cost(p).is_some()
                && w.map().route(w.player(), p, w.distance).is_some()
        })
        .unwrap();
    let steps = w.map().route(w.player(), pos, w.distance).unwrap().steps;
    for dir in steps {
        w.apply(Action::Step(dir));
    }
    assert_eq!(w.player(), pos);
    assert!(w.interact_field_at(0).is_err());
    assert!(matches!(
        w.apply(Action::Drop {
            id: box_id,
            count: 1,
            position: view.scanner
        }),
        Outcome::Dropped(_)
    ));
    (w, b, start, box_id)
}

/// A carried box or a second object on the pad is insufficient. After both
/// security checks, only the physical transcript is consumed by the giver.
#[test]
fn mission_terminals_scan_one_box_and_keep_it_after_the_report() {
    let (mut w, b, start, recorder) = lab(42, 4);
    let view = w.analyzer().unwrap();
    let extra = w.place_single_by_id(view.scanner, "rock").unwrap();
    let old = w.elapsed_moves();
    assert!(w.interact_field_at(0).is_err());
    assert_eq!(w.elapsed_moves(), old);
    assert!(matches!(
        w.apply(Action::Pickup(extra)),
        Outcome::PickedUp(_)
    ));
    let mut w = restore(&w, &b, &start);
    let before = w.elapsed_moves();
    let duration = w.elapsed_cost(112);
    w.interact_field_at(0).unwrap();
    assert_eq!(w.elapsed_moves() - before, u64::from(duration));
    assert_eq!(w.analyzer().unwrap().unlocked, 2);
    assert_eq!(w.analyzer().unwrap().last, Some(AnalyzerResult::Printed));
    let mut w = restore(&w, &b, &start);
    assert_eq!(w.instance(recorder).unwrap().position, Some(view.scanner));
    let pages = w
        .instances()
        .filter(|i| w.item_id(i.kind) == "black_box_transcript")
        .collect::<Vec<_>>();
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].position, Some(w.player()));
    assert!(matches!(
        w.apply(Action::Pickup(pages[0].id)),
        Outcome::PickedUp(_)
    ));
    w.enter_zone("valley", None).unwrap();
    w.populate_residents(None, 42).unwrap();
    assert!(w.quest_ready(1));
    assert_eq!(
        w.interact_npc(1, report()).unwrap().completed.as_deref(),
        Some(JOB)
    );
    let mut w = restore(&w, &b, &start);
    assert_eq!(w.npc_quest(1).unwrap().id, "MISSION_EXPLORE_SARCOPHAGUS");
    assert_eq!(w.npc(1).unwrap().credit, 150000);
    assert!(w.interact_npc(1, report()).is_err());
}

/// The analyzer records the intelligence at each login. Give the survivor 35,
/// log in and reload. A game before the common limit of 100 refuses 21.
#[test]
fn mission_terminals_record_an_intelligence_above_twenty() {
    let (mut w, b, start, _) = lab_with(42, 4, |w| {
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        w.training.as_mut().unwrap().stats.intelligence = 35;
    });
    w.interact_field_at(0).unwrap();
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let first = &saved["community"]["analyzer"]["attempts"][0];
    assert_eq!(first["intelligence"], 35);
    restore(&w, &b, &start);

    let (mut w, b, start, _) = lab(42, 4);
    w.interact_field_at(0).unwrap();
    let mut edit = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    edit["community"]["analyzer"]["attempts"][0]["intelligence"] = json!(21);
    assert!(start
        .clone()
        .restore_snapshot(&serde_json::from_value(edit).unwrap(), |_| b.fresh(0))
        .is_err());
}

/// A failed login shocks all body parts and locks access for 45 minutes.
/// A rejected retry and a forged roll must leave the original state intact.
#[test]
fn mission_terminals_failed_login_persists_damage_and_cooldown() {
    let (mut w, b, start, recorder) = lab(42, 0);
    let before = w.elapsed_moves();
    let hp = w.hp();
    w.interact_field_at(0).unwrap();
    assert!(w.hp() < hp);
    let mut w = restore(&w, &b, &start);
    let screen = w.analyzer().unwrap();
    assert_eq!(screen.last, Some(AnalyzerResult::Shock(5)));
    assert_eq!(screen.blocked_until, Some(before + 270000));
    assert_eq!(w.instance(recorder).unwrap().position, Some(screen.scanner));
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert!(w.interact_field_at(0).is_err());
    assert_eq!(serde_json::to_value(w.snapshot().unwrap()).unwrap(), saved);
    let mut edit = saved;
    edit["community"]["analyzer"]["attempts"][0]["failure"] = json!(null);
    assert!(start
        .clone()
        .restore_snapshot(&serde_json::from_value(edit).unwrap(), |_| b.fresh(0))
        .is_err());
}

/// An alarm deploys normal hostile robots. Restoring their original spawn
/// records must preserve the death of a guard and reject an inflated pack.
#[test]
fn mission_terminals_security_robots_keep_their_slots_after_a_kill() {
    let (mut w, b, start, _) = lab(17, 0);
    w.interact_field_at(0).unwrap();
    assert_eq!(
        w.analyzer().unwrap().last,
        Some(AnalyzerResult::Manhacks(6))
    );
    let mut w = restore(&w, &b, &start);
    assert_eq!(w.monsters().len(), 6);
    assert!(w.monsters().iter().all(|m| m.kind.id() == "mon_manhack"));
    assert!(w.kill_monster(2));
    let w = restore(&w, &b, &start);
    assert_eq!(w.monsters().len(), 5);
    let mut edit = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    edit["community"]["analyzer"]["attempts"][0]["deployed"] = json!(7);
    assert!(start
        .clone()
        .restore_snapshot(&serde_json::from_value(edit).unwrap(), |_| b.fresh(0))
        .is_err());
}

/// A successful login followed by a failed command retains only the login.
/// A black box is not the loaded USB drive targeted by the data error.
#[test]
fn mission_terminals_command_failure_keeps_the_box_and_first_unlock() {
    let (mut w, b, start, recorder) = lab(0, 4);
    w.interact_field_at(0).unwrap();
    let w = restore(&w, &b, &start);
    let screen = w.analyzer().unwrap();
    assert_eq!(screen.unlocked, 1);
    assert_eq!(screen.last, Some(AnalyzerResult::DataError));
    assert_eq!(screen.blocked_until, None);
    assert_eq!(w.instance(recorder).unwrap().position, Some(screen.scanner));
    assert!(!w
        .instances()
        .any(|it| w.item_id(it.kind) == "black_box_transcript"));
}

/// Only the new revision inserts the lab between the flag and sarcophagus.
/// Starting at the transcript cannot silently substitute another issuer.
#[test]
fn mission_terminals_do_not_rewrite_old_routes_or_grant_earlier_rewards() {
    let d = data();
    let c = d.data.community_catalog().unwrap();
    assert!(c
        .with_mission_encounters(JOB, None, d.data, d.maps, 42)
        .is_err());
    assert!(c
        .with_mission_terminals(JOB, Some("evac_broker"), d.data, d.maps, 42)
        .is_err());
    for id in ["MISSION_GET_FLAG", "MISSION_GET_BLACK_BOX", JOB] {
        let (rules, giver) = c
            .with_mission_terminals(id, None, d.data, d.maps, 42)
            .unwrap();
        let route = Building::mission_route(d.data, d.maps, &rules, id, 42).unwrap();
        assert!(rules.missions()[id].uses_mission_route());
        assert_eq!(
            route.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(),
            ["lab", "haz_sar_b_1"]
        );
        let world = base(&rules, giver.as_deref().unwrap());
        assert!(!route[0].available(&world));
        assert_eq!(world.npc(1).unwrap().credit, 0);
    }
}

/// The console of the transcript job has a login and a log of its own. The
/// terminal list therefore refuses to hack it, before and after the job.
#[test]
fn mission_terminals_are_not_hacked_from_the_terminal_list() {
    let (mut w, b, start, _) = lab_with(42, 4, |w| {
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        w.enable_settlement(Default::default()).unwrap();
    });
    let at = w.analyzer().unwrap().console;
    let block = |w: &World<'_>| w.terminal(at).unwrap().login.unwrap().block;
    assert_eq!(block(&w), Some(crate::HackBlock::Job));
    let before = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert!(w.hack_terminal(at).is_err());
    assert_eq!(serde_json::to_value(w.snapshot().unwrap()).unwrap(), before);
    w.interact_field_at(0).unwrap();
    assert_eq!(block(&w), Some(crate::HackBlock::Job));
    restore(&w, &b, &start);
}

/// An edited save can say that the login of the job console is broken. Its
/// passwords are still refused: the job screen owns that console.
#[test]
fn a_broken_login_does_not_open_the_job_console_to_hacks() {
    let (w, b, start, _) = lab_with(42, 4, |w| {
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        w.enable_settlement(Default::default()).unwrap();
    });
    let at = w.analyzer().unwrap().console;
    let record = w.annotated_map().unwrap().console_at(at).unwrap();
    let entry = serde_json::json!({"zone": w.active_zone(), "at": at,
        "record": record.fingerprint(), "security": 0});
    let mut saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    saved["features"]["terminals"] = serde_json::json!([entry]);
    let mut w = start.clone();
    let saved = serde_json::from_value(saved).unwrap();
    w.restore_snapshot(&saved, |_| b.fresh(0)).unwrap();
    let view = w.terminal(at).unwrap();
    let passwords: Vec<_> = (view.commands.iter())
        .filter_map(|c| Some((c.option, c.hack?.block)))
        .collect();
    assert!(!passwords.is_empty());
    for (option, block) in passwords {
        assert_eq!(block, Some(crate::HackBlock::Job));
        assert!(w.hack_command(at, option).is_err());
    }
}
