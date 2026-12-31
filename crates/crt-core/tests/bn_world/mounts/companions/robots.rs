//! Security cards, payments and deactivation run in imported worlds with
//! the same clock, attitude and snapshot restore used by a real session.
use super::*;
use crt_core::{
    BotPayment,
    Direction::{North, NorthWest, West},
    MonsterAttitude, PetBagAction, Point, RobotAmmo, RobotAmmoSlot, RobotCard, RobotReload,
    RobotShutdown,
};

#[path = "craft_parts.rs"]
mod craft_parts;
#[path = "gunfire.rs"]
mod gunfire;
#[path = "pulses.rs"]
mod pulses;
#[path = "robot_deploy.rs"]
mod robot_deploy;
#[path = "robot_drops.rs"]
mod robot_drops;
#[path = "robot_items.rs"]
mod robot_items;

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
/// impossible allegiance in the snapshot is rejected without changes. A robot
/// that a control laptop took over is a friend without the `pet` effect, so
/// that state loads in a new game and is refused with the rules of 0.209.0.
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
    let taken = json!({"friendly":true});
    let mut edited = original;
    allegiances(&mut edited, &mut |row| *row = taken.clone());
    let mut copy = current(&s);
    copy.restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!())
        .unwrap();
    assert!(copy.monsters()[0].pet_effect_seconds().is_none());

    let mut old = serde_json::to_value(&s).unwrap();
    rewind(&mut old, "0.209.0");
    let old: BnSave = serde_json::from_value(old).unwrap();
    let mut w = current(&old);
    w.swipe_robot_card(East).unwrap();
    let mut edited = state(&w);
    allegiances(&mut edited, &mut |row| *row = taken.clone());
    assert!(current(&old)
        .restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!())
        .is_err());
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
        rewind(&mut old, "0.199.0");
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

