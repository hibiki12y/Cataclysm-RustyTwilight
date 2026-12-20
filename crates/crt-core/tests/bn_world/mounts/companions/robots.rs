//! Security cards, payments and deactivation run in imported worlds with
//! the same clock, attitude and snapshot restore used by a real session.
use super::*;
use crt_core::{Direction::North, MonsterAttitude, RobotCard};

fn current(s: &BnSave) -> World<'static> {
    let mut w = game(s);
    w.enable_native_companion_actions().unwrap();
    w.enable_native_robot_controls().unwrap();
    w
}

/// The v0.199.0 rules, which predate every robot control.
fn previous(s: &BnSave) -> World<'static> {
    let mut w = game(s);
    w.enable_native_companion_actions().unwrap();
    w
}

fn restore(s: &BnSave, w: &World) -> World<'static> {
    resume_from(current(s), w)
}

/// An open dirt yard. Indoors, a robot sees only one square without a lamp.
fn outdoors(raw: Value) -> BnSave {
    let files = Files::new();
    fs::remove_file(files.0.join("master.gsav")).unwrap();
    fs::remove_file(files.0.join("o.-1.-1")).unwrap();
    files.map(&json!([{"version":30,"coordinates":[-1,-1,0],"terrain":[["t_dirt",144]]}]));
    files.write("test.sav", raw);
    files.load().unwrap()
}

/// Daylight perception lets a robot see past its one-square night vision.
fn sighted(s: &BnSave) -> World<'static> {
    let mut w = current(s);
    w.enable_senses(s.calendar()).unwrap();
    w
}

/// A robot with BN friendly 0 and no effects east of the survivor.
fn idle(kind: &str, items: Value) -> Value {
    let mut raw = pen(kind, items);
    let m = raw["active_monsters"][0].as_object_mut().unwrap();
    m.remove("friendly");
    m.remove("effects");
    m.insert("hp".into(), json!(20));
    raw
}

fn carried(ids: &[&str]) -> Value {
    Value::Array(ids.iter().map(|id| json!({"typeid":id})).collect())
}

/// Visit every saved actor allegiance in a snapshot.
fn allegiances(value: &mut Value, visit: &mut impl FnMut(&mut Value)) {
    match value {
        Value::Object(map) => {
            for (key, child) in map.iter_mut() {
                if key == "allegiance" {
                    visit(child);
                } else {
                    allegiances(child, visit);
                }
            }
        }
        Value::Array(rows) => rows.iter_mut().for_each(|row| allegiances(row, visit)),
        _ => (),
    }
}

/// An idle lifter takes one industrial card, 100 moves and nothing else.
/// It then accepts a battery and a pilot. Each step is saved and resumed
/// in a fresh world built from the same BN files. A dark pen hides a
/// follower, so the mech's stillness is checked outdoors in another test.
#[test]
fn industrial_card_wakes_a_lifter_that_then_takes_a_battery_and_a_pilot() {
    let mut items = carried(&["id_industrial", "id_industrial", "id_military"]);
    items
        .as_array_mut()
        .unwrap()
        .push(json!({"typeid":CELL,"charges":500}));
    let s = native(idle("mon_mech_lifter", items)).unwrap();
    let w = current(&s);
    let m = &w.monsters()[0];
    assert!(!m.bn_friendly() && !m.bn_pet_effect() && !m.is_mech());
    assert_ne!(m.attitude(w.player()), MonsterAttitude::Attack);
    assert!(w.mech_actions(East).is_empty());
    let industrial = ids(&w, "id_industrial");
    assert_eq!(
        w.robot_card(East),
        Some(RobotCard {
            card: "id_industrial",
            item: Some(industrial[0]),
            mech: true,
        })
    );
    let mut w = restore(&s, &w);
    let (before, cost) = (w.elapsed_moves(), w.elapsed_cost(100));
    assert_eq!(w.swipe_robot_card(East).unwrap().item, Some(industrial[0]));
    assert_eq!(w.elapsed_moves() - before, u64::from(cost));
    assert_eq!(ids(&w, "id_industrial"), [industrial[1]]);
    assert_eq!(ids(&w, "id_military").len(), 1);
    let m = &w.monsters()[0];
    assert!(m.bn_friendly() && m.bn_pet_effect() && m.is_mech());
    assert_eq!(m.pet_effect_seconds(), Some(1));
    assert_eq!(m.attitude(w.player()), MonsterAttitude::Friend);
    assert_eq!(w.robot_card(East), None);
    let mut w = restore(&s, &w);
    let cell = ids(&w, CELL)[0];
    w.change_mech_battery(East, MechAction::Insert(cell))
        .unwrap();
    let mut w = restore(&s, &w);
    w.mount_animal(East).unwrap();
    assert!(w.piloting_mech());
    restore(&s, &w);
}

