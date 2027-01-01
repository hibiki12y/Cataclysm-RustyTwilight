//! Each case uses the species of the game and the numbers that the BN capture
//! `monster_mood` measured.

use super::*;
use crate::random::Random;
use crate::{Calendar, MapSpec, Survivor, Wave, WorldSnapshot};
use serde_json::{json, Value};

const HOME: Point = Point { x: 10, y: 10 };

fn at(x: i32, y: i32) -> Point {
    Point {
        x: (i32::from(HOME.x) + x) as u16,
        y: (i32::from(HOME.y) + y) as u16,
    }
}

/// An open field with a wall around the square `at(7, -4)`.
fn field(wave: Option<Wave>, hour: u8) -> World<'static> {
    let mut rows = vec![".".repeat(32); 24];
    for (y, row) in (5..).zip(&mut rows[5..=7]) {
        for x in 16..=18 {
            if (x, y) != (17, 6) {
                row.replace_range(x..=x, "#");
            }
        }
    }
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows, "fill_ter": "t_dirt", "terrain": {"#": "t_wall"}
    }))
    .unwrap();
    let data = crate::catalog::checkout::data();
    let mut w = World::new(spec.build(data).unwrap(), HOME).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.seed_combat(7);
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_lifecycle(7).unwrap();
    let calendar = Calendar::new(0, hour, 14).unwrap();
    w.enable_senses(calendar).unwrap();
    w
}

/// The game that a save of `w` loads into: the same spawns on a new field.
fn fresh(w: &World<'_>, mut base: World<'static>) -> World<'static> {
    for actor in &w.zombies {
        put(&mut base, actor.position, actor.kind.id());
    }
    base
}

fn noon() -> World<'static> {
    field(Some(Wave::CURRENT), 12)
}

fn put(w: &mut World<'static>, p: Point, id: &str) -> usize {
    w.spawn_monster(p, id).unwrap();
    w.zombies.len() - 1
}

/// Anger, morale and whether the anger is meant for people.
fn feels(w: &World<'_>, index: usize) -> (i32, i32, bool) {
    let def = w.kind_definition(index).unwrap();
    let now = w.zombies[index].temperament(def);
    (now.anger, now.morale, now.aggro)
}

fn attitude(w: &World<'_>, index: usize) -> MonsterAttitude {
    w.zombies[index].attitude(w.player)
}

/// A blow of the survivor for this damage.
fn strike(w: &mut World<'_>, index: usize, damage: u32) -> Outcome {
    w.land_blow(index, Culprit::Character, |w| {
        w.finish_strike(index, damage)
    })
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn load(mut fresh: World<'static>, saved: Value) -> Result<World<'static>> {
    let saved: WorldSnapshot = serde_json::from_value(saved)?;
    fresh.restore_snapshot(&saved, |_| unreachable!())?;
    Ok(fresh)
}

/// Random numbers whose first draws are never a hit of 1 in 10 or 1 in 5.
fn quiet() -> Random {
    (0..)
        .map(Random)
        .find(|&start| {
            let mut ten = start;
            let mut five = start;
            (0..6).all(|_| ten.below(10) != 0 && five.below(5) != 0)
        })
        .unwrap()
}

fn upkeep(w: &mut World<'static>, index: usize) {
    let def = w.kind_definition(index).unwrap().clone();
    w.upkeep(index, &def, &mut quiet());
}

fn regard(w: &mut World<'static>, index: usize) {
    let def = w.kind_definition(index).unwrap().clone();
    w.regard(index, &def, &mut Random(1));
}

/// A goose ignores the survivor until it is hit. HURT gives 4 and
/// FRIEND_ATTACKED 15, which the victim sees itself. A goose that watches gets
/// angry at nobody, and one behind walls stays as it was.
#[test]
fn a_hit_goose_attacks_and_only_those_who_saw_it_care() {
    let mut w = noon();
    let hit = put(&mut w, at(3, 0), "mon_goose_canadian");
    let near = put(&mut w, at(3, 2), "mon_goose_canadian");
    let hidden = put(&mut w, at(7, -4), "mon_goose_canadian");
    assert_eq!(attitude(&w, hit), MonsterAttitude::Ignore);
    assert_eq!(strike(&mut w, hit, 10), Outcome::Hit);
    assert_eq!(w.zombies[hit].hp, 5);
    assert_eq!(feels(&w, hit), (19, 11, true));
    assert_eq!(attitude(&w, hit), MonsterAttitude::Attack);
    assert_eq!(feels(&w, near), (15, 15, false));
    assert_eq!(attitude(&w, near), MonsterAttitude::Ignore);
    assert_eq!(feels(&w, hidden), (0, 15, false));
    assert!(w.zombies[hidden].timers.state.mood.is_none());
}

/// The same numbers for cats, a moose and a cow as in BN: a timid animal loses
/// morale and flees.
#[test]
fn a_hit_animal_loses_heart_by_its_own_triggers() {
    let mut w = noon();
    let cat = put(&mut w, at(3, 0), "mon_cat");
    let other = put(&mut w, at(3, 2), "mon_cat");
    let moose = put(&mut w, at(-4, 0), "mon_moose");
    let cow = put(&mut w, at(0, 5), "mon_cow");
    strike(&mut w, cat, 1);
    strike(&mut w, moose, 15);
    strike(&mut w, cow, 10);
    assert_eq!(feels(&w, cat), (-99, -14, true));
    // A cat's anger is meant for people from the start.
    assert_eq!(feels(&w, other), (-99, -13, true));
    assert_eq!(attitude(&w, cat), MonsterAttitude::Flee);
    assert_eq!(attitude(&w, other), MonsterAttitude::Flee);
    assert_eq!(feels(&w, moose), (11, 74, true));
    assert_eq!(feels(&w, cow), (-46, 56, true));
    assert_eq!(attitude(&w, cow), MonsterAttitude::Ignore);
}

/// Damage without a culprit angers, but not at people.
#[test]
fn damage_without_a_culprit_is_not_meant_for_people() {
    let mut w = noon();
    let moose = put(&mut w, at(3, 0), "mon_moose");
    w.apply_monster_hit(moose, 15, super::super::death::KillCredit::Other);
    assert_eq!(feels(&w, moose), (11, 74, false));
    assert_eq!(attitude(&w, moose), MonsterAttitude::Ignore);
}

/// A real swing of the survivor goes through the same triggers.
#[test]
fn a_melee_attack_of_the_survivor_provokes() {
    let mut w = noon();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    let moose = put(&mut w, at(1, 0), "mon_moose");
    for _ in 0..30 {
        w.combat_strike(moose, &mut 100, false);
        if w.zombies[moose].hp < w.zombies[moose].stats.hp {
            break;
        }
    }
    let (anger, morale, aggro) = feels(&w, moose);
    assert!(anger > 5 && morale < 80 && aggro, "{anger} {morale}");
}

/// A wolf that dies, here by no one's hand, moves the wolf that saw it.
#[test]
fn a_death_in_sight_is_mourned() {
    let mut w = noon();
    let victim = put(&mut w, at(3, 0), "mon_wolf");
    put(&mut w, at(3, 2), "mon_wolf");
    w.apply_monster_hit(victim, 1000, super::super::death::KillCredit::Other);
    assert_eq!(w.zombies.len(), 1);
    assert_eq!(feels(&w, 0), (15, 5, false));
}

/// A `FACTION_MEMORY` turret files the anger under the one who hit it: HURT 11
/// and FRIEND_ATTACKED 15. Its own anger and morale stay.
#[test]
fn a_remembering_monster_bears_a_grudge() {
    let mut w = noon();
    let bot = put(&mut w, at(3, 0), "mon_chickenbot");
    let before = feels(&w, bot);
    strike(&mut w, bot, 30);
    assert_eq!(w.zombies[bot].hp, 60);
    assert_eq!((feels(&w, bot).0, feels(&w, bot).1), (before.0, before.1));
    assert_eq!(w.zombies[bot].anger_towards("player"), 26);
    assert_eq!(w.zombies[bot].mood().player_anger, 26);
    let copy = load(fresh(&w, noon()), save(&w)).unwrap();
    assert_eq!(copy.zombies[bot].mood(), w.zombies[bot].mood());

    // The grudge outlasts a new species, the mood does not.
    let goose = w
        .map
        .catalog()
        .monster_definition("mon_goose_canadian")
        .unwrap();
    let mut grown = w.zombies[bot].clone();
    grown.transform(goose);
    assert!(grown.timers.state.mood.is_none());
    assert!(grown.timers.state.grudges.is_some());
}

/// Fire of intensity 3 within three squares: 15 times 5 for a species that
/// angers and fears it. A noise at 65 lowers the morale of a rabbit by 6 once.
#[test]
fn fire_and_noise_move_those_that_mind_them() {
    let mut w = noon();
    let guard = put(&mut w, at(4, 0), "mon_wasp_guard");
    assert_eq!((feels(&w, guard).0, feels(&w, guard).1), (4, 100));
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 1)
        .unwrap();
    w.add_field(at(6, 0), FieldKind::Fire, 3).unwrap();
    upkeep(&mut w, guard);
    assert_eq!((feels(&w, guard).0, feels(&w, guard).1), (19, 85));

    let mut w = noon();
    let rabbit = put(&mut w, at(5, 0), "mon_rabbit");
    let morale = feels(&w, rabbit).1;
    w.advance_time(100).unwrap();
    let morale_before = feels(&w, rabbit).1;
    assert!((morale_before - morale).abs() <= 6);
    let start = w.elapsed_moves;
    // One square away, so that the noise is nobody's own.
    let p = w.zombies[rabbit].position;
    w.emit_sound(Point { x: p.x - 1, ..p }, 70).unwrap();
    let def = w.kind_definition(rabbit).unwrap().clone();
    let second = start / SECOND + 1;
    let heard = w.heard_between(p, start, start + 1);
    assert_eq!(heard[0].volume / 10, 6);
    w.hear(rabbit, &def, second);
    assert_eq!(feels(&w, rabbit).1, morale_before - 6);
    w.hear(rabbit, &def, second + 1);
    assert_eq!(feels(&w, rabbit).1, morale_before - 6, "heard once");
}

/// A monster of the maker's own faction does not mind a small noise.
#[test]
fn the_noise_of_the_own_faction_is_not_heard() {
    let mut w = noon();
    let a = put(&mut w, at(5, 0), "mon_rabbit");
    let b = put(&mut w, at(6, 0), "mon_rabbit");
    let before = feels(&w, b);
    let kind = w.zombies[a].kind;
    w.monster_noise(kind, w.zombies[a].position, 65, 0);
    let def = w.kind_definition(b).unwrap().clone();
    w.hear(b, &def, 1);
    assert_eq!(feels(&w, b), before);
}

/// STALK adds 1 with a chance of 1 in 5, and nothing without anger.
#[test]
fn stalking_grows_the_anger_now_and_then() {
    let mut w = noon();
    let index = put(&mut w, at(8, 0), "mon_wolf");
    let def = w.kind_definition(index).unwrap().clone();
    assert!(def.traits.temper.anger.contains("STALK"));
    let count = |w: &mut World<'static>, anger: i32| {
        (0..1000)
            .filter(|&seed| {
                let mut now = w.zombies[index].temperament(&def);
                now.anger = anger;
                now.morale = def.morale;
                w.zombies[index].keep_temperament(&def, now);
                w.upkeep(index, &def, &mut Random(seed));
                feels(w, index).0 > anger
            })
            .count()
    };
    let angry = count(&mut w, 1);
    assert!((140..=260).contains(&angry), "{angry}");
    assert_eq!(count(&mut w, 0), 0);
}