/// The hauler bot is a CARD_OVERRIDE robot with MILITARY_MECH, so BN
/// takes a military card and then makes it an ordinary following pet.
/// Card it in daylight, walk three squares away and wait: it follows,
/// and the world still resumes.
#[test]
fn a_carded_hauler_follows_like_the_cleaner_bot() {
    let s = outdoors(idle("mon_haulerbot", carried(&["id_military"])));
    let mut w = sighted(&s);
    assert!(!w.robot_card(East).unwrap().mech);
    w.swipe_robot_card(East).unwrap();
    let mut w = resume_from(sighted(&s), &w);
    assert_eq!(w.native_animal_following(&w.monsters()[0]), Some(true));
    let start = w.monsters()[0].position;
    for _ in 0..3 {
        w.apply(Action::Step(West));
    }
    for _ in 0..4 {
        w.apply(Action::Wait);
    }
    let end = w.monsters()[0].position;
    assert!(end.x < start.x, "{end:?}");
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
    let w = current(&s);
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

fn cash(charges: &[u32]) -> Value {
    Value::Array(
        charges
            .iter()
            .map(|c| json!({"typeid":"cash_card","charges":c}))
            .collect(),
    )
}

fn grocer<'a, 'w>(w: &'a World<'w>) -> &'a crt_core::Monster<'w> {
    w.monsters()
        .iter()
        .find(|m| m.kind.id() == "mon_grocerybot")
        .unwrap()
}

fn charges(w: &World) -> Vec<u32> {
    ids(w, "cash_card")
        .into_iter()
        .map(|id| w.tool_charges(id).unwrap())
        .collect()
}

/// A grocery bot paid in BN: the `pet` total, the paid time left and the
/// PAID_BOT clock come from the effect and attack records.
fn paid(pet: u32, paid: Option<u32>, clock: Option<Value>) -> Value {
    let mut raw = pen("mon_grocerybot", json!([]));
    let m = &mut raw["active_monsters"][0];
    m["effects"]["pet"]["12"]["duration"] = json!(pet);
    if let Some(seconds) = paid {
        m["effects"]["paid"] =
            json!({"12":{"eff_type":"paid","bp":"num_bp","intensity":1,"duration":seconds}});
    }
    if let Some(clock) = clock {
        m["special_attacks"] = json!({ "PAID_BOT": clock });
    }
    raw
}

/// BN sells a minute for ten cash-card cents and takes no time. Two
/// payments add both the permanent `pet` total and the decaying paid
/// time. The debit drains the lower card id first and keeps the empty
/// card. A payment at move zero survives a save, and so does each step.
#[test]
fn payment_spends_ten_cents_a_minute_and_stacks_both_durations() {
    let s = native(idle("mon_grocerybot", cash(&[125, 1000]))).unwrap();
    let w = current(&s);
    assert!(!grocer(&w).bn_friendly());
    assert_eq!(w.robot_card(East), None);
    assert_eq!(
        w.bot_payment(East),
        Some(BotPayment {
            cents: 1125,
            max_minutes: 112,
            pet_seconds: None,
            paid_seconds: None,
            minutes: 0,
        })
    );
    let mut w = restore(&s, &w);
    let original = state(&w);
    for minutes in [0, 113] {
        assert!(w.pay_robot(East, minutes).is_err());
        assert_eq!(state(&w), original);
    }
    let report = w.pay_robot(East, 5).unwrap();
    assert_eq!(w.elapsed_moves(), 0);
    assert_eq!(
        (report.minutes, report.cents, report.max_minutes),
        (5, 1075, 107)
    );
    assert_eq!(
        (report.pet_seconds, report.paid_seconds),
        (Some(300), Some(300))
    );
    assert_eq!(charges(&w), [75, 1000]);
    let m = grocer(&w);
    assert!(m.bn_friendly() && m.bn_pet_effect());
    assert_eq!(m.attitude(w.player()), MonsterAttitude::Friend);
    let mut w = restore(&s, &w);
    w.advance_time(1000).unwrap();
    let report = w.pay_robot(East, 20).unwrap();
    assert_eq!(charges(&w), [0, 875]);
    assert_eq!(report.pet_seconds, Some(1500));
    assert_eq!(report.paid_seconds, Some(1490));
    restore(&s, &w);
}

/// mattack::check_money_left runs on the bot's turn after the paid time
/// is gone. Pay one minute, stop exactly at its last move and resume:
/// the bot is still a friend. One more move makes it neutral, with no
/// `pet` effect, and the next payment starts a new total.
#[test]
fn a_paid_bot_turns_neutral_one_move_after_its_paid_time() {
    let s = native(idle("mon_grocerybot", cash(&[100]))).unwrap();
    let mut w = current(&s);
    w.pay_robot(East, 1).unwrap();
    w.advance_time(6000).unwrap();
    let mut w = restore(&s, &w);
    let m = grocer(&w);
    assert!(m.bn_friendly() && m.bn_pet_effect());
    assert_eq!(w.paid_bot_seconds(m), None);
    w.advance_time(1).unwrap();
    let w = restore(&s, &w);
    let m = grocer(&w);
    assert!(!m.bn_friendly() && !m.bn_pet_effect());
    assert_ne!(m.attitude(w.player()), MonsterAttitude::Friend);
    let pay = w.bot_payment(East).unwrap();
    assert_eq!((pay.pet_seconds, pay.max_minutes), (None, 9));
    let mut w = w;
    assert_eq!(w.pay_robot(East, 2).unwrap().pet_seconds, Some(120));
    restore(&s, &w);
}

/// On expiry BN drops only the bag contents, on the bot's square, and
/// clears has_bag while the bag, the leash and the name stay. Each of
/// them must still restore. After a new payment the bag can be taken
/// off, but it offers no storage until then. An empty bag keeps has_bag.
#[test]
fn expiry_drops_bag_contents_on_the_bot_square_and_keeps_its_gear() {
    for packed in [true, false] {
        let mut raw = paid(600, Some(30), None);
        raw["player"]["inv"] = cash(&[50]);
        let m = &mut raw["active_monsters"][0];
        m["storage_item"] = json!({"typeid":"backpack"});
        m["tied_item"] = json!({"typeid":"rope_6"});
        m["effects"]["leashed"] =
            json!({"12":{"eff_type":"leashed","bp":"num_bp","duration":1,"intensity":1}});
        if packed {
            m["inv"] = json!([{"typeid":"hammer"},{"typeid":"rock"}]);
        }
        let s = native(raw).unwrap();
        let mut w = current(&s);
        assert_eq!(grocer(&w).pet_effect_seconds(), Some(600));
        assert_eq!(w.paid_bot_seconds(grocer(&w)), Some(30));
        w.rename_pet(East, "Carl").unwrap();
        w.advance_time(3000).unwrap();
        let mut w = restore(&s, &w);
        assert!(grocer(&w).bn_pet_effect());
        w.advance_time(1).unwrap();
        let w = restore(&s, &w);
        let m = grocer(&w);
        assert!(!m.bn_friendly() && !m.bn_pet_effect());
        assert_eq!(m.pet_nickname(), Some("Carl"));
        let on = |kind| {
            w.instances()
                .filter(|it| it.position == Some(m.position) && w.item_id(it.kind) == kind)
                .count()
        };
        assert_eq!(
            (on("hammer"), on("rock")),
            if packed { (1, 1) } else { (0, 0) }
        );
        // Only the survivor's own pack is outside the bot.
        assert_eq!(ids(&w, "backpack").len(), 1);
        let mut w = w;
        w.pay_robot(East, 5).unwrap();
        let m = grocer(&w);
        assert!(w.pet_leash(m).unwrap().leashed);
        let bag = w.pet_bag(m).unwrap();
        assert_eq!((bag.equipped, bag.contents.len()), (!packed, 0));
        if packed {
            assert_eq!(w.pet_bag_actions(East), [PetBagAction::Remove]);
            let mut w = restore(&s, &w);
            w.interact_pet_bag(East, PetBagAction::Remove).unwrap();
            assert_eq!(ids(&w, "backpack").len(), 2);
            assert!(!w.pet_bag(grocer(&w)).unwrap().equipped);
            restore(&s, &w);
        } else {
            assert!(w.pet_bag_actions(East).contains(&PetBagAction::Remove));
        }
    }
}

/// BN keeps the remaining `paid` time and the PAID_BOT clock. A running
/// cooldown delays the first check by its turns, and a disabled attack
/// never ends the friendship. A bot whose paid time is already gone
/// lapses on its first turn.
#[test]
fn imported_paid_time_and_paid_bot_clock_decide_the_first_check() {
    let enabled = json!({"cooldown":0,"enabled":true});
    for (clock, last_friendly) in [
        (None, 0),
        (Some(enabled), 0),
        (Some(json!({"cooldown":1,"enabled":true})), 99),
        (Some(json!({"cooldown":0,"enabled":false})), 5000),
    ] {
        let s = native(paid(60, None, clock.clone())).unwrap();
        let mut w = current(&s);
        if last_friendly > 0 {
            w.advance_time(last_friendly).unwrap();
            let w2 = restore(&s, &w);
            assert!(grocer(&w2).bn_friendly(), "{clock:?}");
        }
        w.advance_time(1).unwrap();
        let w = restore(&s, &w);
        assert_eq!(grocer(&w).bn_friendly(), last_friendly == 5000, "{clock:?}");
    }
    let s = native(paid(600, Some(45), None)).unwrap();
    let w = current(&s);
    assert_eq!(w.bot_payment(East).unwrap().paid_seconds, Some(45));
    assert!(
        !s.warnings().iter().any(|w| w.contains("monster")),
        "{:?}",
        s.warnings()
    );
}

/// The paid time and PAID_BOT clock are v0.200.0 import fields. An older
/// world cannot hold them, and an older campaign neither opens the menu
/// nor restores a paid snapshot. Each fixture has a one-second `pet`
/// effect, which an older world keeps, so only one paid field differs.
#[test]
fn old_revisions_reject_paid_fields_and_payments() {
    let clock = json!({"cooldown":1,"enabled":true});
    for (paid_time, clock, field) in [
        (None, None, None),
        (Some(45), None, Some("paid_duration")),
        (None, Some(clock), Some("paid_bot")),
    ] {
        let s = native(paid(1, paid_time, clock)).unwrap();
        let source = serde_json::to_value(s).unwrap().to_string();
        assert!(!source.contains("pet_duration"));
        for name in ["paid_duration", "paid_bot"] {
            assert_eq!(source.contains(name), field == Some(name), "{name}");
        }
        let mut old: Value = serde_json::from_str(&source).unwrap();
        rewind(&mut old, "0.199.0");
        let old: BnSave = serde_json::from_value(old).unwrap();
        assert_eq!(
            old.build_nearby(data()).is_err(),
            field.is_some(),
            "{field:?}"
        );
    }
    let s = native(idle("mon_grocerybot", cash(&[100]))).unwrap();
    let mut w = previous(&s);
    assert_eq!(w.bot_payment(East), None);
    assert!(w.pay_robot(East, 1).is_err());
    let mut w = current(&s);
    w.pay_robot(East, 1).unwrap();
    let snapshot = serde_json::from_value(state(&w)).unwrap();
    assert!(previous(&s)
        .restore_snapshot(&snapshot, |_| unreachable!())
        .is_err());
}

/// BN opens pay_bot with no cash too, but then offers only to quit. Up
/// to nine cents shows the menu with nothing to buy. The busted grocery
/// bot sells friendship too. A rider can pay, and an ordinary animal or a
/// card robot has no payment menu, before or after its card is swiped.
#[test]
fn payments_refuse_without_whole_minutes_and_ignore_other_robots() {
    for (cards, max) in [(vec![], 0), (vec![9], 0), (vec![0, 10], 1)] {
        let s = native(idle("mon_grocerybot", cash(&cards))).unwrap();
        let mut w = current(&s);
        let pay = w.bot_payment(East).unwrap();
        assert_eq!(pay.max_minutes, max, "{cards:?}");
        if max == 0 {
            assert!(w.pay_robot(East, 1).is_err());
        } else {
            w.pay_robot(East, 1).unwrap();
            assert_eq!(charges(&w), [0, 0]);
        }
    }
    for kind in ["mon_dog", "mon_hazmatbot"] {
        let s = native(idle(kind, cash(&[100]))).unwrap();
        assert_eq!(current(&s).bot_payment(East), None, "{kind}");
    }
    let mut items = cash(&[100]);
    items
        .as_array_mut()
        .unwrap()
        .push(json!({"typeid":"id_industrial"}));
    let s = native(idle("mon_hazmatbot", items)).unwrap();
    let mut w = current(&s);
    w.swipe_robot_card(East).unwrap();
    let w = restore(&s, &w);
    assert!(bot(&w).bn_pet_effect());
    assert_eq!(Some(bot(&w).position), w.player().neighbor(East));
    assert_eq!(w.bot_payment(East), None);
    let s = native(idle("mon_grocerybot_busted", cash(&[100]))).unwrap();
    let mut w = current(&s);
    assert_eq!(w.bot_payment(East).unwrap().max_minutes, 10);
    w.pay_robot(East, 10).unwrap();
    assert!(w.monsters()[0].bn_friendly());
    assert_eq!(charges(&w), [0]);
    restore(&s, &w);
    let mut raw = rider();
    raw["player"]["worn"] = json!([{"typeid":"backpack"}]);
    raw["player"]["inv"] = cash(&[100]);
    raw["active_monsters"]
        .as_array_mut()
        .unwrap()
        .push(json!({"typeid":"mon_grocerybot","pos_abs":[-5,-7,0],"hp":20}));
    let s = native(raw).unwrap();
    let mut w = current(&s);
    w.mount_animal(East).unwrap();
    w.pay_robot(East, 3).unwrap();
    assert!(w.is_riding() && grocer(&w).bn_friendly());
    restore(&s, &w);
}

/// A paid time needs the `pet` effect. Snapshot edits that add paid time
/// to a lapsed or unpaid bot are rejected.
#[test]
fn saved_paid_time_requires_the_pet_effect() {
    let s = native(idle("mon_grocerybot", cash(&[100]))).unwrap();
    let mut w = current(&s);
    w.pay_robot(East, 1).unwrap();
    let original = state(&w);
    let mut count = 0;
    allegiances(&mut original.clone(), &mut |row| {
        assert_eq!(*row, json!({"friendly":true,"pet":60,"paid_until":6000}));
        count += 1;
    });
    assert_eq!(count, 1);
    for edit in [
        json!({"friendly":false,"paid_until":6000}),
        json!({"friendly":true,"paid_until":6000}),
    ] {
        let mut edited = original.clone();
        allegiances(&mut edited, &mut |row| *row = edit.clone());
        assert!(
            current(&s)
                .restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!())
                .is_err(),
            "{edit}"
        );
    }
}

