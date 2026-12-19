//! Exercise the real horizontal crossing and migration replay. Only the
//! walk to the next map edge is shortened to keep this suite inexpensive.
use super::*;

fn dog_index(w: &World<'_>) -> usize {
    w.monsters()
        .iter()
        .position(|m| w.rescue_dog_uid_in(w.active_zone(), m) == Some(2))
        .unwrap()
}

fn stand_at_exit(w: &mut World<'_>, dir: Direction) {
    let exit = w.native_exit(dir).unwrap().0;
    let dog = dog_index(w);
    w.player = exit;
    let behind = match dir {
        Direction::West => Direction::East,
        Direction::East => Direction::West,
        _ => unreachable!(),
    };
    w.zombies[dog].position = exit.neighbor(behind).unwrap();
}

fn one_crossing(start: &World<'static>, mut w: World<'static>, dir: Direction) -> World<'static> {
    let dog = dog_index(&w);
    let hp = w.monsters()[dog].hp;
    let (old, slot) = w.monster_origin(&w.monsters()[dog]);
    let origin = old.to_owned();
    stand_at_exit(&mut w, dir);
    w.travel_native_horizontal(dir).unwrap();
    let w = resume(start, &w);
    let actor = &w.monsters()[dog_index(&w)];
    assert_eq!(w.monster_origin(actor), (origin.as_str(), slot));
    assert_eq!(actor.hp, hp);
    assert_ne!(Some(actor.position), w.player().neighbor(dir));
    assert_eq!(actor.attitude(w.player()), MonsterAttitude::Friend);
    assert!(w.quest_ready(1));
    w
}

/// Escort a fresh dog and an existing BN dog to the next area and back,
/// then to their real giver. The home slot, health and one report survive.
#[test]
fn native_city_escort_keeps_the_same_dog_on_every_border() {
    for assigned in [false, true] {
        let start = game(&saved_city(DOG, assigned), Some(NAME), true);
        let mut w = start.clone();
        if !assigned {
            w.interact_npc(1, NpcAction::Accept).unwrap();
        }
        to_house(&mut w);
        let dog = dog_index(&w);
        let slot = w.monsters()[dog].spawn_index;
        let home = w.active_zone().to_owned();
        w.zombies[dog].hp -= 2;
        let w = one_crossing(&start, w, Direction::West);
        assert_ne!(w.monsters()[dog_index(&w)].spawn_index, slot);
        assert_eq!(w.zones.parked[&home].monsters.len(), 1);
        let mut w = one_crossing(&start, w, Direction::East);
        assert_eq!(w.monsters()[dog_index(&w)].spawn_index, slot);
        assert_eq!(w.active_zone(), home);
        for _ in 0..3 {
            w = one_crossing(&start, w, Direction::West);
        }
        assert_eq!(w.active_zone(), "valley");
        if assigned {
            assert_eq!(
                w.mission_monster_name(&w.monsters()[dog_index(&w)]),
                Some("Rover")
            );
        }
        let giver = w.npc(1).unwrap().position;
        approach(&mut w, giver);
        let reward = w.interact_npc(1, report()).unwrap();
        assert_eq!(reward.completed.as_deref(), Some(DOG));
        assert_eq!(reward.credit, 100000);
        let mut w = resume(&start, &w);
        assert_eq!(w.monsters().len(), 1);
        assert!(w
            .rescue_dog_uid_in(w.active_zone(), &w.monsters()[0])
            .is_none());
        assert!(w.interact_npc(1, report()).is_err());
    }
}

/// Crossing alone leaves a distant dog on its original map. When a nearby
/// dog does cross, death in the new area must fail the original assignment.
#[test]
fn native_city_escort_does_not_teleport_or_replace_a_lost_dog() {
    let start = game(&source(DOG), Some(NAME), true);
    let mut w = start.clone();
    w.interact_npc(1, NpcAction::Accept).unwrap();
    to_house(&mut w);
    let home = w.active_zone().to_owned();
    let mut alone = w.clone();
    alone.player = alone.native_exit(Direction::West).unwrap().0;
    alone.travel_native_horizontal(Direction::West).unwrap();
    let alone = resume(&start, &alone);
    assert!(!alone.quest_ready(1));
    assert_eq!(alone.zones.parked[&home].monsters.len(), 2);
    let mut stunned = w.clone();
    stand_at_exit(&mut stunned, Direction::West);
    let dog = dog_index(&stunned);
    stunned.zombies[dog].timers.stunned_until = stunned.elapsed_moves() + 300;
    stunned.travel_native_horizontal(Direction::West).unwrap();
    let stunned = resume(&start, &stunned);
    assert_eq!(stunned.zones.parked[&home].monsters.len(), 2);
    assert!(!stunned.quest_ready(1));
    let mut w = one_crossing(&start, w, Direction::West);
    let mut forged = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let local = w.monsters()[dog_index(&w)].spawn_index;
    let visitor = &mut forged["lifecycle"]["zones"][w.active_zone()]["visitors"][local.to_string()];
    assert_eq!(visitor["zone"], home);
    visitor["slot"] = json!(0);
    let mut copy = start.clone();
    assert!(copy
        .restore_snapshot(&serde_json::from_value(forged).unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(bytes(&copy), bytes(&start));
    assert!(w.kill_monster(dog_index(&w)));
    let w = resume(&start, &w);
    assert_eq!(
        w.npc(1).unwrap().quest.as_ref().unwrap().status,
        QuestStatus::Failed
    );
    assert_eq!(w.zones.parked[&home].monsters.len(), 1);
    assert!(w.monsters().is_empty());
}