/// The plan looks at a survivor within five squares and at his health. MEAT and
/// a placating PLAYER_WEAK are read and change nothing.
#[test]
fn the_plan_counts_a_near_and_a_weak_survivor() {
    let mut w = noon();
    let near = put(&mut w, at(5, 0), "mon_wolf");
    let far = put(&mut w, at(6, 2), "mon_wolf");
    let (before_near, before_far) = (feels(&w, near), feels(&w, far));
    regard(&mut w, near);
    regard(&mut w, far);
    assert_eq!(feels(&w, near).0, before_near.0 + 5);
    assert_eq!(feels(&w, far), before_far);
    for (hp, more) in [(100, 0), (71, 0), (70, 3), (50, 5), (9, 10)] {
        let mut w = noon();
        w.hp = hp;
        let data = w.map.catalog();
        let id = data
            .monster_definitions()
            .find(|d| {
                d.traits.temper.anger.contains("PLAYER_WEAK")
                    && !d.traits.temper.anger.contains("PLAYER_CLOSE")
                    && !d.flags.contains("FACTION_MEMORY")
                    && !d.flags.contains("AQUATIC")
                    && d.vision_day > 10
            })
            .unwrap()
            .id
            .clone();
        let index = put(&mut w, at(8, 0), &id);
        let before = feels(&w, index).0;
        regard(&mut w, index);
        assert_eq!(feels(&w, index).0, before + more, "{id} at {hp}");
    }
    let data = noon().map.catalog();
    let placated = |name: &str| {
        data.monster_definitions()
            .filter(|d| d.traits.temper.placate.contains(name))
            .find(|d| !d.flags.contains("AQUATIC") && !d.traits.temper.anger.contains(name))
            .map(|d| d.id.clone())
    };
    for (name, hp) in [("MEAT", 100), ("PLAYER_WEAK", 10)] {
        let id = placated(name).expect(name);
        let mut w = noon();
        w.hp = hp;
        // BN's plan and triggers never look for meat, here on the next square.
        let meat = data.item_kind("meat").unwrap();
        w.place_item(at(2, 0), meat, 1).unwrap();
        let index = put(&mut w, at(1, 0), &id);
        let def = w.kind_definition(index).unwrap().clone();
        let mut alone = def.clone();
        alone.traits.temper.anger.clear();
        alone.fear_triggers.clear();
        let before = w.zombies[index].temperament(&alone).anger;
        w.regard(index, &alone, &mut Random(1));
        assert_eq!(w.zombies[index].temperament(&alone).anger, before, "{id}");
    }
}

/// BN's `MATING_SEASON` adds 3 in the season of the species only.
#[test]
fn the_mating_season_angers() {
    for (day, more) in [(0, 0), (28 + 1, 3)] {
        let data = crate::catalog::checkout::data();
        let mut w = noon();
        // A new calendar: the third season of 14 days is autumn.
        w.senses.as_mut().unwrap().calendar = Calendar::new(day, 12, 14).unwrap();
        let moose = put(&mut w, at(5, 0), "mon_moose");
        let def = data.monster_definition("mon_moose").unwrap();
        assert!(def.traits.young.seasons.contains("AUTUMN"));
        let before = feels(&w, moose).0;
        regard(&mut w, moose);
        assert_eq!(feels(&w, moose).0, before + more, "day {day}");
    }
}