/// BN checks PAID_BOT only while the bot has positive moves. Push a paid
/// bot so that its paid time ends while it still repays the push: it
/// stays friendly and restores until the debt is gone, then lapses on
/// its next turn and still restores.
#[test]
fn a_pushed_bot_lapses_only_after_repaying_the_push() {
    for start in [5970, 5990] {
        let s = native(idle("mon_grocerybot", cash(&[100]))).unwrap();
        let mut w = current(&s);
        w.pay_robot(East, 1).unwrap();
        w.advance_time(start).unwrap();
        assert!(w.push_pet(East).unwrap());
        assert!(w.elapsed_moves() >= 6000, "{}", w.elapsed_moves());
        assert!(grocer(&w).move_debt_hundredths() > 0);
        assert!(grocer(&w).bn_friendly());
        let mut w = restore(&s, &w);
        while grocer(&w).move_debt_hundredths() > 0 {
            assert!(grocer(&w).bn_friendly() && grocer(&w).bn_pet_effect());
            w.advance_time(1).unwrap();
            w = restore(&s, &w);
        }
        w.advance_time(1).unwrap();
        let w = restore(&s, &w);
        assert!(!grocer(&w).bn_friendly() && !grocer(&w).bn_pet_effect());
    }
}

/// The paid time can only grow with the `pet` total, from now or from the
/// imported paid time. A paid time beyond that is a forged snapshot and
/// would overflow the next payment. An import with more paid time than
/// `pet` time still pays and restores.
#[test]
fn saved_paid_time_cannot_exceed_the_bought_minutes() {
    let mut raw = paid(1, Some(45), None);
    raw["player"]["inv"] = cash(&[100]);
    let s = native(raw).unwrap();
    let mut w = current(&s);
    w.pay_robot(East, 1).unwrap();
    let original = state(&w);
    allegiances(&mut original.clone(), &mut |row| {
        assert_eq!(*row, json!({"friendly":true,"pet":61,"paid_until":10500}));
    });
    let mut w = restore(&s, &w);
    w.pay_robot(East, 1).unwrap();
    restore(&s, &w);
    for until in [4500 + 6100 + 1, u64::MAX] {
        let mut edited = original.clone();
        allegiances(&mut edited, &mut |row| row["paid_until"] = json!(until));
        assert!(
            current(&s)
                .restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!())
                .is_err(),
            "{until}"
        );
    }
}

/// A friendly robot without the `pet` effect, as an item deploys most
/// turrets and bots. BN reaches it through mfriend_menu.
fn deployed(kind: &str, ammo: Value) -> Value {
    let mut raw = idle(kind, json!([]));
    let m = &mut raw["active_monsters"][0];
    m["friendly"] = json!(-1);
    m["hp"] = json!(5);
    m["ammo"] = ammo;
    raw
}

fn on(w: &World, at: Point, kind: &str) -> Vec<u64> {
    w.instances()
        .filter(|it| it.position == Some(at) && w.item_id(it.kind) == kind)
        .map(|it| it.id)
        .collect()
}

fn units(w: &World, at: Point, kind: &str) -> u32 {
    w.instances()
        .filter(|it| it.position == Some(at) && w.item_id(it.kind) == kind)
        .map(|it| u32::from(w.pack_charges(it.id).unwrap_or(it.count)))
        .sum()
}

/// Every key named `key` in a snapshot.
fn visit(value: &mut Value, key: &str, f: &mut impl FnMut(&mut serde_json::Map<String, Value>)) {
    match value {
        Value::Object(map) => {
            if map.contains_key(key) {
                f(map);
            }
            for child in map.values_mut() {
                visit(child, key, f);
            }
        }
        Value::Array(rows) => rows.iter_mut().for_each(|row| visit(row, key, f)),
        _ => (),
    }
}

