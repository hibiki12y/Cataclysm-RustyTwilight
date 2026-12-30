//! Select and split real imported items. A save in the middle of a number
//! must behave the same way as entering it without leaving the menu.
use super::leash::{pen_with, reload};
use super::*;
use crate::{checkpoint, mission::CampaignRules};
use crt_core::{Direction, PetStashChoice};
use serde_json::json;

fn loaded(name: &str, rules: CampaignRules, contents: usize) -> Session<'static> {
    pen_with(
        name,
        Start {
            campaign_rules: rules,
            ..Start::default()
        },
        |save| {
            save["active_monsters"].as_array_mut().unwrap().truncate(1);
            let dog = &mut save["active_monsters"][0];
            dog["storage_item"] = json!({"typeid":"fanny"});
            dog["inv"] = json!(vec![json!({"typeid":"rock","charges":1}); contents]);
            save["player"]["worn"] = json!([{"typeid":"backpack"},{"typeid":"jacket_leather"}]);
            save["player"]["inv"] = json!([
                {"typeid":"bandages","charges":3},
                {"typeid":"9mm","charges":50},
                {"typeid":"chocolate","charges":3},
                {"typeid":"rope_6","charges":1},
                {"typeid":"rock","charges":1}
            ]);
        },
    )
}

fn focus(s: &mut Session<'_>, kind: &str) -> u64 {
    let items = s.mission.world.pet_stash_items(Direction::East);
    for _ in 0..items.len() {
        let id = s.mobility.stash.as_ref().unwrap().cursor;
        let w = &s.mission.world;
        if w.item_id(w.instance(id).unwrap().kind) == kind {
            return id;
        }
        s.key(']').unwrap();
    }
    panic!("missing {kind}");
}

/// Split a stack, reload in the middle of typing and add one whole item.
/// Replaying the canonical command must preserve every selected count.
#[test]
fn a_multi_item_selection_restores_the_cursor_and_quantity() {
    let mut s = loaded("stash-split", CampaignRules::NativePetStash, 0);
    let initial = s.mission.clone();
    s.replay("_6a").unwrap();
    shows(&s, &[("M 여러 물품", "M Multi")]);
    s.key('m').unwrap();
    let ammo = focus(&mut s, "9mm");
    s.key('1').unwrap();
    let mut s = reload(&s);
    s.key('2').unwrap();
    shows(
        &s,
        &[(
            "Backspace 마지막 숫자 지우기",
            "Backspace delete last digit",
        )],
    );
    s.replay("\u{8}2").unwrap();
    let selected = &s.mobility.stash.as_ref().unwrap().selected;
    assert_eq!(
        selected,
        &[PetStashChoice {
            id: ammo,
            count: 12
        }]
    );
    let before = s.mobility.clone();
    assert!(s.key('9').is_err());
    assert_eq!(s.mobility, before);
    focus(&mut s, "rock");
    s.replay(" ").unwrap();
    shows(
        &s,
        &[
            ("넣을 묶음 2", "Stacks to store 2"),
            ("제외 0", "Skipped 0"),
        ],
    );
    let mut s = reload(&s);
    s.key('.').unwrap();
    shows(&s, &[("가방에 넣은 묶음 2", "Stacks stored 2")]);
    let w = &s.mission.world;
    let bag = w.pet_bag(&w.monsters()[0]).unwrap();
    assert_eq!(bag.contents.len(), 2);
    assert!(bag
        .contents
        .iter()
        .any(|i| i.kind == "9mm" && i.count == 12));
    assert!(bag
        .contents
        .iter()
        .any(|i| i.kind == "rock" && i.count == 1));
    assert!(w
        .pet_stash_items(Direction::East)
        .iter()
        .any(|item| item.id == ammo && item.count == 38));
    let mut direct = Session::new(initial);
    direct.replay(s.commands()).unwrap();
    let (data, _) = populated_catalog();
    assert_eq!(
        checkpoint::encode(data, &s).unwrap(),
        checkpoint::encode(data, &direct).unwrap()
    );
}