/// A bear that sees the survivor beside her cub gets 8 anger and 4 morale once,
/// whether the cub or the bear stands nearer.
#[test]
fn a_threatened_cub_angers_its_mother() {
    for (bear, cub, more) in [(8, 3, true), (8, 4, false), (2, 3, true)] {
        let mut w = noon();
        let mother = put(&mut w, at(-bear, 0), "mon_bear");
        put(&mut w, at(cub, 0), "mon_bear_cub");
        let before = feels(&w, mother);
        regard(&mut w, mother);
        let after = feels(&w, mother);
        let cubs = if more { 8 } else { 0 };
        assert_eq!(after.0, before.0 + cubs, "{bear} {cub}");
        assert!(!more || after.2);
    }
}

/// NETHER_ATTENTION is a rule of the attitude that waits for its effect.
#[test]
fn nether_attention_waits_for_the_effect() {
    let data = crate::catalog::checkout::data();
    let blank = data.monster_definition("mon_blank").unwrap();
    assert!(nether_attack(blank, true));
    assert!(!nether_attack(blank, false));
}

/// Every species that regenerates heals by its own amount and never past its
/// maximum.
#[test]
fn every_regenerating_species_heals_its_amount() {
    let data = crate::catalog::checkout::data();
    let healers: Vec<_> = data
        .monster_definitions()
        .filter(|d| d.traits.healing.per_second > 0)
        .collect();
    assert_eq!(healers.len(), 36);
    for def in healers {
        let mut w = noon();
        let index = put(&mut w, at(8, 0), "mon_zombie");
        w.zombies[index].transform(def);
        let most = w.zombies[index].max_hp();
        let amount = def.traits.healing.per_second;
        w.zombies[index].hp = 1;
        w.heal_monsters(1, &BTreeMap::new());
        assert_eq!(w.zombies[index].hp, most.min(1 + amount), "{}", def.id);
        w.zombies[index].hp = most - 1;
        w.heal_monsters(2, &BTreeMap::new());
        assert_eq!(w.zombies[index].hp, most, "{}", def.id);
    }
}

/// A shoggoth on fire heals 35 on the second of its flames and 50 afterwards,
/// as BN puts out what cannot burn at the first pass. The length of the fire,
/// which gives the level of `onfire`, changes nothing.
#[test]
fn a_flame_weakens_the_healing() {
    for seconds in [1, 5, 10, 15] {
        let mut w = noon();
        let shoggoth = put(&mut w, at(12, 0), "mon_shoggoth");
        w.zombies[shoggoth].hp = 1;
        w.enable_death_effects().unwrap();
        w.enable_death_spawns().unwrap();
        w.enable_death_blasts().unwrap();
        w.ignite_monster(shoggoth, seconds);
        w.advance_time(100).unwrap();
        assert_eq!(w.zombies[shoggoth].hp, 36, "{seconds} s");
        w.advance_time(100).unwrap();
        assert_eq!(w.zombies[shoggoth].hp, 86, "{seconds} s");
    }
}

/// A giant naked mole-rat heals 10, and BN takes 40 % of that away while it
/// corrodes. The acid here is the timed state of a monster, not that of a spell.
#[test]
fn a_corroding_state_weakens_the_healing() {
    let mut w = noon();
    let molerat = put(&mut w, at(12, 0), "mon_nakedmolerat_giant");
    w.zombies[molerat].hp = 100;
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    let slot = w.zombies[molerat].spawn_index;
    w.afflict_monster(slot, crate::MonsterCondition::Corroding, 10, 0)
        .unwrap();
    w.heal_monsters(1, &BTreeMap::new());
    assert_eq!(w.zombies[molerat].hp, 106);
}

/// `regen_morale` lifts a shoggoth at full health to one above its species.
#[test]
fn full_health_restores_the_morale() {
    let mut w = noon();
    let shoggoth = put(&mut w, at(12, 0), "mon_shoggoth");
    let def = w.kind_definition(shoggoth).unwrap().clone();
    w.heal_monsters(1, &BTreeMap::new());
    let (anger, morale, _) = feels(&w, shoggoth);
    assert_eq!((anger, morale), (def.aggression + 1, def.morale + 1));
}

/// `mon_darkman` heals 50 in the dark with a chance of 1 in 2, and nothing in
/// daylight.
#[test]
fn the_darkness_heals() {
    let healed = |hour: u8, second: u64| {
        let mut w = field(Some(Wave::CURRENT), hour);
        let index = put(&mut w, at(12, 0), "mon_darkman");
        w.zombies[index].hp = 100;
        let def = w.kind_definition(index).unwrap().clone();
        assert!(def.traits.healing.in_dark);
        let light = w.light_at(w.zombies[index].position);
        w.heal_monsters(second, &BTreeMap::new());
        (light, w.zombies.first().map(|m| m.hp))
    };
    let night: Vec<_> = (1..=20).map(|s| healed(0, s)).collect();
    assert!(night[0].0 < 11);
    let hits = night.iter().filter(|(_, hp)| *hp > Some(100)).count();
    assert!((4..=16).contains(&hits), "{hits}");
    assert!(night.iter().all(|(light, hp)| {
        *hp == Some(100) || *hp == Some(100 + rules::dark_healing(*light, 600))
    }));
}

/// A SUNDEATH species takes 100 to the torso each second under the open sky by
/// day, and none under a roof or by night.
#[test]
fn the_sun_burns_what_cannot_bear_it() {
    let data = crate::catalog::checkout::data();
    let species = data
        .monster_definitions()
        .filter(|d| d.flags.contains("SUNDEATH"))
        .count();
    assert_eq!(species, 7);
    for (hour, roofed, lost) in [(12, false, 100), (12, true, 0), (0, false, 0)] {
        let mut w = field(Some(Wave::CURRENT), hour);
        if roofed {
            let spec: MapSpec = serde_json::from_value(json!({
                "rows": vec![".".repeat(32); 24], "fill_ter": "t_floor"
            }))
            .unwrap();
            w.map = spec.build(data).unwrap();
            w.refresh_senses();
        }
        let index = put(&mut w, at(12, 0), "mon_darkman");
        let most = w.zombies[index].hp;
        w.heal_monsters(1, &BTreeMap::new());
        assert_eq!(most - w.zombies[index].hp, lost, "{hour} {roofed}");
        // The survivor who sees it is told why, once for each monster.
        let told: Vec<_> = w.sunburnt_monsters().collect();
        let expected: &[&str] = if lost > 0 { &["mon_darkman"] } else { &[] };
        assert_eq!(told, expected, "{hour} {roofed}");
    }
}

/// An absence cools the anger as BN does and heals by the seconds that are
/// left. A goose heals too little to see.
#[test]
fn an_absence_calms_and_heals() {
    for (seconds, anger) in [(100, 25), (200, 7), (400, 0)] {
        let mut w = noon();
        let goose = put(&mut w, at(8, 0), "mon_goose_canadian");
        let def = w.kind_definition(goose).unwrap().clone();
        let mut now = w.zombies[goose].temperament(&def);
        now.anger = 50;
        w.zombies[goose].keep_temperament(&def, now);
        w.zombies[goose].hp = 1;
        w.elapsed_moves = seconds * SECOND;
        w.settle_moods(0, &w.monster_slots());
        assert_eq!(feels(&w, goose).0, anger);
        assert!(w.zombies[goose].hp <= 2);
    }
    let mut w = noon();
    let zombie = put(&mut w, at(8, 0), "mon_zombie_radiation_2");
    w.zombies[zombie].hp = 20;
    w.elapsed_moves = 60 * SECOND;
    w.settle_moods(0, &w.monster_slots());
    assert_eq!(w.zombies[zombie].hp, 150);
}

