//! Exercise the ordinary companion menu from an imported world. The player's
//! attempt and the animal's actual step have independent movement costs.
use super::*;
use crt_core::{FriendMove, WorldNews};

fn dog() -> Value {
    json!({"typeid":"mon_dog","friendly":-1,"pos_abs":[-6,-7,0],"hp":20,
           "unique_name":"Cedar","speed":100,"effects":{"pet":effect("pet",1)}})
}

fn pen(actor: Value, tile: &str, fields: Value) -> BnSave {
    let files = Files::new();
    let mut raw = rider();
    raw["active_monsters"] = json!([actor]);
    fs::remove_file(files.0.join("master.gsav")).unwrap();
    fs::remove_file(files.0.join("o.-1.-1")).unwrap();
    // Local (5,5) is the survivor, (6,5) the pet and (7,5) the destination.
    files.map(&json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_floor",67],tile,["t_floor",76]], "fields":fields}]));
    files.write("test.sav", raw);
    files.load().unwrap()
}

fn game(save: &BnSave) -> World<'static> {
    let mut w = combat::game(save);
    w.enable_native_pet_push().unwrap();
    w
}

fn resume(save: &BnSave, w: &World<'_>) -> World<'static> {
    let mut restored = game(save);
    let snapshot: WorldSnapshot = serde_json::from_value(state(w)).unwrap();
    restored
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(state(&restored), state(w));
    restored
}

/// An ordinary step costs 100. The animal earns back 30 while being
/// pushed, and the next wait must pay the remainder exactly once.
#[test]
fn push_charges_the_animal_only_for_a_successful_step() {
    for (moves, debt) in [(0, 7000), (40, 3000), (120, 0), (-100, 17000)] {
        let mut pet = dog();
        pet["moves"] = json!(moves);
        let save = pen(pet, "t_floor", json!([]));
        let mut w = resume(&save, &game(&save));
        let player = w.player();
        let start = w.monsters()[0].position;
        assert!(w.can_push_pet(East));
        assert!(w.push_pet(East).unwrap());
        assert_eq!(w.elapsed_moves(), 30);
        assert_eq!(w.player(), player);
        assert_eq!(w.monsters()[0].position, start.neighbor(East).unwrap());
        assert_eq!(w.monsters()[0].move_debt_hundredths(), debt);
        let mut copy = resume(&save, &w);
        assert!(!copy.can_push_pet(East));
        assert!(copy.push_pet(East).is_err());
        assert_eq!(state(&copy), state(&w));
        w.apply(Action::Wait);
        copy.apply(Action::Wait);
        assert_eq!(state(&copy), state(&w));
        assert_eq!(
            copy.monsters()[0].move_debt_hundredths(),
            debt.saturating_sub(10000)
        );
    }
}

/// The menu is available before terrain checks. A Labrador's actual
/// PATH_AVOID_DANGER_1 also keeps it out of pits, fire and electricity.
#[test]
fn blocked_pet_push_spends_the_attempt_without_charging_a_step() {
    for (tile, fields) in [
        ("t_rock", json!([])),
        ("t_pit", json!([])),
        ("t_floor", json!([7, 5, ["fd_fire", 1, 0]])),
        ("t_floor", json!([7, 5, ["fd_electricity", 1, 0]])),
    ] {
        let save = pen(dog(), tile, fields.clone());
        let mut w = game(&save);
        let from = w.monsters()[0].position;
        assert!(w.can_push_pet(East));
        assert!(!w.push_pet(East).unwrap(), "{tile} {fields}");
        let restored = resume(&save, &w);
        assert_eq!(restored.elapsed_moves(), 30);
        assert_eq!(restored.monsters()[0].position, from);
        assert_eq!(restored.monsters()[0].move_debt_hundredths(), 0);
    }
}

/// BN sparks last two seconds at intensity one. A save between the blocked
/// push and the last spark must not leave an invisible permanent obstacle.
#[test]
fn a_pet_can_be_pushed_after_the_imported_sparks_expire() {
    use crt_core::FieldKind::Electricity;
    let save = pen(
        dog(),
        "t_floor",
        json!([7, 5, ["fd_electricity", 1, 0, {"electricity_conducted": true}]]),
    );
    let mut w = game(&save);
    let to = w.monsters()[0].position.neighbor(East).unwrap();
    assert_eq!(w.field_at(to, Electricity), 1);
    assert!(!w.push_pet(East).unwrap());
    w.advance_time(169).unwrap();
    assert_eq!(w.signed_field_age_at(to, Electricity), Some(1));
    let mut restored = resume(&save, &w);
    for world in [&mut w, &mut restored] {
        world.advance_time(1).unwrap();
        assert_eq!(world.field_at(to, Electricity), 0);
        assert!(world.push_pet(East).unwrap());
        assert_eq!(world.monsters()[0].position, to);
    }
    assert_eq!(state(&restored), state(&w));
}

/// Individual BN flags override the ordinary walking case. A stationary
/// animal stays put, and a flying one crosses a pit at the flat cost.
#[test]
fn pet_push_respects_individual_flags_and_terrain_cost() {
    for (flags, tile, debt) in [
        (json!(["STATIONARY"]), "t_floor", None),
        (json!(["FLIES"]), "t_pit", Some(7000)),
        (json!(["SWIMS"]), "t_floor", Some(17000)),
        (json!([]), "t_grass", Some(7000)),
    ] {
        let mut pet = dog();
        pet["monster_flags"] = flags.clone();
        let save = pen(pet, tile, json!([]));
        let mut w = game(&save);
        assert_eq!(w.push_pet(East).unwrap(), debt.is_some(), "{flags} {tile}");
        assert_eq!(
            resume(&save, &w).monsters()[0].move_debt_hundredths(),
            debt.unwrap_or_default()
        );
    }
}

/// A fractional move is positive even on a negative BN balance. Import
/// the extreme signed value too so integer negation cannot overflow.
#[test]
fn negative_pet_moves_round_trip_without_losing_the_fraction() {
    for moves in [-1, -50, i32::MIN] {
        let mut pet = dog();
        pet["moves"] = json!(moves);
        pet["move_credit_remainder"] = json!(7500);
        let save = pen(pet, "t_floor", json!([]));
        let mut w = game(&save);
        let debt = u64::from(moves.unsigned_abs()) * 100 - 75;
        assert_eq!(w.monsters()[0].move_debt_hundredths(), debt);
        assert!(w.push_pet(East).unwrap());
        assert_eq!(
            resume(&save, &w).monsters()[0].move_debt_hundredths(),
            debt + 7000
        );
    }
}

/// Mixing revisions or restoring both positive and negative move
/// balances must fail before changing the live world.
#[test]
fn pet_push_rejects_inconsistent_snapshots_and_old_commands() {
    let save = pen(dog(), "t_floor", json!([]));
    assert!(save.includes_native_pet_push());
    let mut old = combat::game(&save);
    let untouched = state(&old);
    assert!(!old.can_push_pet(East));
    assert!(old.push_pet(East).is_err());
    assert_eq!(state(&old), untouched);
    let mut w = game(&save);
    assert!(w.push_pet(East).unwrap());
    assert!(old
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(state(&old), untouched);
    for (path, value) in [
        ("/pet_push", json!(false)),
        ("/zones/0/monsters/0/credit", json!(1)),
        ("/zones/0/monsters/0/timers/pet_push_debt", json!(u64::MAX)),
    ] {
        let mut raw = state(&w);
        *raw.pointer_mut(path).unwrap() = value;
        let snapshot: WorldSnapshot = serde_json::from_value(raw).unwrap();
        let mut target = game(&save);
        let before = state(&target);
        assert!(
            target
                .restore_snapshot(&snapshot, |_| unreachable!())
                .is_err(),
            "{path}"
        );
        assert_eq!(state(&target), before);
    }
}

fn told(w: &mut World<'_>) -> Vec<(FriendMove, Option<String>)> {
    let news = w.take_news().into_iter();
    news.filter_map(|n| match n {
        WorldNews::Friend(friend) => Some((friend.how, friend.name)),
        _ => None,
    })
    .collect()
}

/// A pet of a BN save stands in the way. A step has to change places with it
/// instead of hitting it, and the line has to use the name that it got.
#[test]
fn a_step_changes_places_with_an_imported_pet() {
    let save = pen(dog(), "t_floor", json!([]));
    let mut w = game(&save);
    let (from, to) = (w.player(), w.monsters()[0].position);
    assert_eq!(w.apply(Action::Step(East)), Outcome::Moved);
    assert_eq!((w.player(), w.monsters()[0].position), (to, from));
    assert_eq!(w.monsters()[0].hp, 20);
    assert_eq!(
        told(&mut w),
        [(FriendMove::Displaced, Some("Cedar".to_owned()))]
    );
    resume(&save, &w);
}

/// A rider keeps the saddle, so BN pushes the pet to an empty neighbor of its
/// square. Try it in the open and in a cell with no other floor, where both
/// have to stay as they are.
#[test]
fn a_rider_pushes_a_pet_out_of_the_way() {
    for (floor, how) in [
        (json!([["t_floor", 144]]), FriendMove::Pushed),
        (
            json!([["t_rock", 65], ["t_floor", 2], ["t_rock", 77]]),
            FriendMove::Hemmed,
        ),
    ] {
        let mut raw = fear::pair();
        raw["active_monsters"][1] = dog();
        let files = Files::new();
        fs::remove_file(files.0.join("master.gsav")).unwrap();
        fs::remove_file(files.0.join("o.-1.-1")).unwrap();
        files.map(&json!([{"version":30,"coordinates":[-1,-1,0],"terrain":floor}]));
        files.write("test.sav", raw);
        let save = files.load().unwrap();
        let mut w = combat::game(&save);
        let start = w.player();
        let there = start.neighbor(East).unwrap();
        let pushed = how == FriendMove::Pushed;
        let result = w.apply(Action::Step(East));
        assert_eq!(result == Outcome::Moved, pushed);
        assert_eq!(result == Outcome::Blocked, !pushed);
        assert!(w.elapsed_moves() > 0);
        assert_eq!(w.player(), if pushed { there } else { start });
        let pet = w.monsters().iter().find(|m| m.kind.id() == "mon_dog");
        let pet = pet.unwrap();
        assert_eq!(pet.hp, 20);
        assert_ne!(pet.position, w.player());
        assert_eq!(pet.position == there, !pushed);
        assert!(w.is_riding());
        assert_eq!(told(&mut w)[0].0, how);
    }
}