/// BN's deactivate_pet detaches each piece in order: the bag contents
/// and the bag to the survivor's square, the armor to the robot's square,
/// the leash and the tack into the inventory, then the revert item on the
/// robot's square. A PET_MOUNTABLE hauler can carry all of them. Each bag
/// step and the armor cost 200 moves on top of 100. The robot leaves no
/// corpse and no kill, and the world still resumes.
#[test]
fn deactivation_returns_each_piece_to_its_bn_square() {
    let mut raw = pen("mon_haulerbot", json!([]));
    let m = &mut raw["active_monsters"][0];
    m["storage_item"] = json!({"typeid":"backpack"});
    m["inv"] = json!([{"typeid":"hammer"},{"typeid":"rock"}]);
    m["armor_item"] = json!({"typeid":"jacket_leather"});
    m["tied_item"] = json!({"typeid":"rope_6"});
    m["tack_item"] = json!({"typeid":"horse_tack"});
    m["effects"]["leashed"] = effect("leashed", 1);
    m["effects"]["monster_saddled"] = effect("monster_saddled", 1);
    let s = native(raw).unwrap();
    let mut w = current(&s);
    w.rename_pet(East, "Bolt").unwrap();
    let (player, robot) = (w.player(), w.monsters()[0].position);
    // monster::to_item: 4001 - max(1, 4001 * 30 / 120) = 3001.
    assert_eq!((w.monsters()[0].hp, w.monsters()[0].max_hp()), (30, 120));
    let damage = 3001;
    let preview = w.robot_shutdown(East).unwrap();
    assert_eq!(
        preview,
        RobotShutdown {
            item: "bot_haulerbot".into(),
            gear: true,
            bag_contents: true,
            bag: true,
            armor: true,
            leash: true,
            tack: true,
            battery: false,
            ammo: Default::default(),
            moves: 700,
            damage,
            label: Some("Bolt".into()),
            friendly_spawn: true,
        }
    );
    let mut w = restore(&s, &w);
    let (before, cost, kills) = (w.elapsed_moves(), w.elapsed_cost(700), w.kills());
    assert_eq!(w.deactivate_robot(East).unwrap(), preview);
    assert_eq!(w.elapsed_moves() - before, u64::from(cost));
    assert!(w.monsters().is_empty() && w.corpses().next().is_none());
    assert_eq!(w.kills(), kills);
    for kind in ["hammer", "rock", "backpack"] {
        assert_eq!(on(&w, player, kind).len(), 1, "{kind}");
    }
    for kind in ["jacket_leather", "bot_haulerbot"] {
        assert_eq!(on(&w, robot, kind).len(), 1, "{kind}");
    }
    for kind in ["rope_6", "horse_tack"] {
        let carried = ids(&w, kind);
        assert_eq!(carried.len(), 1, "{kind}");
        assert_eq!(w.instance(carried[0]).unwrap().position, None, "{kind}");
    }
    let mut w = restore(&s, &w);
    w.advance_time(100).unwrap();
    assert!(w.monsters().is_empty());
    restore(&s, &w);
}

/// BN drops the ammo map beside the revert item unless the robot is
/// INTERIOR_AMMO. Count-by-charges rounds form one stack, while a tool
/// such as a science bot's manhack drops as separate items. Each robot
/// waits first, so a native check may already have recorded its slot.
#[test]
fn deactivation_drops_ammo_as_bn_counts_it() {
    for (kind, ammo, item, drops) in [
        (
            "mon_turret_light",
            json!({"9mmfmj":90}),
            "bot_turret_light",
            vec![("9mmfmj", 1, 90)],
        ),
        (
            "mon_science_bot",
            json!({"bot_manhack":5}),
            "bot_science_bot",
            vec![("bot_manhack", 5, 5)],
        ),
        (
            "mon_grenade_hack",
            json!({"grenade":1}),
            "bot_grenade_hack",
            vec![("grenade", 0, 0)],
        ),
        (
            "mon_secubot",
            json!({"556":0}),
            "bot_secubot",
            vec![("556", 0, 0)],
        ),
    ] {
        let s = native(deployed(kind, ammo)).unwrap();
        let mut w = current(&s);
        w.advance_time(600).unwrap();
        let mut w = restore(&s, &w);
        let robot = w.monsters()[0].position;
        let preview = w.robot_shutdown(East).unwrap();
        assert!(!preview.gear && !preview.friendly_spawn, "{kind}");
        assert_eq!(preview.moves, 100);
        let before = w.elapsed_moves();
        let cost = w.elapsed_cost(100);
        w.deactivate_robot(East).unwrap();
        assert_eq!(w.elapsed_moves() - before, u64::from(cost));
        assert_eq!(on(&w, robot, item).len(), 1, "{kind}");
        for (id, items, count) in drops {
            assert_eq!(on(&w, robot, id).len(), items, "{kind}");
            assert_eq!(units(&w, robot, id), count, "{kind}");
        }
        let mut w = restore(&s, &w);
        w.advance_time(10).unwrap();
        restore(&s, &w);
    }
}

/// BN's monster::normalize_ammo splits a legacy round count by the
/// starting proportions: `old * n / (100 * total)`. A turret saved with
/// 9000 must drop 90 rounds. An unknown ammo id is left out with a
/// warning, and the known round beside it still drops.
#[test]
fn legacy_and_unknown_robot_ammo_import_as_bn_reads_it() {
    for (ammo, rounds, warned) in [
        (json!(9000), 90, false),
        (json!({"9mmfmj":40,"no_such_round":3}), 40, true),
    ] {
        let s = native(deployed("mon_turret_light", ammo)).unwrap();
        let warning = s
            .warnings()
            .iter()
            .any(|w| w == "Unknown robot ammunition was omitted.");
        assert_eq!(warning, warned, "{:?}", s.warnings());
        let mut w = current(&s);
        let robot = w.monsters()[0].position;
        let preview = w.robot_shutdown(East).unwrap();
        assert_eq!(
            preview.ammo.into_iter().collect::<Vec<_>>(),
            [("9mmfmj".to_owned(), rounds)]
        );
        w.deactivate_robot(East).unwrap();
        assert_eq!(units(&w, robot, "9mmfmj"), rounds);
        restore(&s, &w);
    }
}

/// Legacy values arrive as hundredths of a round. Multiplying before
/// splitting among slots must not wrap a huge input into a valid load.
#[test]
fn legacy_robot_ammo_is_bounded_after_scaling() {
    for n in [6_553_600_i64, i64::MAX] {
        let err = native(deployed("mon_turret_light", json!(n))).unwrap_err();
        assert!(format!("{err:#}").contains("invalid BN robot ammo"));
    }
    let s = native(deployed("mon_turret_light", json!(6_553_599))).unwrap();
    let w = reloading(&s);
    assert_eq!(turret_ammo(&w), [("9mmfmj".to_owned(), 65_535)]);
}

/// A carded mech has no bag, armor or leash. Its battery keeps its charge
/// and drops on the survivor's square, and the frame becomes its item.
#[test]
fn a_carded_mech_drops_its_battery_at_the_survivors_feet() {
    let mut items = carried(&["id_industrial"]);
    items
        .as_array_mut()
        .unwrap()
        .push(json!({"typeid":CELL,"charges":500}));
    let s = native(idle("mon_mech_lifter", items)).unwrap();
    let mut w = current(&s);
    assert_eq!(w.robot_shutdown(East), None);
    w.swipe_robot_card(East).unwrap();
    let cell = ids(&w, CELL)[0];
    w.change_mech_battery(East, MechAction::Insert(cell))
        .unwrap();
    let mut w = restore(&s, &w);
    let (player, robot) = (w.player(), w.monsters()[0].position);
    let report = w.deactivate_robot(East).unwrap();
    assert!(report.gear && report.battery && report.friendly_spawn);
    assert_eq!(
        (report.item.as_str(), report.moves),
        ("bot_mech_lifter", 100)
    );
    assert_eq!(on(&w, player, CELL), [cell]);
    assert_eq!(w.battery(cell).unwrap().charges, 500);
    assert_eq!(on(&w, robot, "bot_mech_lifter").len(), 1);
    restore(&s, &w);
}