/// One long wait and many short ones end alike, with a save in the middle.
#[test]
fn a_split_wait_ends_like_a_long_one() {
    let start = || {
        let mut rows = vec![".".repeat(32); 24];
        // Keep the wolf in sight at circular distance 5 behind reinforced
        // glass so it builds mood without killing the survivor during the wait.
        for (y, row) in (6..=8).zip(&mut rows[6..=8]) {
            for x in 5..=7 {
                if (x, y) != (6, 7) {
                    row.replace_range(x..=x, "G");
                }
            }
        }
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": rows, "fill_ter": "t_dirt", "terrain": {"G": "t_reinforced_glass"}
        }))
        .unwrap();
        let data = crate::catalog::checkout::data();
        let mut w = World::new(spec.build(data).unwrap(), HOME).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.seed_combat(7);
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_lifecycle(7).unwrap();
        w.enable_senses(Calendar::new(0, 12, 14).unwrap()).unwrap();
        let zombie = put(&mut w, at(20, 8), "mon_zombie_radiation_2");
        w.zombies[zombie].hp = 20;
        put(&mut w, at(-4, -3), "mon_wolf");
        w
    };
    let mut long = start();
    long.advance_time(2000).unwrap();
    let mut split = start();
    for _ in 0..10 {
        split.advance_time(100).unwrap();
    }
    let mut split = load(start(), save(&split)).unwrap();
    for _ in 0..10 {
        split.advance_time(100).unwrap();
    }
    // The notices are the only difference: they cover one action each.
    split.clear_action_feedback();
    long.clear_action_feedback();
    let (a, b) = (save(&split), save(&long));
    let differ: Vec<&str> = a
        .as_object()
        .unwrap()
        .keys()
        .filter(|k| a[k.as_str()] != b[k.as_str()])
        .map(String::as_str)
        .collect();
    assert_eq!(differ, Vec::<&str>::new());
    assert_eq!(long.zombies[0].hp, 120);
    assert!(long.zombies[1].timers.state.mood.is_some());
}

/// The healing in view is told until the next action, and survives a save.
#[test]
fn healing_in_view_is_told_once() {
    let mut w = noon();
    let zombie = put(&mut w, at(6, 0), "mon_zombie_radiation_2");
    w.zombies[zombie].hp = 20;
    w.zombies[zombie].credit = 0;
    w.heal_monsters(1, &BTreeMap::new());
    w.heal_monsters(2, &BTreeMap::new());
    let expected = [Healed {
        slot: w.zombies[zombie].spawn_index,
        monster: "mon_zombie_radiation_2".into(),
        amount: 10,
        dark: false,
    }];
    assert_eq!(w.healed_monsters(), expected);
    let copy = load(fresh(&w, noon()), save(&w)).unwrap();
    assert_eq!(copy.healed_monsters(), expected);
    w.clear_action_feedback();
    assert!(w.healed_monsters().is_empty());
}

/// A campaign of the release before neither gets angry nor heals, and writes
/// none of the new state.
#[test]
fn an_earlier_campaign_does_not_change() {
    let wave = Wave::of_release("0.209.0").unwrap();
    let mut w = field(Some(wave), 12);
    let goose = put(&mut w, at(3, 0), "mon_goose_canadian");
    let zombie = put(&mut w, at(20, 8), "mon_zombie_radiation_2");
    w.zombies[zombie].hp = 20;
    strike(&mut w, goose, 10);
    w.emit_sound(HOME, 65).unwrap();
    w.advance_time(1000).unwrap();
    assert_eq!(attitude(&w, goose), MonsterAttitude::Flee);
    assert_eq!(w.zombies[zombie].hp, 20);
    let saved = save(&w);
    let text = saved.to_string();
    for key in ["\"mood\":", "\"grudges\":", "\"heals\":", "\"maker\":"] {
        assert!(!text.contains(key), "{key}");
    }
}

/// A calm monster writes nothing, and values that play cannot reach are
/// refused, as is the state in a game without the rule.
#[test]
fn only_reachable_state_loads() {
    let mut w = noon();
    let moose = put(&mut w, at(8, 0), "mon_moose");
    let calm = save(&w);
    strike(&mut w, moose, 15);
    let angry = save(&w);
    let def = w.kind_definition(moose).unwrap().clone();
    let rest = w.zombies[moose].resting(&def);
    w.zombies[moose].keep_temperament(&def, rest);
    assert!(w.zombies[moose].timers.state.mood.is_none());
    assert_ne!(calm, angry);

    let edit = |change: &dyn Fn(&mut Value)| {
        let mut saved = angry.clone();
        change(&mut saved["zones"][0]["monsters"][0]["timers"]["state"]);
        load(fresh(&w, noon()), saved).map(drop)
    };
    assert!(edit(&|_| ()).is_ok());
    assert!(edit(&|s| s["mood"]["anger"] = json!(1001)).is_err());
    assert!(edit(&|s| s["grudges"] = json!({"towards":{}})).is_err());
    assert!(edit(&|s| s["grudges"] = json!({"towards":{"": 1}})).is_err());
    assert!(edit(&|s| s["grudges"] = json!({"towards":{"player": i32::MIN}})).is_ok());
    // A faction that no species has comes from an import alone.
    assert!(edit(&|s| s["grudges"] = json!({"towards":{"nobody": 1}})).is_err());
    assert!(edit(&|s| s["grudges"] = json!({"towards":{"zombie": 1}})).is_ok());
    let old = Wave::of_release("0.209.0").unwrap();
    assert!(load(fresh(&w, field(Some(old), 12)), angry.clone()).is_err());
}

/// Give a monster the record that an import of a BN save keeps.
fn imported(w: &mut World<'static>, index: usize, extra: Value) {
    let actor = &mut w.zombies[index];
    let mut native = json!({
        "position":actor.position,"kind":actor.kind.id(),"speed":null,"credit":0,
        "mood":{"anger":null,"morale":null,"aggro_character":null,"player_anger":0,"friendly":false},
        "evolution":{"upgrades":true,"upgrade_time":0,"last_updated":0},
        "bleeding":0,"bleed_seconds":0,"stunned":0,"downed":0,"cooldowns":{},"disabled":[],
        "no_extra_death_drops":false,"items":[]
    });
    for (key, value) in extra.as_object().unwrap() {
        native[key] = value.clone();
    }
    actor.native = Some(std::sync::Arc::new(serde_json::from_value(native).unwrap()));
}

/// An imported mood at the limits of an integer is bounded at the first hit
/// and does not overflow.
#[test]
fn an_extreme_mood_takes_a_hit() {
    for value in [i32::MAX, i32::MIN] {
        let mut w = noon();
        let moose = put(&mut w, at(8, 0), "mon_moose");
        let mood = json!({"anger":value,"morale":value,"aggro_character":false,
            "player_anger":0,"friendly":false});
        imported(&mut w, moose, json!({ "mood": mood }));
        strike(&mut w, moose, 15);
        assert!(feels(&w, moose).0.abs() <= rules::LIMIT);
    }
}

/// BN's `has_flag` reads the flags of the single monster too. A wolf with
/// SUNDEATH of its own burns under the noon sun.
#[test]
fn a_flag_of_the_single_monster_counts() {
    let mut w = noon();
    let wolf = put(&mut w, at(12, 0), "mon_wolf");
    let most = w.zombies[wolf].hp;
    w.heal_monsters(1, &BTreeMap::new());
    assert_eq!(w.zombies[wolf].hp, most);
    imported(&mut w, wolf, json!({"monster_flags":["SUNDEATH"]}));
    w.heal_monsters(2, &BTreeMap::new());
    assert!(w.zombies.first().map_or(true, |m| m.hp < most));
}