/// BN chooses the card from MILITARY_MECH alone, so the hauler needs a
/// military card and the lifter an industrial one. Holding only the
/// other card is a free refusal that leaves the world unchanged.
#[test]
fn military_flag_alone_selects_the_card_and_a_wrong_card_costs_nothing() {
    for (kind, card, mech) in [
        ("mon_mech_recon", "id_military", true),
        ("mon_mech_combat", "id_military", true),
        ("mon_haulerbot", "id_military", false),
        ("mon_mech_lifter", "id_industrial", true),
        ("mon_hazmatbot", "id_industrial", false),
    ] {
        let other = if card == "id_military" {
            "id_industrial"
        } else {
            "id_military"
        };
        let s = native(idle(kind, carried(&[other]))).unwrap();
        let mut w = current(&s);
        let found = w.robot_card(East).unwrap();
        assert_eq!((found.card, found.item, found.mech), (card, None, mech));
        let original = state(&w);
        assert!(w.swipe_robot_card(East).is_err());
        assert_eq!(state(&w), original);
        let s = native(idle(kind, carried(&[other, card]))).unwrap();
        let mut w = current(&s);
        w.swipe_robot_card(East).unwrap();
        assert_eq!(ids(&w, card).len(), 0, "{kind}");
        assert_eq!(ids(&w, other).len(), 1, "{kind}");
        assert!(w.monsters()[0].bn_pet_effect());
        restore(&s, &w);
    }
}

/// BN offers no card for a hostile robot, a robot that already has the
/// `pet` effect, an ordinary animal, or in a v0.199.0 campaign. With two
/// cards, the swipe consumes the one with the lower physical id.
#[test]
fn hostile_pets_animals_and_old_campaigns_offer_no_card() {
    let items = carried(&["id_industrial"]);
    let mut angry = idle("mon_mech_lifter", items.clone());
    angry["active_monsters"][0]["anger"] = json!(100);
    let s = native(angry).unwrap();
    let w = current(&s);
    assert_eq!(
        w.monsters()[0].attitude(w.player()),
        MonsterAttitude::Attack
    );
    assert_eq!(w.robot_card(East), None);
    let s = native(pen("mon_mech_lifter", items.clone())).unwrap();
    assert_eq!(current(&s).robot_card(East), None);
    let s = native(idle("mon_dog", items.clone())).unwrap();
    assert_eq!(current(&s).robot_card(East), None);
    let s = native(idle(
        "mon_hazmatbot",
        carried(&["id_industrial", "id_industrial"]),
    ))
    .unwrap();
    let mut w = previous(&s);
    assert_eq!(w.robot_card(East), None);
    assert!(w.swipe_robot_card(East).is_err());
    let mut w = current(&s);
    let cards = ids(&w, "id_industrial");
    assert_eq!(w.robot_card(East).unwrap().item, Some(cards[0]));
    w.swipe_robot_card(East).unwrap();
    assert_eq!(ids(&w, "id_industrial"), [cards[1]]);
    assert!(previous(&s)
        .restore_snapshot(
            &serde_json::from_value(state(&w)).unwrap(),
            |_| unreachable!()
        )
        .is_err());
}

fn bot<'a, 'w>(w: &'a World<'w>) -> &'a crt_core::Monster<'w> {
    w.monsters()
        .iter()
        .find(|m| m.kind.id() == "mon_hazmatbot")
        .unwrap()
}