/// With 250 ml free, the rope stays in hand and two bandages fit. The
/// confirmation should charge only for accepted items and leave the bag on.
#[test]
fn an_oversized_choice_can_be_skipped_but_never_confirmed_alone() {
    let mut s = loaded("stash-limit", CampaignRules::NativePetStash, 11);
    s.replay("_6am").unwrap();
    let rope = focus(&mut s, "rope_6");
    s.key('x').unwrap();
    assert!(s.key('.').is_err());
    assert_eq!(s.commands(), "");
    focus(&mut s, "bandages");
    s.key('2').unwrap();
    shows(
        &s,
        &[
            ("넣을 묶음 1", "Stacks to store 1"),
            ("제외 1", "Skipped 1"),
            ("102 행동력", "102 moves"),
        ],
    );
    let mut s = reload(&s);
    s.key('.').unwrap();
    let w = &s.mission.world;
    assert_eq!(w.elapsed_moves(), 102);
    assert!(w
        .pet_stash_items(Direction::East)
        .iter()
        .any(|item| item.id == rope));
    let bag = w.pet_bag(&w.monsters()[0]).unwrap();
    assert_eq!(bag.volume_ml, 2806);
    assert_eq!(
        bag.contents
            .iter()
            .find(|item| item.kind == "bandages")
            .unwrap()
            .count,
        2
    );
}

/// Reject duplicate or stale physical ids and quantities beyond the stack.
/// Cancel back to the same bag. A 193 checkpoint still offers single storage.
#[test]
fn cancelled_and_invalid_selections_never_replace_the_original_bag_menu() {
    let mut s = loaded("stash-cancel", CampaignRules::NativePetStash, 0);
    s.replay("_6a").unwrap();
    let original = s.mobility.clone();
    s.replay("mx").unwrap();
    let choice = s.mobility.stash.as_ref().unwrap().selected[0];
    for extra in [
        choice,
        PetStashChoice {
            id: u64::MAX,
            count: 1,
        },
    ] {
        let mut invalid = s.mobility.clone();
        invalid.stash.as_mut().unwrap().selected.push(extra);
        assert!(!invalid.valid(&s.mission, s.mode));
    }
    let mut invalid = s.mobility.clone();
    invalid.stash.as_mut().unwrap().cursor = u64::MAX;
    assert!(!invalid.valid(&s.mission, s.mode));
    let mut invalid = s.mobility.clone();
    invalid.stash.as_mut().unwrap().selected[0].count = u16::MAX;
    assert!(!invalid.valid(&s.mission, s.mode));
    s.replay("x\u{1b}").unwrap();
    assert_eq!(s.mobility, original);
    assert_eq!(s.mission.world.elapsed_moves(), 0);
    let mut old = loaded("stash-legacy", CampaignRules::NativeMountStairs, 0);
    old.replay("_6a").unwrap();
    assert!(old.key('m').is_err());
    screens(&old, |lang, screen| {
        assert!(!screen.contains(lang.text("M 여러 물품", "M Multi")))
    });
    old.key('s').unwrap();
    assert!(old.mobility.stash.is_none());
}

fn pending(name: &str, credit: i32, full: bool) -> Session<'static> {
    pending_beside(name, credit, full, None)
}