/// A species can angry at noise, not only fear it: the giant mole rat takes
/// one point of anger for each 10 dB.
#[test]
fn a_noise_angers_those_that_mind_it_so() {
    let mut w = noon();
    let rat = put(&mut w, at(5, 0), "mon_nakedmolerat_giant");
    let before = feels(&w, rat).0;
    let p = w.zombies[rat].position;
    w.emit_sound(Point { x: p.x - 1, ..p }, 70).unwrap();
    let def = w.kind_definition(rat).unwrap();
    let loud = i32::from(w.heard_between(p, 0, 1)[0].volume / 10);
    w.hear(rat, def, 1);
    assert!(loud > 0);
    assert_eq!(feels(&w, rat).0, before + loud);
}

/// BN hears down to 10 dB below the 35 dB around it, so a noise of 30 dB moves
/// a rabbit. Its own kind's noise does not, but one of a person on its own
/// square does: only a monster that made a noise is its maker.
#[test]
fn faint_noises_and_their_makers() {
    let heard = |volume: u8, by_rabbit: bool| {
        let mut w = noon();
        let rabbit = put(&mut w, at(5, 0), "mon_rabbit");
        let before = feels(&w, rabbit).1;
        let p = w.zombies[rabbit].position;
        if by_rabbit {
            let kind = w.zombies[rabbit].kind;
            w.monster_noise(kind, p, volume, 0);
        } else {
            w.emit_sound(p, volume).unwrap();
        }
        let def = w.kind_definition(rabbit).unwrap();
        w.hear(rabbit, def, 1);
        before - feels(&w, rabbit).1
    };
    assert_eq!(heard(30, false), 3);
    assert_eq!(heard(24, false), 0);
    assert_eq!(heard(65, false), 6);
    assert_eq!(heard(65, true), 0);
}

/// A noise of a friendly faction is not heard either: small mammals do not
/// start at the noise of each other's friends, but do at a wolf's.
#[test]
fn a_friendly_faction_is_not_heard() {
    let data = crate::catalog::checkout::data();
    let rabbit_def = data.monster_definition("mon_rabbit").unwrap();
    let own = &rabbit_def.default_faction;
    let friend = data.monster_definitions().find(|d| {
        d.default_faction != *own
            && data.faction_relation(own, &d.default_faction) == FactionRelation::Friendly
    });
    let morale = |id: &str| {
        let mut w = noon();
        let rabbit = put(&mut w, at(5, 0), "mon_rabbit");
        let before = feels(&w, rabbit).1;
        let p = w.zombies[rabbit].position;
        let kind = put(&mut w, at(20, 8), id);
        let kind = w.zombies[kind].kind;
        w.monster_noise(kind, p, 65, 0);
        let def = w.kind_definition(rabbit).unwrap();
        w.hear(rabbit, def, 1);
        before - feels(&w, rabbit).1
    };
    assert_eq!(morale("mon_wolf"), 6);
    let friend = friend.expect("a friend of the rabbits").id.clone();
    assert_eq!(morale(&friend), 0, "{friend}");
}

/// `Character::hp_percentage` sums head four times, torso three times and ten
/// further parts, six of which this game never damages.
#[test]
fn a_weak_survivor_is_one_by_all_parts_of_bn() {
    let angered = |hits: &[(crate::BodyPart, u16)]| {
        let mut w = noon();
        w.enable_injuries().unwrap();
        for &(part, percent) in hits {
            let max = w.injuries().unwrap().part(part).max_hp;
            w.receive_damage(part, max * percent / 100, crate::InjuryKind::Bash);
        }
        let mutant = put(&mut w, at(8, 0), "mon_mutant_experimental");
        let before = feels(&w, mutant).0;
        regard(&mut w, mutant);
        feels(&w, mutant).0 - before
    };
    // All main parts at about 60 %: BN counts 74 %, not weak.
    let all: Vec<_> = crate::BodyPart::MAIN.map(|p| (p, 40)).into();
    assert_eq!(angered(&all), 0);
    // A head at 12 %, the rest whole: 79 %.
    assert_eq!(angered(&[(crate::BodyPart::Head, 88)]), 0);
    let worse: Vec<_> = crate::BodyPart::MAIN.map(|p| (p, 60)).into();
    assert!(angered(&worse) > 0, "about 60 %");
}

/// Damage with `apply_damage` alone blames the culprit: a blast of either side
/// leaves a remembering monster with a grudge, also when it dies of it.
#[test]
fn a_blast_is_blamed_on_who_set_it_off() {
    let stats = crate::ExplosionStats {
        damage: 40,
        radius: 2,
        fuse: 0,
        fragment_damage: 0,
        fragment_range: 0,
        fragment_type: crate::DamageType::Bullet,
        fragment_armor_percent: 100,
    };
    // Campaigns with settlement rules damage the surroundings of a blast and
    // hit its victims on another path.
    for settled in [false, true] {
        let world = || {
            if !settled {
                return noon();
            }
            let mut w = field(Some(Wave::CURRENT), 12);
            w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 1)
                .unwrap();
            w.enable_settlement(Calendar::new(0, 12, 14).unwrap())
                .unwrap();
            assert!(w.blast_damage_enabled());
            w
        };
        let mut w = world();
        let bot = put(&mut w, at(6, 0), "mon_chickenbot");
        let moose = put(&mut w, at(6, 1), "mon_moose");
        w.blast_at(at(6, 0), stats, 0);
        assert!(w.zombies[bot].hp < w.zombies[bot].stats.hp);
        assert!(w.zombies[bot].anger_towards("player") > 0, "{settled}");
        assert!(feels(&w, moose).2, "{settled}");

        let mut w = world();
        let bot = put(&mut w, at(6, 0), "mon_chickenbot");
        let mut queue = super::super::ranged::BlastQueue::default();
        queue.push("mon_zombie", at(6, 0), stats, Random(1));
        queue.resolve(&mut w);
        assert!(w.zombies[bot].anger_towards("zombie") > 0, "{settled}");
        assert_eq!(w.zombies[bot].anger_towards("player"), 0);

        // A kill by a blast leaves a grudge in those that saw it.
        let mut w = world();
        put(&mut w, at(3, 0), "mon_chickenbot");
        put(&mut w, at(3, 6), "mon_chickenbot");
        w.zombies[0].hp = 1;
        let witness = w.zombies[1].spawn_index;
        w.blast_at(at(3, 0), stats, 0);
        let witness = w.monster_index(witness).unwrap();
        assert_eq!(w.zombies.len(), 1);
        assert_eq!(w.zombies[witness].anger_towards("player"), 15, "{settled}");
    }
}

/// A long action pays for several turns at once. Invalidate the sound paths
/// as on arriving downstairs and check that a mutant still hears the first
/// second's noise, just as it does after a save and reload on the landing.
#[test]
fn a_sound_on_landing_survives_the_start_of_a_long_action() {
    let mut direct = noon();
    let at = at(7, -4);
    let mutant = put(&mut direct, at, "mon_mutant_experimental");
    let mut quiet = fresh(&direct, noon());
    direct.emit_sound(at, 65).unwrap();
    direct.observe();
    direct.bump_topology_epoch();
    let mut loaded = load(fresh(&direct, noon()), save(&direct)).unwrap();
    for world in [&mut direct, &mut loaded, &mut quiet] {
        let load = world.load();
        world.advance_clock(Outcome::Waited, 0, 400, load);
        assert_eq!(world.sound_at(at), 0);
    }
    assert!(feels(&loaded, mutant).0 > feels(&quiet, mutant).0);
    assert_eq!(feels(&direct, mutant), feels(&loaded, mutant));
    assert_eq!(save(&direct), save(&loaded));
}

