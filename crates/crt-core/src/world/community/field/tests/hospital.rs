//! Exercise the campaign's physical USB, corpse and liquid item identities.
use super::*;
use crate::world::{lifecycle::CHAR, rules::Wave};
const JOB: &str = "MISSION_GET_ZOMBIE_BLOOD_ANAL";

fn setup(id: &str, owner: Option<&str>) -> (World<'static>, Vec<Building<'static>>) {
    let d = data();
    let (rules, giver) = d
        .data
        .community_catalog()
        .unwrap()
        .with_hospital_blood(id, owner, d.data, d.maps, 42)
        .unwrap();
    let route = Building::mission_route(d.data, d.maps, &rules, id, 42).unwrap();
    let mut w = base(&rules, giver.as_deref().unwrap());
    w.enable_mission_events(None).unwrap();
    w.enable_mission_rewards().unwrap();
    (w, route)
}

fn hospital(wave: Option<Wave>) -> (World<'static>, World<'static>, Building<'static>, u64, u64) {
    let (mut initial, mut route) = setup(JOB, None);
    if let Some(wave) = wave {
        initial.enable_wave(wave).unwrap();
        initial
            .set_survivor(crate::Survivor::new(data().data))
            .unwrap();
        initial.enable_injuries().unwrap();
        initial.enable_combat().unwrap();
        initial.enable_monster_tactics().unwrap();
        initial.enable_advanced_tactics().unwrap();
    }
    let b = route.remove(0);
    let mut w = initial.clone();
    assert_eq!(w.npc(1).unwrap().template, "science_rep");
    assert!(!b.available(&w));
    let gifts = w.interact_npc(1, NpcAction::Accept).unwrap().received;
    assert!(b.available(&w));
    assert_eq!(gifts.len(), 2);
    let (kit, drive) = (gifts[0], gifts[1]);
    for id in gifts {
        assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
    }
    assert!(w.interact_npc(1, report()).is_err());
    w.enter_zone_at(
        &Building::REGION.zone_id(),
        Some(b.fresh(0).unwrap()),
        b.gate(Direction::West).unwrap(),
    )
    .unwrap();
    w.populate_residents(b.sections(0), 42).unwrap();
    let (console, machine) = w.hospital_console().unwrap();
    assert_eq!(console, Point { x: 29, y: 40 });
    assert_eq!(machine, Point { x: 29, y: 41 });
    assert_eq!(b.sections(0).unwrap().len(), 9);
    assert!(Direction::ALL
        .into_iter()
        .filter_map(|d| console.neighbor(d))
        .any(|p| w.map().route(w.player(), p, w.distance).is_some()));
    assert!(w.interact_field_at(0).is_err());
    while !w.monsters().is_empty() {
        assert!(w.kill_monster(0));
    }
    let at = w
        .corpses()
        .find(|c| {
            w.map
                .catalog()
                .monster_definition(&c.monster)
                .is_some_and(|d| d.species.contains("ZOMBIE"))
                && w.npc_square_free(c.position)
        })
        .unwrap()
        .position;
    w.player = at;
    assert!(w.can_collect_sample());
    w.interact_field_at(0).unwrap();
    assert_eq!(w.hospital_progress().unwrap().kit, kit);
    assert_eq!(w.item_id(w.contents(kit).unwrap().kind), "blood_tainted");
    let mut w = restore(&w, &b, &initial);
    w.player = Direction::ALL
        .into_iter()
        .filter_map(|d| machine.neighbor(d))
        .find(|&at| {
            at.x.abs_diff(console.x).max(at.y.abs_diff(console.y)) == 1 && w.npc_square_free(at)
        })
        .unwrap();
    assert!(w.interact_field_at(0).is_err());
    assert!(matches!(
        w.apply(Action::Drop {
            id: kit,
            count: 1,
            position: machine
        }),
        Outcome::Dropped(_)
    ));
    (w, initial, b, kit, drive)
}