/// The same with a zombie on that square.
fn pending_beside(
    name: &str,
    credit: i32,
    full: bool,
    zombie: Option<[i32; 3]>,
) -> Session<'static> {
    pen_with(name, Start::default(), |save| {
        let monsters = save["active_monsters"].as_array_mut().unwrap();
        monsters.truncate(1);
        monsters
            .extend(zombie.map(|at| json!({"typeid":"mon_zombie","pos_abs":at,"hp":80,"speed":1})));
        let dog = &mut save["active_monsters"][0];
        dog["storage_item"] = json!({"typeid":"fanny"});
        dog["effects"]["ai_waiting"] =
            json!({"12":{"bp":"num_bp","eff_type":"ai_waiting","duration":4,"intensity":1}});
        if full {
            dog["inv"] = json!(vec![json!({"typeid":"rock","charges":1}); 12]);
        }
        let p = &mut save["player"];
        p["moves"] = json!(credit);
        p["inv"] = json!([
            {"typeid":"rope_6","id":2211,"charges":1},
            {"typeid":"9mm","id":2212,"charges":50},
            {"typeid":"rock","id":2213,"charges":1}
        ]);
        p["activity"] = json!({"type":"ACT_STASH","actor":{"actor_type":"ACT_STASH",
            "actor_data":{"relpos":[1,0,0],"items":[[2213,1,112],[2212,7,101],[2211,1,118]]}}});
    })
}

/// The imported actor uses stable item references, not inventory order.
/// Advance one turn, reload the panel and finish the remaining queue.
#[test]
fn an_active_transfer_keeps_its_queue_and_move_balance() {
    let mut s = pending("active-stash", -8, false);
    let initial = s.mission.clone();
    let work = s.mission.world.pet_stash_activity().unwrap();
    assert_eq!(work.at, [3, 2, 0]);
    assert_eq!(work.remaining_moves, 331);
    assert_eq!(work.items[0].kind, "rock");
    assert_eq!(work.items[1].quantity, 7);
    assert_eq!(work.waiting_seconds, 4);
    assert!(s.key('l').is_err());
    s.replay("mm_").unwrap();
    shows(
        &s,
        &[
            ("가방 보관 작업", "PET TRANSFER"),
            ("남은 행동력 331", "Moves left 331"),
            ("행동력 잔액 -8", "Move balance -8"),
            ("9mm 탄약 ×7", "9x19mm JHP ×7"),
            ("동물 대기 4s", "Pet wait 4s"),
        ],
    );
    let mut invalid = s.mobility.clone();
    invalid.direction = Some(Direction::East);
    assert!(!invalid.valid(&s.mission, s.mode));
    s.key('x').unwrap();
    let work = s.mission.world.pet_stash_activity().unwrap();
    assert_eq!(
        (work.credit, work.remaining_moves, work.waiting_seconds),
        (-20, 219, 5)
    );
    assert_eq!(s.mission.world.elapsed_moves(), 100);
    assert_eq!(work.items[0].kind, "9mm");
    s.key('_').unwrap();
    let mut s = reload(&s);
    shows(
        &s,
        &[
            ("남은 행동력 219", "Moves left 219"),
            ("행동력 잔액 -20", "Move balance -20"),
        ],
    );
    s.key('y').unwrap();
    assert_eq!(s.commands(), "_x_.");
    shows(
        &s,
        &[
            ("보관 완료", "Finished"),
            ("가방 2", "Stored 2"),
            ("바닥 0", "Dropped 0"),
        ],
    );
    let w = &s.mission.world;
    assert_eq!(w.elapsed_moves(), 300);
    assert!(w.pet_stash_activity().is_none());
    let bag = w.pet_bag(&w.monsters()[0]).unwrap();
    assert_eq!(
        bag.contents
            .iter()
            .map(|i| (i.kind.as_str(), i.count))
            .collect::<Vec<_>>(),
        [("rock", 1), ("9mm", 7), ("rope_6", 1)]
    );
    let mut direct = Session::new(initial);
    direct.replay(s.commands()).unwrap();
    let (data, _) = populated_catalog();
    assert_eq!(
        checkpoint::encode(data, &s).unwrap(),
        checkpoint::encode(data, &direct).unwrap()
    );
}