/// BN's `can_hear`: a deaf rabbit does not start at a noise. The check gives
/// the rabbit the state Deaf and lets it hear 65 dB.
#[test]
fn a_deaf_monster_hears_nothing() {
    let mut w = noon();
    let rabbit = put(&mut w, at(5, 0), "mon_rabbit");
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    let before = feels(&w, rabbit);
    let (slot, p) = (w.zombies[rabbit].spawn_index, w.zombies[rabbit].position);
    w.afflict_monster(slot, crate::MonsterCondition::Deaf, 100, 1)
        .unwrap();
    w.emit_sound(p, 65).unwrap();
    let def = w.kind_definition(rabbit).unwrap();
    w.hear(rabbit, def, 1);
    assert_eq!(feels(&w, rabbit), before);
}

/// A noise that draws a monster without frightening it is passed over below
/// 90 dB when a neutral faction makes it. No species of the game has both, so
/// a wasp, neutral to robots, gets the SOUND trigger of its insect species
/// added. A robot makes a noise, then a louder one, then a person one.
#[test]
fn a_drawn_monster_passes_over_neutral_noise() {
    let data = crate::catalog::checkout::data();
    let mut wasp_def = data.monster_definition("mon_wasp").unwrap().clone();
    wasp_def.traits.temper.anger.insert("SOUND".to_owned());
    let robot = &data
        .monster_definition("mon_secubot")
        .unwrap()
        .default_faction;
    let relation = data.faction_relation(&wasp_def.default_faction, robot);
    assert_eq!(relation, FactionRelation::Neutral);
    let heard = |volume: u8, by_robot: bool| {
        let mut w = noon();
        let wasp = put(&mut w, at(5, 0), "mon_wasp");
        let bot = put(&mut w, at(9, 0), "mon_secubot");
        let before = feels(&w, wasp).0;
        let p = w.zombies[wasp].position;
        if by_robot {
            let kind = w.zombies[bot].kind;
            w.monster_noise(kind, p, volume, 0);
        } else {
            w.emit_sound(p, volume).unwrap();
        }
        w.hear(wasp, &wasp_def, 1);
        feels(&w, wasp).0 - before
    };
    assert_eq!(heard(70, true), 0);
    assert!(heard(100, true) > 0);
    assert!(heard(70, false) > 0);
    // One that fears both noises and near enemies is not drawn by noise, and so
    // hears a neutral faction too.
    wasp_def
        .fear_triggers
        .extend(["SOUND", "PLAYER_CLOSE"].map(str::to_owned));
    let mut w = noon();
    let wasp = put(&mut w, at(5, 0), "mon_wasp");
    let bot = put(&mut w, at(9, 0), "mon_secubot");
    let before = feels(&w, wasp).1;
    let (p, kind) = (w.zombies[wasp].position, w.zombies[bot].kind);
    w.monster_noise(kind, p, 70, 0);
    w.hear(wasp, &wasp_def, 1);
    assert!(feels(&w, wasp).1 < before);
}

/// The weather muffles a noise once. Under heavy rain a noise of 40 dB still
/// passes the floor of 33 dB around a rabbit, as in BN.
#[test]
fn the_weather_counts_once_against_a_noise() {
    let mut w = noon();
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 1)
        .unwrap();
    w.environment
        .as_mut()
        .unwrap()
        .current
        .as_mut()
        .unwrap()
        .sound_attenuation = 8;
    let rabbit = put(&mut w, at(5, 0), "mon_rabbit");
    let before = feels(&w, rabbit).1;
    let p = w.zombies[rabbit].position;
    w.emit_sound(p, 40).unwrap();
    let def = w.kind_definition(rabbit).unwrap();
    w.hear(rabbit, def, 1);
    assert_eq!(before - feels(&w, rabbit).1, 4);
}

/// PRIORITIZE_TARGETS divides the distance by the target's power, 2 for an
/// unarmed person. The zombie master takes a person 8 squares away as within
/// 5, and one 12 squares away not.
#[test]
fn a_smart_monster_rates_how_near_a_person_is() {
    for (away, anger) in [(8, 5), (12, 0)] {
        let mut w = noon();
        let master = put(&mut w, at(away, 0), "mon_zombie_master");
        let def = w.kind_definition(master).unwrap().clone();
        let mut now = w.zombies[master].temperament(&def);
        now.anger = 0;
        w.zombies[master].keep_temperament(&def, now);
        regard(&mut w, master);
        assert_eq!(feels(&w, master).0, anger, "{away}");
    }
}

/// Each monster that heals in view is told of by itself.
#[test]
fn each_healer_is_told_of() {
    let mut w = noon();
    for p in [at(6, 0), at(6, 2)] {
        let zombie = put(&mut w, p, "mon_zombie_radiation_2");
        w.zombies[zombie].hp = 20;
        w.zombies[zombie].credit = 0;
    }
    w.heal_monsters(1, &BTreeMap::new());
    let amounts: Vec<_> = w.healed_monsters().iter().map(|h| h.amount).collect();
    assert_eq!(amounts, [5, 5]);
}

/// A summon dies without FRIEND_DIED in BN, so nobody bears a grudge for it.
#[test]
fn a_dead_summon_is_not_mourned() {
    for summoned in [false, true] {
        let mut w = noon();
        let victim = put(&mut w, at(3, 0), "mon_chickenbot");
        let witness = put(&mut w, at(3, 2), "mon_chickenbot");
        if summoned {
            w.zombies[victim].summon = Some(
                serde_json::from_value(json!({
                    "friendly":false,"spell":"test","level":0,"cast_at":0,"until":100000
                }))
                .unwrap(),
            );
        }
        let witness = w.zombies[witness].spawn_index;
        strike(&mut w, victim, 10000);
        let witness = w.monster_index(witness).unwrap();
        let grudge = w.zombies[witness].anger_towards("player");
        // FRIEND_ATTACKED is 15 either way, FRIEND_DIED 15 more.
        assert_eq!(grudge, if summoned { 15 } else { 30 });
    }
}

/// A friendly summon's blow is a blow of a monster: those that see an angry
/// goose hit mind it, as BN's `on_hit` has them do.
#[test]
fn a_summon_strikes_as_a_monster() {
    let mut w = noon();
    let summon = put(&mut w, at(3, 0), "mon_wolf");
    let goose = put(&mut w, at(4, 0), "mon_goose_canadian");
    let witness = put(&mut w, at(6, 1), "mon_goose_canadian");
    w.zombies[summon].summon = Some(
        serde_json::from_value(json!({
            "friendly":true,"spell":"test","level":0,"cast_at":0,"until":100000
        }))
        .unwrap(),
    );
    let def = w.kind_definition(goose).unwrap();
    let mut now = w.zombies[goose].temperament(def);
    (now.anger, now.aggro) = (50, true);
    w.zombies[goose].keep_temperament(def, now);
    assert_eq!(attitude(&w, goose), MonsterAttitude::Attack);
    let before = feels(&w, witness).0;
    w.advance_summons(0);
    assert!(w.zombies[goose].hp < w.zombies[goose].stats.hp);
    assert_eq!(feels(&w, witness).0, before + 15);
}