/// BN's i_add never refuses a leash, but CRT cannot carry one without
/// room. A survivor with no pack, a wielded hammer and as many ropes around
/// the body as BN allows finds the rope at their feet instead.
#[test]
fn a_leash_without_room_lands_at_the_survivors_feet() {
    let mut raw = pen("mon_hazmatbot", json!([]));
    raw["player"]["worn"] = json!([{"typeid":"rope_6"},{"typeid":"rope_6"}]);
    raw["player"]["weapon"] = json!({"typeid":"hammer"});
    let m = &mut raw["active_monsters"][0];
    m["tied_item"] = json!({"typeid":"rope_6"});
    m["effects"]["tied"] = effect("tied", 1);
    let s = native(raw).unwrap();
    let mut w = current(&s);
    w.set_manual_pickup(true);
    let player = w.player();
    let report = w.deactivate_robot(East).unwrap();
    // BN's label ignores `tied`; only `leashed` names the removed items.
    assert!(report.leash && !report.gear);
    assert_eq!(report.moves, 100);
    assert_eq!(on(&w, player, "rope_6").len(), 1);
    let mut next = current(&s);
    next.set_manual_pickup(true);
    resume_from(next, &w);
}

/// BN offers no deactivation for a hostile robot, a grocery bot, a mech or
/// utility robot before its card, or an animal. CRT also refuses a robot
/// that a BN mission tracks, because the mission must still find it. A
/// v0.199.0 campaign has no deactivation. Each refusal leaves the world
/// unchanged, and the same turret without the mission tag is accepted.
#[test]
fn deactivation_refusals_change_nothing() {
    let mut tracked = deployed("mon_turret_light", json!({"9mmfmj":90}));
    tracked["active_monsters"][0]["mission_id"] = json!(7);
    let cases = [
        native(idle("mon_turret_light", json!([]))).unwrap(),
        native(paid(1, Some(60), None)).unwrap(),
        native(deployed("mon_hazmatbot", json!(null))).unwrap(),
        native(deployed("mon_mech_lifter", json!(null))).unwrap(),
        native(pen("mon_dog", json!([]))).unwrap(),
        native(tracked).unwrap(),
    ];
    for (i, s) in cases.iter().enumerate() {
        let mut w = current(s);
        let original = state(&w);
        assert_eq!(w.robot_shutdown(East), None, "{i}");
        assert!(w.deactivate_robot(East).is_err(), "{i}");
        assert_eq!(state(&w), original, "{i}");
    }
    let s = native(deployed("mon_turret_light", json!({"9mmfmj":90}))).unwrap();
    assert!(current(&s).deactivate_robot(East).is_ok());
    let mut w = previous(&s);
    assert_eq!(w.robot_shutdown(East), None);
    assert!(w.deactivate_robot(East).is_err());
}

/// BN's examine refuses every creature while mounted. Mount the horse
/// east of the survivor: the friendly turret then sits northwest of the
/// saddle, and both the preview and the command there must be refused
/// without changes. After dismounting west the same turret is north of
/// the survivor and can be deactivated.
#[test]
fn a_rider_cannot_deactivate_an_adjacent_turret() {
    let mut raw = rider();
    raw["active_monsters"]
        .as_array_mut()
        .unwrap()
        .push(json!({"typeid":"mon_turret_light","friendly":-1,"hp":30,"pos_abs":[-7,-8,0]}));
    let s = native(raw).unwrap();
    let mut w = current(&s);
    w.mount_animal(East).unwrap();
    let turret = w.monsters()[1].position;
    assert_eq!(w.player().neighbor(NorthWest), Some(turret));
    let original = state(&w);
    assert_eq!(w.robot_shutdown(NorthWest), None);
    assert!(w.deactivate_robot(NorthWest).is_err());
    assert_eq!(state(&w), original);
    w.dismount_animal(West).unwrap();
    assert_eq!(w.player().neighbor(North), Some(turret));
    assert!(w.robot_shutdown(North).is_some());
    w.deactivate_robot(North).unwrap();
    restore(&s, &w);
}

/// The robot ammo map is a v0.200.0 import field and the only new field
/// in this fixture. An older world cannot hold it. INTERIOR_AMMO uses
/// a separate sealed payload in new imports. A snapshot whose mount rules are
/// rewritten to the v0.199.0 values still fails, on the lifecycle mark.
#[test]
fn old_revisions_reject_robot_ammo_and_deactivation() {
    for (kind, ammo, field) in [
        ("mon_turret_light", json!({"9mmfmj":90}), true),
        ("mon_turret_light", json!({"9mmfmj":0}), false),
        ("mon_grenade_hack", json!({"grenade":1}), false),
    ] {
        let s = native(deployed(kind, ammo)).unwrap();
        let source = serde_json::to_value(&s).unwrap().to_string();
        assert_eq!(source.contains("robot_ammo"), field, "{kind}");
        let mut old: Value = serde_json::from_str(&source).unwrap();
        rewind(&mut old, "0.199.0");
        let payload = kind == "mon_grenade_hack";
        assert_eq!(source.contains("robot_payload"), payload, "{kind}");
        let old: BnSave = serde_json::from_value(old).unwrap();
        assert_eq!(
            old.build_nearby(data()).is_err(),
            field || payload,
            "{kind}"
        );
    }
    let s = native(deployed("mon_turret_light", json!({"9mmfmj":90}))).unwrap();
    let mut w = current(&s);
    let mut rules = state(&w);
    let original = state(&previous(&s));
    w.deactivate_robot(East).unwrap();
    let mut snapshot = state(&w);
    for value in [&mut rules, &mut snapshot] {
        visit(value, "robot_controls", &mut |m| {
            m.remove("robot_controls");
        });
    }
    // Without the mark the rewritten rules match an older campaign.
    let mut old = previous(&s);
    old.restore_snapshot(&serde_json::from_value(rules).unwrap(), |_| unreachable!())
        .unwrap();
    let mut old = previous(&s);
    let error = old
        .restore_snapshot(
            &serde_json::from_value(snapshot).unwrap(),
            |_| unreachable!(),
        )
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("invalid robot deactivation history"),
        "{error:#}"
    );
    assert_eq!(state(&old), original);
}

/// The robot item revision needs the robot controls under it. Remove
/// only `native_robot_controls` from an import without robot fields: the
/// world is refused on the item revision check. Removing both flags is
/// the accepted control.
#[test]
fn robot_items_without_robot_controls_are_refused() {
    let s = native(deployed("mon_turret_light", json!({"9mmfmj":0}))).unwrap();
    let source = serde_json::to_value(s).unwrap();
    assert!(!source.to_string().contains("robot_ammo"));
    let mut mixed = source.clone();
    mixed
        .as_object_mut()
        .unwrap()
        .remove("native_robot_controls")
        .unwrap();
    let mixed: BnSave = serde_json::from_value(mixed).unwrap();
    let error = mixed.build_nearby(data()).unwrap_err();
    assert!(
        format!("{error:#}").contains("invalid BN robot item revision"),
        "{error:#}"
    );
    let mut old = source;
    rewind(&mut old, "0.199.0");
    let old: BnSave = serde_json::from_value(old).unwrap();
    old.build_nearby(data()).unwrap();
}