/// The hospital uses the played corpse and kit, writes a real drive, and
/// will not accept another blank drive in its place after a checkpoint.
#[test]
fn hospital_blood_tracks_one_recorded_drive_and_the_correct_doctor() {
    let (mut w, initial, b, kit, drive) = hospital(None);
    let before = w.elapsed_moves();
    w.interact_field_at(0).unwrap();
    assert_eq!(w.elapsed_moves() - before, 100);
    let mut w = restore(&w, &b, &initial);
    assert!(w.interact_field_at(0).is_err());
    let record = w.hospital_progress().unwrap().download.as_ref().unwrap();
    assert_eq!(record.drive, drive);
    assert_eq!(record.file, "software_blood_data");
    assert!(w.contents(kit).is_some());
    let spare = w
        .place_single_by_id(w.near_free(w.player, 1).unwrap(), "usb_drive")
        .unwrap();
    assert!(matches!(
        w.apply(Action::Pickup(spare)),
        Outcome::PickedUp(_)
    ));
    assert!(matches!(
        w.apply(Action::Drop {
            id: drive,
            count: 1,
            position: w.player()
        }),
        Outcome::Dropped(_)
    ));
    assert!(!w.quest_ready(1));
    let mut w = restore(&w, &b, &initial);
    assert!(matches!(
        w.apply(Action::Pickup(drive)),
        Outcome::PickedUp(_)
    ));
    assert!(w.quest_ready(1));
    w.enter_zone("valley", None).unwrap();
    let payment = w.interact_npc(1, report()).unwrap();
    assert_eq!(payment.credit, 250000);
    assert!(w.instance(drive).is_none());
    assert!(w.instance(spare).is_some());
    let mut w = restore(&w, &b, &initial);
    assert!(w.interact_npc(1, report()).is_err());
}

/// The body can change after the survivor has taken its blood. Char the
/// sampled zombie and go on. The sample still proves where it came from, but
/// not that it was taken from a charred body.
#[test]
fn hospital_blood_outlives_a_change_of_its_body() {
    let (mut w, initial, b, ..) = hospital(Some(Wave::CURRENT));
    let mut saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let sample = saved.pointer_mut("/community/hospital").unwrap().take();
    assert_ne!(sample["monster"], "mon_zombie_scorched");
    let slot = sample["slot"].as_u64().unwrap() as usize;
    w.change_body(slot, &CHAR).unwrap();
    let body = w.corpses().find(|c| c.slot == slot).unwrap();
    assert_eq!(body.monster, "mon_zombie_scorched");
    let w = restore(&w, &b, &initial);
    let mut edit = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    edit["community"]["hospital"]["monster"] = json!("mon_zombie_scorched");
    let e = initial
        .clone()
        .restore_snapshot(&serde_json::from_value(edit).unwrap(), |_| b.fresh(0))
        .unwrap_err();
    assert_eq!(e.root_cause().to_string(), "invalid hospital evidence");
}

/// The floor under the sampled body can fall, and the body with it. On the
/// other map it has a new number, and the sample still has to name it.
#[test]
fn hospital_blood_follows_its_body_to_another_floor() {
    let (mut w, initial, b, ..) = hospital(Some(Wave::CURRENT));
    let sample = |w: &World<'_>| {
        let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let sample = &saved["community"]["hospital"];
        (
            sample["origin"].as_str().unwrap().to_owned(),
            sample["slot"].as_u64().unwrap() as usize,
        )
    };
    let (zone, slot) = sample(&w);
    let sampled = w.corpses().find(|c| c.slot == slot).unwrap().clone();
    let landing = Point { x: 0, y: 0 };
    w.drop_bodies((&zone, sampled.position), ("valley", landing));
    assert!(w.corpses().all(|c| c.position != sampled.position));
    let (zone, slot) = sample(&w);
    assert_eq!(zone, "valley");
    let mut w = restore(&w, &b, &initial);
    w.enter_zone("valley", None).unwrap();
    let body = w.corpses().find(|c| c.slot == slot).unwrap();
    assert_eq!((body.position, body.died_at), (landing, sampled.died_at));
}