/// BN passes the driver to `apply_damage`: an animal run over is angry at
/// people.
#[test]
fn a_vehicle_blames_its_driver() {
    let mut w = noon();
    let data = w.map.catalog();
    w.enable_vehicles(data.vehicle_catalog().unwrap(), Calendar::default())
        .unwrap();
    let id = w
        .spawn_vehicle("bicycle", at(1, 1), crate::Direction::East, 0)
        .unwrap();
    let moose = put(&mut w, at(3, 1), "mon_moose");
    assert!(!feels(&w, moose).2);
    // It stands still for the car to reach it.
    w.zombies[moose].charge_moves(100_000);
    w.vehicle_action(id, crate::vehicles::VehicleAction::Board)
        .unwrap();
    w.vehicle_action(id, crate::vehicles::VehicleAction::Start)
        .unwrap();
    let drive = crate::vehicles::VehicleAction::Drive {
        steer: 0,
        throttle: 1,
    };
    assert!((0..4).any(|_| w.vehicle_action(id, drive).unwrap().collision));
    assert!(w.zombies[moose].hp < w.zombies[moose].stats.hp);
    assert!(feels(&w, moose).2);
}

/// The plan takes a resident for its target when one is nearest, and reads the
/// health of that resident for PLAYER_WEAK. Without any resident and with the
/// survivor out of sight nothing moves.
#[test]
fn a_weak_resident_is_counted() {
    let data = crate::catalog::checkout::data();
    let mutant = data.monster_definition("mon_mutant_experimental").unwrap();
    assert!(mutant.traits.temper.anger.contains("PLAYER_WEAK"));
    for (hp, more) in [(100, 0), (25, 8)] {
        let mut w = noon();
        w.enable_community(data.community_catalog().unwrap())
            .unwrap();
        let id = w.spawn_npc("guard", at(0, 6)).unwrap();
        let max = w.npc_mut(id).max_hp();
        let n = w.npc_mut(id);
        n.hp = max * hp / 100;
        // Behind the walls of the cell the survivor is out of sight.
        w.player = at(7, -4);
        let index = put(&mut w, at(0, 9), "mon_mutant_experimental");
        // Only a person that it would attack becomes its target.
        let mut now = w.zombies[index].temperament(mutant);
        (now.anger, now.aggro) = (50, true);
        w.zombies[index].keep_temperament(mutant, now);
        let before = feels(&w, index).0;
        regard(&mut w, index);
        let near = i32::from(mutant.traits.temper.anger.contains("PLAYER_CLOSE")) * 5;
        assert_eq!(feels(&w, index).0 - before, near + more, "{hp}");
    }
}

/// A wounded healer and an angry animal on a map that the survivor leaves come
/// back as BN's `batch_turns` leaves them, with a save while away. A healer
/// that revives on the return gets no healing for the time it was dead.
#[test]
fn an_absence_is_settled_on_the_return() {
    let away = |seconds: u32| {
        let mut w = noon();
        let zombie = put(&mut w, at(20, 8), "mon_zombie_radiation_2");
        w.zombies[zombie].hp = 20;
        let goose = put(&mut w, at(-8, -8), "mon_goose_canadian");
        let def = w.kind_definition(goose).unwrap();
        let mut now = w.zombies[goose].temperament(def);
        now.anger = 50;
        w.zombies[goose].keep_temperament(def, now);
        w.enter_zone("out", Some(noon())).unwrap();
        w.advance_time(seconds * 100).unwrap();
        let saved: WorldSnapshot = serde_json::from_value(save(&w)).unwrap();
        let spawns = [
            (at(20, 8), "mon_zombie_radiation_2"),
            (at(-8, -8), "mon_goose_canadian"),
        ];
        let valley = || {
            let mut w = noon();
            for (p, id) in spawns {
                put(&mut w, p, id);
            }
            w
        };
        let mut w = valley();
        w.restore_snapshot(&saved, |_| Ok(noon())).unwrap();
        w.enter_zone("valley", None).unwrap();
        (w.zombies[0].hp, feels(&w, 1).0)
    };
    assert_eq!(away(20), (120, 45));
    assert_eq!(away(100), (150, 25));
    let mut stayed = noon();
    let zombie = put(&mut stayed, at(20, 8), "mon_zombie_radiation_2");
    stayed.zombies[zombie].hp = 20;
    stayed.advance_time(2000).unwrap();
    assert_eq!(stayed.zombies[zombie].hp, away(20).0);
}

/// The maker of a noise is saved, and only a faction of a species loads.
#[test]
fn the_maker_of_a_noise_is_saved_and_checked() {
    let mut w = noon();
    let rabbit = put(&mut w, at(5, 0), "mon_rabbit");
    let kind = w.zombies[rabbit].kind;
    w.monster_noise(kind, at(5, 0), 65, 0);
    let saved = save(&w);
    let own = &w.kind_definition(rabbit).unwrap().default_faction;
    let text = saved.to_string();
    let maker = format!("\"maker\":\"{own}\"");
    assert!(text.contains(&maker), "{text}");
    load(fresh(&w, noon()), saved).unwrap();
    let forged = text.replace(&maker, "\"maker\":\"nobody\"");
    let forged = serde_json::from_str(&forged).unwrap();
    assert!(load(fresh(&w, noon()), forged).is_err());
}

/// BN's `batch_turns` runs for those that lived through the absence. A zombie
/// that revives on the return has its half health, with no healing for the
/// hours that it lay dead.
#[test]
fn a_revived_healer_does_not_heal_the_absence() {
    let mut w = noon();
    let zombie = put(&mut w, at(20, 8), "mon_zombie_radiation_2");
    let most = w.zombies[zombie].stats.hp;
    // A blow far past its health would leave no body that can rise.
    strike(&mut w, zombie, u32::from(most));
    assert!(w.zombies.is_empty());
    w.enter_zone("out", Some(noon())).unwrap();
    w.advance_time(24 * 3600 * 100).unwrap();
    w.enter_zone("valley", None).unwrap();
    assert_eq!(w.zombies.len(), 1, "it revives");
    assert!(w.zombies[0].hp <= most.div_ceil(2), "{}", w.zombies[0].hp);
}

/// Gives a monster a mood of its own.
fn set_mood(w: &mut World<'static>, index: usize, anger: i32, morale: i32) {
    let def = w.kind_definition(index).unwrap();
    let mut now = w.zombies[index].temperament(def);
    (now.anger, now.morale, now.aggro) = (anger, morale, true);
    w.zombies[index].keep_temperament(def, now);
}