/// Closing the activity panel is free. Explicit cancellation commits
/// exactly once and cannot revive the obsolete queue after a reload.
#[test]
fn cancelling_a_transfer_is_distinct_from_closing_the_panel() {
    let mut s = pending("cancel-stash", -8, false);
    let (data, _) = populated_catalog();
    let initial = checkpoint::encode(data, &s).unwrap();
    s.replay("_\u{1b}").unwrap();
    assert_eq!(checkpoint::encode(data, &s).unwrap(), initial);
    s.replay("_n").unwrap();
    shows(
        &s,
        &[("가방 보관 작업을 취소했습니다.", "Pet transfer cancelled.")],
    );
    let mut s = reload(&s);
    assert_eq!(s.commands(), "_n");
    assert_eq!(s.mission.world.elapsed_moves(), 0);
    assert!(s.mission.world.pet_stash_activity().is_none());
    s.key('_').unwrap();
    assert!(!s.mobility.stash_activity);
    let mut invalid = s.mobility.clone();
    invalid.stash_activity = true;
    assert!(!invalid.valid(&s.mission, s.mode));
}

/// A positive balance pays for the next transfer immediately. If the
/// bag filled up meanwhile, report a dropped stack rather than storing it.
#[test]
fn a_full_bag_drops_the_next_item_without_charging_the_same_turn_twice() {
    let mut s = pending("drop-stash", 92, true);
    s.replay("_x").unwrap();
    shows(
        &s,
        &[
            ("보관 중", "In progress"),
            ("가방 0", "Stored 0"),
            ("바닥 1", "Dropped 1"),
        ],
    );
    let mut s = reload(&s);
    let w = &s.mission.world;
    assert_eq!(w.elapsed_moves(), 0);
    assert_eq!(w.pet_stash_activity().unwrap().remaining_moves, 219);
    assert_eq!(w.pet_bag(&w.monsters()[0]).unwrap().contents.len(), 12);
    assert!(w
        .instances()
        .any(|item| w.item_id(item.kind) == "rock"
            && item.position == Some(w.monsters()[0].position)));
    s.replay("_.").unwrap();
    assert_eq!(s.mission.world.elapsed_moves(), 200);
}

/// What: an enemy that disturbs an imported transfer brings up the question,
/// and the queue waits for the answer, also in a save. Why: the first enemy in
/// sight used to throw the whole queue away. How: put a zombie across the room,
/// answer No and Yes, and compare No with a replay.
#[test]
fn a_disturbed_transfer_waits_for_an_answer() {
    let title = |s: &Session, language| {
        let list = crate::view::panels::current(s, language).expect("a question");
        assert_eq!(list.id, "interrupted");
        list.title
    };
    let mut s = pending_beside("ask-stash", -8, false, Some([2, 4, 0]));
    let initial = s.mission.clone();
    s.replay("_.").unwrap();
    s.ask_interrupted();
    assert!(title(&s, Language::En).ends_with(" Stop stashing?"));
    assert!(title(&s, Language::Ko).ends_with(" 숨기기(을)를 멈춥니까?"));
    let left = s
        .mission
        .world
        .pet_stash_activity()
        .unwrap()
        .remaining_moves;
    assert!(left < 331, "{left}");

    let mut stopped = reload(&s);
    title(&stopped, Language::En);
    stopped.replay("{interrupted:1:.}").unwrap();
    assert!(stopped.mission.world.pet_stash_activity().is_none());

    for _ in 0..3 {
        if s.mission.world.pet_stash_activity().is_some() {
            s = reload(&s);
            title(&s, Language::En);
            s.replay("{interrupted:2:.}").unwrap();
            s.ask_interrupted();
        }
    }
    let world = &s.mission.world;
    assert!(world.pet_stash_activity().is_none());
    let mut bags = world.monsters().iter().filter_map(|m| world.pet_bag(m));
    let bag = bags.next().expect("the bag of the dog");
    assert_eq!(bag.contents.len(), 3);
    let mut direct = Session::new(initial);
    direct.replay(s.commands()).unwrap();
    let (data, _) = populated_catalog();
    assert_eq!(
        checkpoint::encode(data, &s).unwrap(),
        checkpoint::encode(data, &direct).unwrap()
    );
}
