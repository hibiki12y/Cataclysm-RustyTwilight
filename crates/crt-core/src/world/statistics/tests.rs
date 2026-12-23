//! What a game records, against BN's events.
use super::*;
use crate::catalog::checkout::data as checkout;
use crate::{
    world::{death::KillCredit, ranged::BlastQueue},
    Action, BodyPart, Catalog, Direction, InjuryKind, Item, MapSpec, Outcome, Point, Survivor,
    Wave, WorldSnapshot,
};
use serde_json::{json, Value};

const HOME: Point = Point { x: 0, y: 0 };

/// Land and deep water with a chosen level.
fn yard<'a>(data: &'a Catalog, row: &str, z: i8, wave: Wave) -> World<'a> {
    let spec: MapSpec = serde_json::from_value(
        json!({"rows":[row],"fill_ter":"t_dirt","terrain":{"~":"t_water_dp"}}),
    )
    .unwrap();
    let mut map = spec.build(data).unwrap();
    map.set_elevation(z);
    let mut w = World::new(map, HOME).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w
}

fn value(w: &World<'_>, id: &str) -> u64 {
    let data = checkout();
    match data
        .statistics_catalog()
        .unwrap()
        .value(id, w.statistics().unwrap(), data)
    {
        Some(StatisticValue::Number(n)) => u64::try_from(n.max(0)).unwrap(),
        other => panic!("{id}: {other:?}"),
    }
}

fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn load<'a>(mut start: World<'a>, state: &Value) -> anyhow::Result<World<'a>> {
    let snapshot: WorldSnapshot = serde_json::from_value(state.clone())?;
    start.restore_snapshot(&snapshot, |_| unreachable!())?;
    Ok(start)
}

/// What: which moves count. Why: BN sends `avatar_moves` for a swim, a change
/// of level and an elevator, and not for an ordinary step. How: walk on land,
/// into deep water and out, then go down a level and back.
#[test]
fn only_swims_and_level_changes_are_moves() {
    let data = checkout();
    let start = || {
        let mut w = yard(data, "..~~.", 0, Wave::CURRENT);
        w.enable_mobility(0).unwrap();
        w
    };
    let mut w = start();
    w.apply(Action::Step(Direction::East));
    assert_eq!(value(&w, "num_moves"), 0);
    w.apply(Action::Step(Direction::East));
    w.apply(Action::Step(Direction::East));
    w.apply(Action::Step(Direction::East));
    assert_eq!(w.player(), Point { x: 4, y: 0 });
    assert_eq!(
        (value(&w, "num_moves"), value(&w, "num_moves_swam")),
        (2, 2)
    );
    let state = saved(&w);
    assert_eq!(saved(&load(start(), &state).unwrap()), state);

    let mut w = yard(data, ".....", 0, Wave::CURRENT);
    w.enter_zone("beside", Some(yard(data, ".....", 0, Wave::CURRENT)))
        .unwrap();
    assert_eq!(value(&w, "num_moves"), 0);
    w.enter_zone("below", Some(yard(data, ".....", -1, Wave::CURRENT)))
        .unwrap();
    w.enter_zone("beside", None).unwrap();
    assert_eq!(value(&w, "num_moves"), 2);
    assert_eq!(value(&w, "num_moves_swam"), 0);
}

/// What: damage and healing. Why: BN counts what the health bar lost and
/// gained, not the force of the blow or the strength of the bandage. How: hurt
/// for 7, bandage, then deal a blow far beyond the rest of the health.
#[test]
fn damage_and_healing_count_the_change_of_health() {
    let data = checkout();
    let mut w = yard(data, ".....", 0, Wave::CURRENT);
    w.receive_damage(BodyPart::Torso, 7, InjuryKind::Bash);
    assert_eq!(value(&w, "avatar_damage_taken"), 7);
    // Walking onto the bandage picks it up.
    w.place_item(Point { x: 1, y: 0 }, Item::Bandage, 1)
        .unwrap();
    w.apply(Action::Step(Direction::East));
    assert_eq!(w.apply(Action::Bandage), Outcome::Bandaged);
    // The bandage heals far more than the 7 that are missing.
    assert_eq!(value(&w, "avatar_damage_healed"), 7);
    let left = w.hp();
    w.receive_damage(BodyPart::Torso, u16::MAX, InjuryKind::Bash);
    assert_eq!(value(&w, "avatar_damage_taken"), 7 + u64::from(left));
    // BN counts nothing for a dead survivor.
    w.receive_damage(BodyPart::Torso, 5, InjuryKind::Bash);
    assert_eq!(value(&w, "avatar_damage_taken"), 7 + u64::from(left));
}