/// BN cuts the circular distance to the survivor to whole squares and rounds
/// the one that decides whether a monster flees. A wolf notices the survivor
/// from (4,4), which is 5 squares, and not from (5,4), which is 6. It is put
/// on a diagonal because both kinds of distance agree on a straight line.
#[test]
fn a_diagonal_is_measured_as_in_bn() {
    for (x, y, anger) in [(5, 5, 0), (5, 4, 0), (4, 4, 5)] {
        let mut w = noon();
        let wolf = put(&mut w, at(x, y), "mon_wolf");
        let before = feels(&w, wolf).0;
        regard(&mut w, wolf);
        assert_eq!(feels(&w, wolf).0 - before, anger, "{x} {y}");
    }
    // At (4,4) the rounded distance is 6, so an animal that only follows does
    // not flee and keeps its morale. At (2,2) it does and calms at once.
    for (away, fled) in [(4, false), (2, true)] {
        let mut w = noon();
        let wolf = put(&mut w, at(away, away), "mon_wolf");
        set_mood(&mut w, wolf, 60, -50);
        let def = w.kind_definition(wolf).unwrap();
        assert_eq!(attitude(&w, wolf), MonsterAttitude::Follow);
        w.restore_morale(wolf, def);
        assert_eq!(feels(&w, wolf).1 > 0, fled, "{away}");
    }
    // A cub at (3,3) is 4 squares from the survivor, too far to anger.
    for (away, anger) in [(3, 0), (2, 8)] {
        let mut w = noon();
        let bear = put(&mut w, at(-10, 0), "mon_bear");
        put(&mut w, at(away, away), "mon_bear_cub");
        let before = feels(&w, bear).0;
        regard(&mut w, bear);
        assert_eq!(feels(&w, bear).0 - before, anger, "{away}");
    }
    // MATING_SEASON shares the truncated circular distance with PLAYER_CLOSE:
    // an autumn moose at (4,4) gets +3, while at (5,4) it gets 0.
    for (x, y, anger) in [(5, 4, 0), (4, 4, 3)] {
        let mut w = noon();
        w.senses.as_mut().unwrap().calendar = Calendar::new(28 + 1, 12, 14).unwrap();
        let moose = put(&mut w, at(x, y), "mon_moose");
        let before = feels(&w, moose).0;
        regard(&mut w, moose);
        assert_eq!(feels(&w, moose).0 - before, anger, "moose {x} {y}");
    }
    // HOSTILE_CLOSE against another monster uses BN's rounded distance:
    // (4,3) is 5 squares, (4,4) is 6.
    for (dx, dy, anger) in [(4, 4, 0), (4, 3, 5)] {
        let mut w = noon();
        let wolf = put(&mut w, at(-9, -4), "mon_wolf");
        put(&mut w, at(-9 + dx, -4 + dy), "mon_zombie");
        let before = feels(&w, wolf).0;
        regard(&mut w, wolf);
        assert_eq!(feels(&w, wolf).0 - before, anger, "hostile {dx} {dy}");
    }
    // GROUP_MORALE also uses the rounded distance: a dog at (6,6) is 8 away
    // (+2 morale, not +4 from Chebyshev 6).
    let mut w = noon();
    let dog = put(&mut w, at(-10, -10), "mon_dog");
    put(&mut w, at(-4, -4), "mon_dog");
    set_mood(&mut w, dog, 0, 0);
    regard(&mut w, dog);
    assert_eq!(feels(&w, dog).1, 2);
}

/// `process_sight` of BN: a monster of a hostile faction angers when it is
/// rated within 5 and nearer than the target so far. So of two zombies the
/// farther one counts only when it is looked at first.
#[test]
fn a_near_hostile_monster_angers() {
    for (first, second, anger) in [(2, 4, 5), (4, 2, 10), (7, 7, 0)] {
        let mut w = noon();
        let wolf = put(&mut w, at(-9, 0), "mon_wolf");
        put(&mut w, at(-9, first), "mon_zombie");
        put(&mut w, at(-9, -second), "mon_zombie");
        let before = feels(&w, wolf).0;
        regard(&mut w, wolf);
        assert_eq!(feels(&w, wolf).0 - before, anger, "{first} {second}");
    }
    // A remembering monster keeps the anger for the faction of the other.
    let mut w = noon();
    let wolf = put(&mut w, at(-9, 0), "mon_wolf");
    put(&mut w, at(-9, 2), "mon_zombie");
    let mut def = w.kind_definition(wolf).unwrap().clone();
    def.flags.insert("FACTION_MEMORY".to_owned());
    w.regard(wolf, &def, &mut Random(1));
    assert_eq!(w.zombies[wolf].anger_towards("zombie"), 5);
    assert_eq!(w.zombies[wolf].anger_towards("player"), 0);
    // A pet is filed under "player", so a remembering monster blames "player"
    // rather than the pet's original species faction.
    let mut w = noon();
    let wolf = put(&mut w, at(-9, 0), "mon_wolf");
    let dog = put(&mut w, at(-9, 2), "mon_dog");
    w.zombies[dog].timers.friendly_until = Some(u64::MAX);
    let mut def = w.kind_definition(wolf).unwrap().clone();
    def.flags.insert("FACTION_MEMORY".to_owned());
    w.regard(wolf, &def, &mut Random(1));
    assert_eq!(w.zombies[wolf].anger_towards("player"), 5);
    assert_eq!(w.zombies[wolf].anger_towards("dog"), 0);
}

/// PLAYER_WEAK reads the health of whatever the plan is after, a monster
/// included: at half health a zombie angers a wolf by 5 more.
#[test]
fn a_weak_hostile_monster_angers() {
    for (hurt, anger) in [(false, 5), (true, 10)] {
        let mut w = noon();
        let wolf = put(&mut w, at(-9, 0), "mon_wolf");
        let zombie = put(&mut w, at(-9, 2), "mon_zombie");
        if hurt {
            w.zombies[zombie].hp = w.zombies[zombie].max_hp() / 2;
        }
        let before = feels(&w, wolf).0;
        regard(&mut w, wolf);
        assert_eq!(feels(&w, wolf).0 - before, anger, "{hurt}");
    }
    // A remembering monster stores HOSTILE_WEAK against the target's faction.
    let mut w = noon();
    let wolf = put(&mut w, at(-9, 0), "mon_wolf");
    let zombie = put(&mut w, at(-9, 2), "mon_zombie");
    w.zombies[zombie].hp = w.zombies[zombie].max_hp() / 2;
    let mut def = w.kind_definition(wolf).unwrap().clone();
    def.flags.insert("FACTION_MEMORY".to_owned());
    w.regard(wolf, &def, &mut Random(1));
    assert_eq!(w.zombies[wolf].anger_towards("zombie"), 10);
    // And a weak pet is blamed on "player".
    let mut w = noon();
    let wolf = put(&mut w, at(-9, 0), "mon_wolf");
    let dog = put(&mut w, at(-9, 2), "mon_dog");
    w.zombies[dog].timers.friendly_until = Some(u64::MAX);
    w.zombies[dog].hp = w.zombies[dog].max_hp() / 2;
    let mut def = w.kind_definition(wolf).unwrap().clone();
    def.flags.insert("FACTION_MEMORY".to_owned());
    w.regard(wolf, &def, &mut Random(1));
    assert_eq!(w.zombies[wolf].anger_towards("player"), 10);
    assert_eq!(w.zombies[wolf].anger_towards("dog"), 0);
}

/// The choice between monsters reads the mood of this module: a wolf attacks
/// a zombie only once something made it angry.
#[test]
fn a_provoked_monster_turns_on_another() {
    let mut w = noon();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    let wolf = put(&mut w, at(-9, 0), "mon_wolf");
    let zombie = put(&mut w, at(-9, 2), "mon_zombie");
    let [wolf_slot, zombie_slot] = [wolf, zombie].map(|i| w.zombies[i].spawn_index);
    assert_eq!(w.monster_quarry(wolf_slot), None);
    set_mood(&mut w, wolf, 50, 20);
    assert_eq!(w.monster_quarry(wolf_slot), Some(zombie_slot));
}

/// A pet is of the survivor's side, so it gives no courage to the pack that it
/// was born to.
#[test]
fn a_pet_gives_no_group_morale() {
    for (pet, more) in [(false, true), (true, false)] {
        let mut w = noon();
        let dog = put(&mut w, at(-9, 0), "mon_dog");
        let other = put(&mut w, at(-9, 2), "mon_dog");
        if pet {
            w.zombies[other].timers.friendly_until = Some(u64::MAX);
        }
        set_mood(&mut w, dog, 0, 0);
        regard(&mut w, dog);
        assert_eq!(feels(&w, dog).1 > 0, more, "{pet}");
    }
}