/// The lifecycle keeps the slot of a deactivated robot. Dropping that
/// record, or moving it to a living robot, leaves the population and the
/// kill count inconsistent, so the snapshot is rejected unchanged.
#[test]
fn a_forged_deactivation_record_is_rejected() {
    let mut raw = deployed("mon_turret_light", json!({"9mmfmj":90}));
    raw["active_monsters"]
        .as_array_mut()
        .unwrap()
        .push(json!({"typeid":"mon_turret_light","friendly":-1,"hp":30,"pos_abs":[-7,-8,0]}));
    let s = native(raw).unwrap();
    let mut w = current(&s);
    w.deactivate_robot(East).unwrap();
    let original = state(&w);
    let mut forged = Vec::new();
    let mut cleared = original.clone();
    visit(&mut cleared, "deactivated", &mut |m| {
        m.remove("deactivated");
    });
    forged.push(cleared);
    let mut moved = original.clone();
    visit(&mut moved, "changed", &mut |m| {
        let changed = m["changed"].as_object_mut().unwrap();
        let (slot, fate) = changed
            .iter()
            .next()
            .map(|(k, v)| (k.clone(), v.clone()))
            .unwrap();
        changed.remove(&slot);
        changed.insert(if slot == "0" { "1" } else { "0" }.into(), fate);
    });
    forged.push(moved);
    for (i, edited) in forged.into_iter().enumerate() {
        assert_ne!(edited, original, "{i}");
        let mut copy = current(&s);
        assert!(
            copy.restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!())
                .is_err(),
            "{i}"
        );
    }
    restore(&s, &w);
}

/// BN's monster::ammo_slot_items widens a slot with the robot's `gun`
/// attack. An explicit `ammo_type` list is kept as it is. A fake turret
/// gun gives its default round first, then every round of its caliber,
/// which CRT sorts by id. A robot without a gun attack only takes the
/// slot id itself.
#[test]
fn robot_ammo_slots_follow_the_gun_attack() {
    let data = data();
    let slots = |monster: &str, slot: &str| {
        data.ammo_slot_items(data.monster_definition(monster).unwrap(), slot)
    };
    assert_eq!(slots("mon_secubot", "556"), ["556"]);
    assert_eq!(slots("mon_chickenbot", "40x46mm_m433"), ["40x46mm_m433"]);
    let light = slots("mon_turret_light", "9mmfmj");
    assert_eq!(light[..2], ["9mmfmj", "9mm"]);
    let mut rest = data.caliber_ammo("9mm");
    rest.retain(|id| !["9mmfmj", "9mm"].contains(id));
    assert!(rest.len() >= 3, "{rest:?}");
    assert_eq!(light[2..], rest);
}

/// The v0.201.0 rules on top of the robot controls.
fn reloading(s: &BnSave) -> World<'static> {
    let mut w = current(s);
    w.enable_native_robot_items().unwrap();
    w
}

fn reloaded(s: &BnSave, w: &World) -> World<'static> {
    resume_from(reloading(s), w)
}

/// A friendly light turret east of a survivor who carries loose rounds.
fn armed_turret(ammo: Value, rounds: u32) -> BnSave {
    let mut raw = deployed("mon_turret_light", ammo);
    raw["player"]["inv"] = if rounds == 0 {
        json!([])
    } else {
        json!([{"typeid":"9mmfmj","charges":rounds}])
    };
    native(raw).unwrap()
}

/// The loose rounds of `kind` the survivor carries.
fn carried_rounds(w: &World, kind: &str) -> u32 {
    w.instances()
        .filter(|it| it.position.is_none() && w.item_id(it.kind) == kind)
        .map(|it| u32::from(w.pack_charges(it.id).unwrap()))
        .sum()
}

/// The robot's live ammo map.
fn turret_ammo(w: &World) -> Vec<(String, u32)> {
    w.robot_ammo(&w.monsters()[0]).into_iter().collect()
}

/// BN #9909's `half` to `reloaded` case: a light turret holds 40 of 90
/// rounds and the survivor carries 80. Reload loads the missing 50 and
/// leaves 30 for 100 moves. A full turret refuses without spending time.
/// Unload returns all 90 rounds for 100 moves. Each step is resumed in a
/// fresh world, where the loaded rounds are the only state of the actor,
/// and deactivation then drops what the turret holds at that moment.
#[test]
fn a_half_turret_reloads_to_full_and_unloads_every_round() {
    let s = armed_turret(json!({"9mmfmj":40}), 80);
    let mut w = reloading(&s);
    let preview = w.robot_reload(East).unwrap();
    assert_eq!(
        preview,
        RobotReload {
            slots: vec![RobotAmmoSlot {
                slot: "9mmfmj".into(),
                capacity: 90,
                loaded: 40,
                shown: "9mmfmj".into(),
                ammo: vec![RobotAmmo {
                    id: "9mmfmj".into(),
                    count: 40,
                }],
                carried: vec![RobotAmmo {
                    id: "9mmfmj".into(),
                    count: 80,
                }],
            }],
            moves: 100,
        }
    );
    assert_eq!(preview.reload_options().collect::<Vec<_>>(), [(0, 0)]);
    let (before, cost) = (w.elapsed_moves(), w.elapsed_cost(100));
    let change = w.reload_robot(East, "9mmfmj", "9mmfmj").unwrap();
    assert_eq!(
        (change.count, change.unloaded, change.moves),
        (50, false, 100)
    );
    assert_eq!(w.elapsed_moves() - before, u64::from(cost));
    assert_eq!(carried_rounds(&w, "9mmfmj"), 30);
    assert_eq!(turret_ammo(&w), [("9mmfmj".to_owned(), 90)]);

    let mut w = reloaded(&s, &w);
    let full = w.robot_reload(East).unwrap();
    assert!(full.full() && full.reload_options().next().is_none());
    let original = state(&w);
    assert!(w.reload_robot(East, "9mmfmj", "9mmfmj").is_err());
    assert_eq!(state(&w), original);

    let (before, cost) = (w.elapsed_moves(), w.elapsed_cost(100));
    let change = w.unload_robot(East, "9mmfmj", "9mmfmj").unwrap();
    assert_eq!((change.count, change.unloaded), (90, true));
    assert_eq!(w.elapsed_moves() - before, u64::from(cost));
    assert_eq!(carried_rounds(&w, "9mmfmj"), 120);
    assert!(turret_ammo(&w).is_empty());
    let empty = w.robot_reload(East).unwrap();
    assert!(empty.unload_options().next().is_none());
    assert!(w.unload_robot(East, "9mmfmj", "9mmfmj").is_err());

    let mut w = reloaded(&s, &w);
    w.reload_robot(East, "9mmfmj", "9mmfmj").unwrap();
    assert_eq!(carried_rounds(&w, "9mmfmj"), 30);
    let mut w = reloaded(&s, &w);
    let robot = w.monsters()[0].position;
    assert_eq!(
        w.robot_shutdown(East)
            .unwrap()
            .ammo
            .into_iter()
            .collect::<Vec<_>>(),
        [("9mmfmj".to_owned(), 90)]
    );
    w.deactivate_robot(East).unwrap();
    assert_eq!(units(&w, robot, "9mmfmj"), 90);
    reloaded(&s, &w);
}