/// BN examines a robot from the saddle. Mount the horse, card the
/// cleaner bot beside it and keep riding. Then dismount and walk away at
/// noon: a CARD_OVERRIDE robot follows the survivor it can see as a pet.
#[test]
fn a_rider_can_card_a_cleaner_bot_that_then_follows_on_foot() {
    let mut raw = rider();
    raw["player"]["worn"] = json!([{"typeid":"backpack"}]);
    raw["player"]["inv"] = carried(&["id_industrial"]);
    raw["active_monsters"]
        .as_array_mut()
        .unwrap()
        .push(json!({"typeid":"mon_hazmatbot","pos_abs":[-5,-7,0],"hp":20}));
    let s = outdoors(raw);
    let mut w = sighted(&s);
    w.mount_animal(East).unwrap();
    assert!(w.is_riding());
    assert_eq!(w.native_animal_following(bot(&w)), None);
    assert!(!w.robot_card(East).unwrap().mech);
    w.swipe_robot_card(East).unwrap();
    assert!(w.is_riding());
    let mut w = resume_from(sighted(&s), &w);
    assert_eq!(w.native_animal_following(bot(&w)), Some(true));
    w.dismount_animal(South).unwrap();
    let start = bot(&w).position;
    for _ in 0..3 {
        w.apply(Action::Step(West));
    }
    for _ in 0..4 {
        w.apply(Action::Wait);
    }
    assert!(bot(&w).position.x < start.x, "{:?}", bot(&w).position);
    resume_from(sighted(&s), &w);
}

/// A card swipe is the only state stored for the robot. A changed or
/// impossible allegiance in the snapshot is rejected without changes.
#[test]
fn saved_allegiance_round_trips_alone_and_rejects_edits() {
    let s = native(idle("mon_hazmatbot", carried(&["id_industrial"]))).unwrap();
    let mut w = current(&s);
    w.swipe_robot_card(East).unwrap();
    let w = restore(&s, &w);
    let original = state(&w);
    let mut count = 0;
    allegiances(&mut original.clone(), &mut |row| {
        assert_eq!(*row, json!({"friendly":true,"pet":1}));
        count += 1;
    });
    assert_eq!(count, 1);
    for edit in [
        json!({"friendly":false,"pet":1}),
        json!({"friendly":true}),
        json!({"friendly":false}),
        json!({"friendly":true,"pet":0}),
    ] {
        let mut edited = original.clone();
        allegiances(&mut edited, &mut |row| *row = edit.clone());
        let mut copy = current(&s);
        assert!(
            copy.restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!())
                .is_err(),
            "{edit}"
        );
    }
}

/// BN stores the accumulated length of the permanent `pet` effect. Keep a
/// length other than one turn only with the new revision flag, and reject
/// a save that has the length but not the flag.
#[test]
fn pet_duration_imports_only_with_the_robot_revision() {
    for seconds in [1, 600] {
        let mut raw = pen("mon_grocerybot", json!([]));
        raw["active_monsters"][0]["effects"]["pet"]["12"]["duration"] = json!(seconds);
        let s = native(raw).unwrap();
        let w = current(&s);
        assert_eq!(w.monsters()[0].pet_effect_seconds(), Some(seconds));
        let source = serde_json::to_value(&s).unwrap();
        assert_eq!(source.to_string().contains("pet_duration"), seconds != 1);
        let mut old = source.clone();
        old.as_object_mut()
            .unwrap()
            .remove("native_robot_controls")
            .unwrap();
        let old: BnSave = serde_json::from_value(old).unwrap();
        assert_eq!(old.build_nearby(data()).is_ok(), seconds == 1);
    }
}