/// What: kills of the survivor and of others. Why: BN counts
/// `character_kills_monster` for the avatar only; a companion, a tamed animal
/// or a summoned creature is another killer. How: kill one monster with each
/// credit, then save.
#[test]
fn only_the_survivor_own_kills_count() {
    let data = checkout();
    let start = || yard(data, ".....", 0, Wave::CURRENT);
    let mut w = start();
    for x in 1..=2 {
        w.spawn_monster(Point { x, y: 0 }, "mon_zombie").unwrap();
    }
    assert_eq!(w.finish_strike(0, 10_000), Outcome::Killed);
    let index = w.zombies.iter().position(|m| m.hp > 0).unwrap();
    let mut blasts = BlastQueue::default();
    let outcome = w.strike_as(index, 10_000, KillCredit::Shared, &mut blasts);
    assert_eq!(outcome, Outcome::Killed);
    // The quests and the old total still have both.
    assert_eq!(w.kills(), 2);
    assert_eq!(value(&w, "num_avatar_kills"), 1);
    let kills: Vec<_> = w.statistics().unwrap().kills().collect();
    assert_eq!(kills, [("mon_zombie", 1)]);
}

/// What: skill levels and waking. Why: BN records both as events. How: give a
/// profile its skills, practise one up and sleep for an hour.
#[test]
fn skills_and_sleep_are_recorded() {
    let data = checkout();
    let profile = crate::character::CharacterProfile::valley(Survivor::new(data), 15);
    let mut w = yard(data, ".....", 0, Wave::CURRENT);
    w.set_survivor(profile.survivor(data)).unwrap();
    w.enable_needs().unwrap();
    w.enable_training(&profile).unwrap();
    let (skill, before) = w
        .training
        .as_ref()
        .unwrap()
        .skills
        .keys()
        .map(|id| (id.clone(), w.skill(id)))
        .find(|(_, level)| *level < 5)
        .unwrap();
    let count = |w: &World<'_>| {
        w.statistics()
            .unwrap()
            .rows()
            .filter(
                |(event, _)| matches!(event, Happening::SkillLevel { skill: s, .. } if *s == skill),
            )
            .count()
    };
    let recorded = count(&w);
    assert!(w.practice(&skill, 1_000_000, 10) > 0);
    let after = w.skill(&skill);
    assert!(after > before, "{skill}");
    assert_eq!(count(&w) - recorded, usize::from(after - before));
    w.sleep(360_000).unwrap();
    assert!(w
        .statistics()
        .unwrap()
        .rows()
        .any(|(event, n)| *event == Happening::WokeUp && n == 1));
}

/// What: a campaign of 0.209.0. Why: it must play and save as before. How:
/// swim, be hurt and kill, and look for the member in the save.
#[test]
fn an_earlier_campaign_records_nothing() {
    let data = checkout();
    let older = Wave::of_release("0.209.0").unwrap();
    let mut w = yard(data, ".~...", 0, older);
    w.enable_mobility(0).unwrap();
    w.apply(Action::Step(Direction::East));
    w.receive_damage(BodyPart::Torso, 7, InjuryKind::Bash);
    w.spawn_monster(Point { x: 3, y: 0 }, "mon_zombie").unwrap();
    assert_eq!(w.finish_strike(0, 10_000), Outcome::Killed);
    assert!(w.statistics().is_none());
    assert!(w.features.statistics.is_none());
    assert!(!saved(&w).to_string().contains("\"statistics\""));
}

/// What: a changed save. Why: play only adds. How: remove the counters of a
/// game that has some and load into its start, which has a count already.
#[test]
fn a_save_cannot_lose_what_the_start_had() {
    let data = checkout();
    let start = || {
        let mut w = yard(data, ".....", 0, Wave::CURRENT);
        w.happened(Happening::WokeUp);
        w
    };
    let mut w = start();
    w.happened(Happening::Headshot);
    let state = saved(&w);
    assert_eq!(saved(&load(start(), &state).unwrap()), state);
    let text = state.to_string();
    assert!(text.contains("woke_up"), "{text}");
    let changed: Value = serde_json::from_str(&text.replace("woke_up", "headshot")).unwrap();
    assert!(load(start(), &changed).is_err());
}