/// An unloaded turret drops nothing when it is deactivated. BN reads the
/// live ammo map, not `starting_ammo`, at that moment.
#[test]
fn an_unloaded_turret_drops_no_rounds() {
    let s = armed_turret(json!({"9mmfmj":90}), 0);
    let mut w = reloading(&s);
    w.unload_robot(East, "9mmfmj", "9mmfmj").unwrap();
    let mut w = reloaded(&s, &w);
    let robot = w.monsters()[0].position;
    assert!(w.robot_shutdown(East).unwrap().ammo.is_empty());
    w.deactivate_robot(East).unwrap();
    assert_eq!(units(&w, robot, "9mmfmj"), 0);
    assert_eq!(carried_rounds(&w, "9mmfmj"), 90);
}

/// BN's i_add_or_drop leaves what the survivor cannot carry at their
/// feet. Without a pack and with a hammer in hand, the unloaded rounds
/// stay on the survivor's square in manual pickup, still for 100 moves.
#[test]
fn unloaded_rounds_without_room_land_at_the_survivors_feet() {
    let mut raw = deployed("mon_turret_light", json!({"9mmfmj":90}));
    raw["player"]["worn"] = json!([]);
    raw["player"]["weapon"] = json!({"typeid":"hammer"});
    let s = native(raw).unwrap();
    let mut w = reloading(&s);
    w.set_manual_pickup(true);
    let (player, before, cost) = (w.player(), w.elapsed_moves(), w.elapsed_cost(100));
    w.unload_robot(East, "9mmfmj", "9mmfmj").unwrap();
    assert_eq!(w.elapsed_moves() - before, u64::from(cost));
    assert_eq!(units(&w, player, "9mmfmj"), 90);
    assert_eq!(carried_rounds(&w, "9mmfmj"), 0);
    let mut next = reloading(&s);
    next.set_manual_pickup(true);
    resume_from(next, &w);
}

/// BN offers reload only through pet_menu and mfriend_menu, on a
/// DROPS_AMMO robot with `starting_ammo`. Without compatible rounds the
/// entry stays and says so, but loading is refused for free. A hostile
/// turret, an INTERIOR_AMMO drone and a robot-controls campaign have no
/// entry. The armed turret under the new rules is the accepted control.
#[test]
fn reload_refusals_change_nothing() {
    let s = armed_turret(json!({"9mmfmj":40}), 0);
    let mut w = reloading(&s);
    let preview = w.robot_reload(East).unwrap();
    assert!(!preview.full() && preview.slots[0].carried.is_empty());
    let original = state(&w);
    assert!(w.reload_robot(East, "9mmfmj", "9mmfmj").is_err());
    assert_eq!(state(&w), original);

    let mut idle_turret = idle("mon_turret_light", json!([]));
    idle_turret["player"]["inv"] = json!([{"typeid":"9mmfmj","charges":80}]);
    for (i, s) in [
        native(idle_turret).unwrap(),
        native(deployed("mon_grenade_hack", json!({"grenade":1}))).unwrap(),
    ]
    .iter()
    .enumerate()
    {
        let mut w = reloading(s);
        let original = state(&w);
        assert_eq!(w.robot_reload(East), None, "{i}");
        assert!(w.reload_robot(East, "9mmfmj", "9mmfmj").is_err(), "{i}");
        assert_eq!(state(&w), original, "{i}");
    }
    let s = armed_turret(json!({"9mmfmj":40}), 80);
    let mut old = current(&s);
    assert_eq!(old.robot_reload(East), None);
    assert!(old.reload_robot(East, "9mmfmj", "9mmfmj").is_err());
    assert!(reloading(&s).reload_robot(East, "9mmfmj", "9mmfmj").is_ok());
}

/// A light turret that a BN mission tracks. CRT keeps it from being
/// deactivated, but BN's game::examine checks no mission before it opens
/// mfriend_menu, so reload and unload stay. The turret loads the missing
/// 50 rounds, survives a restore, and then still has no Deactivate entry.
#[test]
fn a_mission_turret_reloads_but_never_deactivates() {
    let mut raw = deployed("mon_turret_light", json!({"9mmfmj":40}));
    raw["active_monsters"][0]["mission_id"] = json!(7);
    raw["player"]["inv"] = json!([{"typeid":"9mmfmj","charges":80}]);
    let s = native(raw).unwrap();
    let mut w = reloading(&s);
    assert_eq!(w.robot_shutdown(East), None);
    assert_eq!(w.robot_reload(East).unwrap().slots[0].loaded, 40);
    w.reload_robot(East, "9mmfmj", "9mmfmj").unwrap();
    assert_eq!(turret_ammo(&w), [("9mmfmj".to_owned(), 90)]);
    assert_eq!(carried_rounds(&w, "9mmfmj"), 30);
    let mut w = reloaded(&s, &w);
    assert_eq!(w.robot_shutdown(East), None);
    assert!(w.deactivate_robot(East).is_err());
    w.unload_robot(East, "9mmfmj", "9mmfmj").unwrap();
    assert_eq!(carried_rounds(&w, "9mmfmj"), 120);
    reloaded(&s, &w);
}

/// A saved ammo map must fit the turret. Edit the reloaded snapshot to
/// hold 91 rounds, or a 5.56 round that the light turret's gun does not
/// take, or a zero count: each restore is refused on the ammo check. The
/// unedited snapshot is the accepted control.
#[test]
fn edited_robot_ammo_is_refused() {
    let s = armed_turret(json!({"9mmfmj":40}), 80);
    let mut w = reloading(&s);
    w.reload_robot(East, "9mmfmj", "9mmfmj").unwrap();
    let original = state(&w);
    for edit in [
        json!({"9mmfmj":91}),
        json!({"9mmfmj":80,"556":5}),
        json!({"9mmfmj":90,"9mm":0}),
    ] {
        let mut edited = original.clone();
        let mut seen = 0;
        visit(&mut edited, "robot_ammo", &mut |m| {
            if m.contains_key("ready") {
                m.insert("robot_ammo".into(), edit.clone());
                seen += 1;
            }
        });
        assert_eq!(seen, 1, "{edit}");
        let mut copy = reloading(&s);
        let before = state(&copy);
        let error = copy
            .restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!())
            .unwrap_err();
        assert!(
            format!("{error:#}").contains("invalid robot ammo"),
            "{edit}: {error:#}"
        );
        assert_eq!(state(&copy), before, "{edit}");
    }
    reloaded(&s, &w);
}