/// BN keeps a carded mech in place until it is piloted, while a carded
/// cleaner bot follows. Card both in daylight, where the survivor stays
/// in sight, walk three squares away and wait: only the bot moves.
#[test]
fn a_carded_mech_stays_while_a_carded_bot_follows() {
    let mut raw = idle(
        "mon_mech_lifter",
        carried(&["id_industrial", "id_industrial"]),
    );
    raw["active_monsters"]
        .as_array_mut()
        .unwrap()
        .push(json!({"typeid":"mon_hazmatbot","pos_abs":[-7,-6,0],"hp":20}));
    let s = outdoors(raw);
    let mut w = sighted(&s);
    assert!(w.robot_card(East).unwrap().mech);
    w.swipe_robot_card(East).unwrap();
    assert!(!w.robot_card(South).unwrap().mech);
    w.swipe_robot_card(South).unwrap();
    let mut w = resume_from(sighted(&s), &w);
    let lifter = w.monsters()[0].position;
    let start = bot(&w).position;
    for _ in 0..3 {
        w.apply(Action::Step(West));
    }
    for _ in 0..4 {
        w.apply(Action::Wait);
    }
    assert_eq!(w.monsters()[0].position, lifter);
    assert!(bot(&w).position.x < start.x, "{:?}", bot(&w).position);
    resume_from(sighted(&s), &w);
}

/// The importer gives every friendly frame its rideable state, but BN
/// opens the battery and pilot entries only with the `pet` effect. Such
/// a lifter takes a card first in v0.200.0 and stays pilotable as before
/// in a v0.199.0 campaign.
#[test]
fn a_friendly_mech_without_the_pet_effect_takes_a_card_first() {
    let mut raw = pen(
        "mon_mech_lifter",
        json!([{"typeid":"id_industrial"},{"typeid":CELL,"charges":500}]),
    );
    raw["active_monsters"][0]
        .as_object_mut()
        .unwrap()
        .remove("effects");
    let s = native(raw).unwrap();
    let old = previous(&s);
    assert!(old.monsters()[0].bn_friendly() && !old.monsters()[0].bn_pet_effect());
    assert_eq!(old.robot_card(East), None);
    assert!(old.mech_status(&old.monsters()[0]).is_some());
    assert!(!old.mech_actions(East).is_empty());
    let mut w = current(&s);
    let cell = ids(&w, CELL)[0];
    assert!(w.mech_status(&w.monsters()[0]).is_none());
    assert!(w.mech_actions(East).is_empty());
    assert!(w
        .change_mech_battery(East, MechAction::Insert(cell))
        .is_err());
    assert!(w.mount_animal(East).is_err());
    assert!(w.robot_card(East).unwrap().item.is_some());
    w.swipe_robot_card(East).unwrap();
    let mut w = restore(&s, &w);
    assert_eq!(w.robot_card(East), None);
    w.change_mech_battery(East, MechAction::Insert(cell))
        .unwrap();
    w.mount_animal(East).unwrap();
    assert!(w.piloting_mech());
    restore(&s, &w);
}

/// BN never unseats a pilot whose frame lacks the `pet` effect, but after
/// leaving it the frame asks for a card again. Pilot such a frame across
/// a save, step out, then check the card and the refused boarding.
#[test]
fn a_piloted_frame_without_the_pet_effect_asks_for_a_card_after_leaving() {
    let mut raw = frame("mon_mech_lifter", 500);
    raw["active_monsters"][0]["effects"]
        .as_object_mut()
        .unwrap()
        .remove("pet");
    raw["active_monsters"].as_array_mut().unwrap().truncate(1);
    raw["player"]["worn"] = json!([{"typeid":"backpack"}]);
    raw["player"]["inv"] = carried(&["id_industrial"]);
    let s = native(raw).unwrap();
    let mut w = current(&s);
    assert!(w.piloting_mech());
    assert!(w.mech_status(w.ridden_animal().unwrap()).is_some());
    let mut w = restore(&s, &w);
    w.dismount_animal(South).unwrap();
    let mut w = restore(&s, &w);
    assert!(w.mech_status(&w.monsters()[0]).is_none());
    assert!(w.mount_animal(North).is_err());
    assert!(w.robot_card(North).unwrap().mech);
    w.swipe_robot_card(North).unwrap();
    let mut w = restore(&s, &w);
    w.mount_animal(North).unwrap();
    assert!(w.piloting_mech());
    restore(&s, &w);
}
