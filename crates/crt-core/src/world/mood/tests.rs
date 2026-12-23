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
    assert_eq!(w.zombies[bot].anger_at_mount("player"), 26);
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
    w.emit_sound(w.zombies[a].position, 65).unwrap();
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
        let Some(id) = placated(name) else { continue };
        let mut w = noon();
        w.hp = hp;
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
/// as BN puts out what cannot burn at the first pass.
#[test]
fn a_flame_weakens_the_healing() {
    let mut w = noon();
    let shoggoth = put(&mut w, at(12, 0), "mon_shoggoth");
    w.zombies[shoggoth].hp = 1;
    w.enable_death_effects().unwrap();
    w.enable_death_spawns().unwrap();
    w.enable_death_blasts().unwrap();
    w.ignite_monster(shoggoth, 5);
    w.advance_time(100).unwrap();
    assert_eq!(w.zombies[shoggoth].hp, 36);
    w.advance_time(100).unwrap();
    assert_eq!(w.zombies[shoggoth].hp, 86);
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
        w.settle_moods(0);
        assert_eq!(feels(&w, goose).0, anger);
        assert!(w.zombies[goose].hp <= 2);
    }
    let mut w = noon();
    let zombie = put(&mut w, at(8, 0), "mon_zombie_radiation_2");
    w.zombies[zombie].hp = 20;
    w.elapsed_moves = 60 * SECOND;
    w.settle_moods(0);
    assert_eq!(w.zombies[zombie].hp, 150);
}

/// One long wait and many short ones end alike, with a save in the middle.
#[test]
fn a_split_wait_ends_like_a_long_one() {
    let start = || {
        let mut w = noon();
        let zombie = put(&mut w, at(20, 8), "mon_zombie_radiation_2");
        w.zombies[zombie].hp = 20;
        put(&mut w, at(-5, -5), "mon_wolf");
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
    let old = Wave::of_release("0.209.0").unwrap();
    assert!(load(fresh(&w, field(Some(old), 12)), angry.clone()).is_err());
}

/// An imported mood at the limits of an integer loads into the game and does
/// not overflow at the next hit.
#[test]
fn an_extreme_mood_takes_a_hit() {
    for value in [i32::MAX, i32::MIN] {
        let mut w = noon();
        let moose = put(&mut w, at(8, 0), "mon_moose");
        let def = w.kind_definition(moose).unwrap().clone();
        w.zombies[moose].keep_temperament(
            &def,
            Temperament {
                anger: value,
                morale: value,
                aggro: false,
            },
        );
        strike(&mut w, moose, 15);
        assert!(feels(&w, moose).0.abs() <= rules::LIMIT);
    }
}