/// A robot-controls campaign cannot hold a loaded ammo timer. Strip the
/// new rule hash from a reloaded snapshot so the mount rules match the
/// v0.200.0 campaign: the actor check still refuses it. The same edit on
/// a snapshot without a reload restores.
#[test]
fn robot_controls_campaigns_refuse_the_ammo_timer() {
    let s = armed_turret(json!({"9mmfmj":40}), 80);
    let strip = |w: &World| {
        let mut snapshot = state(w);
        visit(&mut snapshot, "robot_items", &mut |m| {
            m.remove("robot_items");
        });
        serde_json::from_value(snapshot).unwrap()
    };
    let w = reloading(&s);
    current(&s)
        .restore_snapshot(&strip(&w), |_| unreachable!())
        .unwrap();
    let mut w = reloading(&s);
    w.reload_robot(East, "9mmfmj", "9mmfmj").unwrap();
    let mut old = current(&s);
    let error = old
        .restore_snapshot(&strip(&w), |_| unreachable!())
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("invalid robot ammo"),
        "{error:#}"
    );
}

/// BN's examine refuses every creature while mounted, reload included.
/// From the saddle the turret northwest has no reload entry and the
/// command changes nothing. After dismounting west the same turret, now
/// north, offers it.
#[test]
fn a_rider_cannot_reload_an_adjacent_turret() {
    let mut raw = rider();
    raw["active_monsters"].as_array_mut().unwrap().push(
        json!({"typeid":"mon_turret_light","friendly":-1,"hp":30,"pos_abs":[-7,-8,0],
            "ammo":{"9mmfmj":40}}),
    );
    let s = native(raw).unwrap();
    let mut w = reloading(&s);
    w.mount_animal(East).unwrap();
    let original = state(&w);
    assert_eq!(w.robot_reload(NorthWest), None);
    assert!(w.unload_robot(NorthWest, "9mmfmj", "9mmfmj").is_err());
    assert_eq!(state(&w), original);
    w.dismount_animal(West).unwrap();
    assert!(w.robot_reload(North).is_some());
    w.unload_robot(North, "9mmfmj", "9mmfmj").unwrap();
    reloaded(&s, &w);
}

/// A military dispatch keeps five slots of whole hack drones, sorted by
/// id. With 18 of 20 grenade hacks and three carried, reload takes two
/// whole items and leaves one. Unloading ten C-4 hacks returns ten whole
/// items, carried or at the survivor's feet. Both cost 100 moves.
#[test]
fn a_dispatch_reloads_and_unloads_whole_drones() {
    let mut raw = deployed(
        "mon_dispatch_military",
        json!({"bot_c4_hack":10,"bot_flashbang_hack":10,"bot_gasbomb_hack":10,
            "bot_grenade_hack":18,"bot_mininuke_hack":1}),
    );
    raw["player"]["inv"] = carried(&["bot_grenade_hack"; 3]);
    let s = native(raw).unwrap();
    let mut w = reloading(&s);
    let preview = w.robot_reload(East).unwrap();
    let slots: Vec<_> = preview.slots.iter().map(|s| s.slot.as_str()).collect();
    assert_eq!(
        slots,
        [
            "bot_c4_hack",
            "bot_flashbang_hack",
            "bot_gasbomb_hack",
            "bot_grenade_hack",
            "bot_mininuke_hack"
        ]
    );
    assert_eq!(preview.reload_options().collect::<Vec<_>>(), [(3, 0)]);
    assert_eq!(preview.slots[3].carried[0].count, 3);
    assert_eq!(preview.unload_options().count(), 5);
    let (before, cost) = (w.elapsed_moves(), w.elapsed_cost(100));
    let change = w
        .reload_robot(East, "bot_grenade_hack", "bot_grenade_hack")
        .unwrap();
    assert_eq!(change.count, 2);
    assert_eq!(w.elapsed_moves() - before, u64::from(cost));
    let w2 = &w;
    let carried_hacks = |kind: &str| {
        w2.instances()
            .filter(|it| it.position.is_none() && w2.item_id(it.kind) == kind)
            .count()
    };
    assert_eq!(carried_hacks("bot_grenade_hack"), 1);
    assert_eq!(w.robot_ammo(&w.monsters()[0])["bot_grenade_hack"], 20);

    let mut w = reloaded(&s, &w);
    let (before, cost) = (w.elapsed_moves(), w.elapsed_cost(100));
    let change = w.unload_robot(East, "bot_c4_hack", "bot_c4_hack").unwrap();
    assert_eq!(change.count, 10);
    assert_eq!(w.elapsed_moves() - before, u64::from(cost));
    let c4 = ids(&w, "bot_c4_hack");
    assert_eq!(c4.len(), 10);
    let player = w.player();
    assert!(c4.iter().all(|&id| {
        let at = w.instance(id).unwrap().position;
        at.is_none() || at == Some(player)
    }));
    assert!(!w.robot_ammo(&w.monsters()[0]).contains_key("bot_c4_hack"));
    reloaded(&s, &w);
}

/// Reload spends the carried pack with the lowest id first. BN walks its
/// inventory in its own order, which CRT has no copy of. Carry 30 and 50
/// rounds: loading 50 empties the 30-round pack and leaves 30 in the
/// other. (A wielded copy would go first, but CRT cannot wield ammo.)
#[test]
fn reload_spends_the_lowest_id_pack_first() {
    let mut raw = deployed("mon_turret_light", json!({"9mmfmj":40}));
    raw["player"]["inv"] = json!([{"typeid":"9mmfmj","charges":30},
        {"typeid":"9mmfmj","charges":50}]);
    let s = native(raw).unwrap();
    let mut w = reloading(&s);
    let packs = |w: &World| -> Vec<(u64, u16)> {
        let mut ids = ids(w, "9mmfmj");
        ids.sort_unstable();
        ids.into_iter()
            .map(|id| (id, w.pack_charges(id).unwrap()))
            .collect()
    };
    let before = packs(&w);
    assert_eq!(before.iter().map(|p| p.1).collect::<Vec<_>>(), [30, 50]);
    w.reload_robot(East, "9mmfmj", "9mmfmj").unwrap();
    assert_eq!(packs(&w), [(before[1].0, 30)]);
    reloaded(&s, &w);
}

/// An INTERIOR_AMMO drone keeps its payload inside, and BN offers no
/// reload for it. A grenade hack's snapshot edited to carry the ammo
/// timer is refused on the ammo check.
#[test]
fn an_interior_ammo_drone_cannot_hold_the_ammo_timer() {
    let s = native(deployed("mon_grenade_hack", json!({"grenade":1}))).unwrap();
    let w = reloading(&s);
    let mut edited = state(&w);
    let mut seen = 0;
    // An idle drone saves no timers, so add the whole record.
    assert_eq!(w.monsters()[0].definition.unwrap().id, "mon_grenade_hack");
    visit(&mut edited, "slot", &mut |m| {
        if m["slot"] == json!(0) && !m.contains_key("timers") {
            m.insert(
                "timers".into(),
                json!({"ready":{},"holding_until":0,"robot_ammo":{"grenade":1}}),
            );
            seen += 1;
        }
    });
    assert_eq!(seen, 1);
    let mut copy = reloading(&s);
    let error = copy
        .restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!())
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("invalid robot ammo"),
        "{error:#}"
    );
}