/// Failure to present the exact kit and drive is atomic. The saved
/// job must reject an invented corpse or a file from another assignment.
#[test]
fn hospital_blood_rejects_clutter_missing_drive_and_forged_history() {
    let (mut w, initial, b, _, drive) = hospital(None);
    let (_, machine) = w.hospital_console().unwrap();
    let extra = w.place_single_by_id(machine, "rock").unwrap();
    let before = w.elapsed_moves();
    assert!(w.interact_field_at(0).is_err());
    assert_eq!(w.elapsed_moves(), before);
    assert!(matches!(
        w.apply(Action::Pickup(extra)),
        Outcome::PickedUp(_)
    ));
    assert!(matches!(
        w.apply(Action::Drop {
            id: drive,
            count: 1,
            position: w.player()
        }),
        Outcome::Dropped(_)
    ));
    assert!(w.interact_field_at(0).is_err());
    assert!(matches!(
        w.apply(Action::Pickup(drive)),
        Outcome::PickedUp(_)
    ));
    w.interact_field_at(0).unwrap();
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    for path in [
        "/community/hospital/monster",
        "/community/hospital/download/file",
    ] {
        let mut edit = saved.clone();
        *edit.pointer_mut(path).unwrap() = json!("software_medical");
        assert!(initial
            .clone()
            .restore_snapshot(&serde_json::from_value(edit).unwrap(), |_| b.fresh(0))
            .is_err());
    }
}

/// Starting a software job branches only for a doctor. The old revision,
/// the shelter opener and non-doctor overrides retain their prior behavior.
#[test]
fn hospital_blood_doctor_software_followup_is_class_bound() {
    let d = data();
    let c = d.data.community_catalog().unwrap();
    assert!(c.with_supply_drop(JOB, None, d.data, d.maps, 42).is_err());
    assert!(c
        .with_hospital_blood(JOB, Some("evac_merchant"), d.data, d.maps, 42)
        .is_err());
    let (generic, _) = c
        .with_hospital_blood("MISSION_GET_SOFTWARE", None, d.data, d.maps, 42)
        .unwrap();
    assert!(generic.missions()["MISSION_GET_SOFTWARE"]
        .followup
        .is_none());
    for owner in ["ranch_doctor", "science_rep"] {
        let (initial, route) = setup("MISSION_GET_SOFTWARE", Some(owner));
        assert_eq!(route.len(), 2);
        assert_eq!(route[1].id, "hospital");
        let mut w = initial.clone();
        let drive = w.interact_npc(1, NpcAction::Accept).unwrap().received[0];
        assert!(matches!(
            w.apply(Action::Pickup(drive)),
            Outcome::PickedUp(_)
        ));
        w.enter_zone_at(
            "east",
            Some(route[0].fresh(0).unwrap()),
            route[0].gate(Direction::West).unwrap(),
        )
        .unwrap();
        w.populate_residents(route[0].sections(0), 42).unwrap();
        solve(&mut w);
        let mut w = restore(&w, &route[0], &initial);
        w.enter_zone("valley", None).unwrap();
        w.interact_npc(1, report()).unwrap();
        assert_eq!(w.npc_quest(1).unwrap().id, JOB);
        assert!(!route[1].available(&w));
        let issued = w.interact_npc(1, NpcAction::Accept).unwrap().received;
        assert_eq!(issued.len(), 2);
        assert!(route[1].available(&w));
        restore(&w, &route[0], &initial);
    }
}

/// A destroyed drive does not end the hospital job: the sample stays, and the
/// terminal writes the data to another drive, which the doctor accepts.
#[test]
fn hospital_blood_can_be_recorded_again_after_the_drive_is_destroyed() {
    let (mut w, initial, b, kit, drive) = hospital(None);
    w.interact_field_at(0).unwrap();
    assert!(w.has_recording(drive));
    assert_eq!(
        destroy_on_scanner(&mut w, drive),
        crate::SampleError::Destroyed
    );
    assert!(w.instance(drive).is_none());
    let mut w = restore(&w, &b, &initial);
    assert!(!w.quest_ready(1));
    let at = w.near_free(w.player, 1).unwrap();
    let spare = w.place_single_by_id(at, "usb_drive").unwrap();
    assert!(matches!(
        w.apply(Action::Pickup(spare)),
        Outcome::PickedUp(_)
    ));
    w.interact_field_at(0).unwrap();
    assert!(w.has_recording(spare));
    assert!(w.contents(kit).is_some());
    assert!(restore(&w, &b, &initial).quest_ready(1));
}
