use super::*;
use crate::{catalog::checkout::checkout, MapSpec, Wave, WorldSnapshot};
use serde_json::{json, Value};
use std::sync::OnceLock;

/// Calendar seconds of turn zero of the default calendar: day 15 at 08:00.
const START: u64 = 15 * DAY_SECONDS + 8 * 3600;
const DAYS: u64 = DAY_SECONDS * SECOND;
/// The chicken of these tests: 2 days are 5 days in a 30-day season.
const PERIOD: u64 = 5 * DAYS;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let beast = |id: &str, more: Value| {
            let mut row = json!({"type":"MONSTER","id":id,"material":"flesh","weight":"2 kg",
                "hp":8,"speed":0,"flags":["IMMOBILE","ANIMAL"]});
            for (key, value) in more.as_object().unwrap() {
                row[key] = value.clone();
            }
            row
        };
        let lays = |count: u32| json!({"baby_egg":"egg","baby_count":count,"baby_timer":2});
        let bears = |count: u32| json!({"baby_monster":"young","baby_count":count,"baby_timer":2});
        Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_dirt","name":"dirt","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
                {"type":"material","id":"flesh","rotting":true,"chip_resist":1},
                {"type":"COMESTIBLE","id":"egg","weight":"57 g","volume":"50 ml","calories":80,
                 "spoils_in":"7 days","comestible_type":"FOOD"},
                // As the gum of My Sweet Cataclysm: food that nobody can eat.
                {"type":"COMESTIBLE","id":"gum","weight":"1 g","volume":"5 ml","comestible_type":"FOOD",
                 "flags":["NO_INGEST"]},
                beast("young", json!({})),
                beast("gummer", json!({"reproduction":{"baby_egg":"gum","baby_count":1,"baby_timer":2}})),
                beast("hen", json!({"reproduction":lays(3)})),
                beast("cow", json!({"reproduction":bears(1)})),
                beast("herd", json!({"reproduction":bears(20)})),
                beast("summer_hen", json!({"reproduction":lays(1),"baby_flags":["SUMMER"]})),
                beast("slow_hen", json!({"flags":["IMMOBILE"],
                    "reproduction":{"baby_egg":"egg","baby_count":1,"baby_timer":30}})),
                beast("pup", json!({"copy-from":"cow","flags":["IMMOBILE","ANIMAL","NO_BREED"]})),
            ])
            .to_string(),
        )
        .unwrap()
    })
}

fn at(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn empty() -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":vec![".........";9],"fill_ter":"t_dirt"})).unwrap();
    World::new(spec.build(data()).unwrap(), at(0, 0)).unwrap()
}

fn yard_in(id: &str, seed: u64, wave: Wave) -> World<'static> {
    let mut w = empty();
    w.enable_wave(wave).unwrap();
    w.enable_lifecycle(seed).unwrap();
    w.spawn_monster(at(4, 4), id).unwrap();
    w
}

fn yard(id: &str, seed: u64) -> World<'static> {
    yard_in(id, seed, Wave::CURRENT)
}

/// Jump to one second before `moves` and play that second.
fn reach(w: &mut World<'_>, moves: u64) {
    w.elapsed_moves = moves - SECOND;
    w.advance_time(SECOND as u32).unwrap();
}

/// The elapsed moves of the first midnight at or after `moves`.
fn midnight_after(moves: u64) -> u64 {
    let second = START + moves / SECOND;
    (second.div_ceil(DAY_SECONDS) * DAY_SECONDS - START) * SECOND
}

fn eggs(w: &World<'_>) -> u32 {
    w.instances().filter(|i| w.item_id(i.kind) == "egg").count() as u32
}

fn young(w: &World<'_>) -> usize {
    w.monsters()
        .iter()
        .filter(|m| m.kind.id() == "young")
        .count()
}

fn next_date(w: &World<'_>) -> u64 {
    w.features.breeding.as_ref().unwrap().next["valley"][&0]
}

/// A lifecycle seed whose first date gives young (a female) or none (a male).
fn seed_for(id: &str, female: bool) -> u64 {
    (0..200)
        .find(|&seed| {
            let mut w = yard(id, seed);
            reach(&mut w, midnight_after(PERIOD));
            (eggs(&w) + young(&w) as u32 > 0) == female
        })
        .unwrap()
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn load(mut fresh: World<'static>, saved: Value) -> Result<World<'static>> {
    let saved: WorldSnapshot = serde_json::from_value(saved)?;
    fresh.restore_snapshot(&saved, |_| Ok(empty()))?;
    Ok(fresh)
}

/// Every reproducing species of BN's data is read with its interval, count,
/// season and young. 105 records declare `reproduction`; with inheritance
/// 124 species keep a date. Compare a few with the JSON by hand.
#[test]
fn checkout_reads_every_reproducing_species() {
    let (data, _) = checkout();
    let dated: Vec<_> = data
        .monster_definitions()
        .filter(|d| d.life.breeding.dated())
        .collect();
    assert_eq!(dated.len(), 124);
    for def in &dated {
        let rule = &def.life.breeding;
        assert!(rule.bears(), "{}", def.id);
        assert_ne!(rule.monster.is_some(), rule.egg.is_some(), "{}", def.id);
        if let Some(id) = &rule.monster {
            assert!(data.monster_definition(id).is_some(), "{id}");
        }
        if let Some(id) = &rule.egg {
            assert!(data.item_kind(id).is_some(), "{id}");
        }
    }
    let rule = |id: &str| data.monster_definition(id).unwrap().life.breeding.clone();
    let chicken = rule("mon_chicken");
    assert_eq!(
        (chicken.egg.as_deref(), chicken.count, chicken.seconds),
        (Some("egg_chicken"), 1, Some(2 * DAY_SECONDS))
    );
    let dog = rule("mon_dog");
    assert_eq!(
        (dog.monster.as_deref(), dog.interval(true, 0, 30)),
        (Some("mon_dog_pup"), Some(579 * DAY_SECONDS))
    );
    assert!(data
        .monster_definition("mon_dog_pup")
        .unwrap()
        .flags
        .contains("NO_BREED"));
    assert!(dated.iter().any(|d| !d.life.breeding.seasons.is_empty()));
}

/// The first date is one interval after the creature arrived, and BN acts on
/// it at the next midnight. A female bears then for sure, one to the count,
/// and the next date is one interval after the due one.
#[test]
fn a_female_bears_at_the_midnight_after_its_date() {
    let seed = seed_for("hen", true);
    let mut w = yard("hen", seed);
    let midnight = midnight_after(PERIOD);
    assert!(midnight > PERIOD);
    reach(&mut w, midnight - SECOND);
    assert_eq!((eggs(&w), next_date(&w)), (0, PERIOD));
    reach(&mut w, midnight);
    assert!((1..=3).contains(&eggs(&w)));
    assert_eq!(next_date(&w), 2 * PERIOD);
    assert_eq!(w.items_at(at(4, 4)).len(), 1);
}

/// BN rolls the sex with one in two in every call. Half of the calls bear.
#[test]
fn about_half_of_the_first_dates_bear() {
    let born = (0..80)
        .filter(|&seed| {
            let mut w = yard("cow", seed);
            reach(&mut w, midnight_after(PERIOD));
            young(&w) == 1
        })
        .count();
    assert!((25..=55).contains(&born), "{born}");
}

/// A male gets nothing, and the date still moves on.
#[test]
fn a_male_only_moves_the_date() {
    let mut w = yard("cow", seed_for("cow", false));
    reach(&mut w, midnight_after(PERIOD));
    assert_eq!((young(&w), next_date(&w)), (0, 2 * PERIOD));
}

/// The young of a wild parent are wild and stand within three squares. They
/// get their own date one interval after birth.
#[test]
fn young_are_born_near_their_parent() {
    let mut w = yard("cow", seed_for("cow", true));
    let midnight = midnight_after(PERIOD);
    reach(&mut w, midnight);
    let baby = w
        .monsters()
        .iter()
        .find(|m| m.kind.id() == "young")
        .unwrap();
    assert!(baby.position.x.abs_diff(4) <= 3 && baby.position.y.abs_diff(4) <= 3);
    assert!(!baby.bn_friendly());
    assert_eq!(baby.spawn_index, super::super::SlotRange::Births.start());
}

/// A pet's young are pets, as map::spawn_monsters makes them, and its eggs
/// carry SPAWN_FRIENDLY. A NO_BREED species never bears but keeps its date.
#[test]
fn pets_have_friendly_young_and_no_breed_species_none() {
    for id in ["cow", "hen"] {
        let seed = seed_for(id, true);
        let mut w = yard(id, seed);
        let mut state = w.zombies[0].allegiance();
        state.friendly = true;
        state.pet = Some(1);
        w.zombies[0].set_allegiance(state);
        reach(&mut w, midnight_after(PERIOD));
        if id == "cow" {
            let baby = w
                .monsters()
                .iter()
                .find(|m| m.kind.id() == "young")
                .unwrap();
            assert!(baby.bn_friendly() && baby.bn_pet_effect());
        } else {
            let egg = w.instances().find(|i| w.item_id(i.kind) == "egg").unwrap();
            assert!(w.friendly_egg(egg.id));
        }
    }
    let mut wild = yard("hen", seed_for("hen", true));
    reach(&mut wild, midnight_after(PERIOD));
    let egg = wild
        .instances()
        .find(|i| wild.item_id(i.kind) == "egg")
        .unwrap();
    assert!(!wild.friendly_egg(egg.id));
    for seed in 0..20 {
        let mut w = yard("pup", seed);
        reach(&mut w, midnight_after(PERIOD));
        assert_eq!((young(&w), next_date(&w)), (0, 2 * PERIOD));
    }
}

const HOME: Point = Point { x: 4, y: 4 };

/// A campaign of BN's data with everything that riding animals need, and one
/// animal of `id` next to the survivor, who carries cattle fodder.
fn farm(id: &str, seed: u64) -> World<'static> {
    let data = crate::catalog::checkout::data();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":vec![".........";9],"fill_ter":"t_floor"})).unwrap();
    let map = spec.build(data).unwrap();
    let mut w = World::from_frontier(
        crate::GeneratedMap {
            map,
            spawns: vec![crate::Spawn::new(SpawnKind::Monster, id, HOME, 1)],
        },
        seed,
        at(3, 4),
    )
    .unwrap();
    let survivor = crate::Survivor::new(data);
    w.enable_wave(Wave::CURRENT).unwrap();
    w.set_survivor(survivor).unwrap();
    let mut profile = crate::character::CharacterProfile::valley(survivor, 0);
    profile.skills.insert("survival".into(), 5);
    w.enable_training(&profile).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_lifecycle(seed).unwrap();
    let calendar = crate::Calendar::new(0, 12, 30).unwrap();
    w.enable_senses(calendar).unwrap();
    w.enable_mobility(0).unwrap();
    w.enable_environment(calendar, 42).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_web_fields().unwrap();
    w.enable_animal_mounts(175).unwrap();
    w.enable_animal_care().unwrap();
    let food = w.place_single_by_id(HOME, "cattlefodder").unwrap();
    assert!(matches!(w.pickup(food), crate::Outcome::PickedUp(_)));
    w
}

fn farm_load(id: &str, seed: u64, saved: Value) -> World<'static> {
    let saved: WorldSnapshot = serde_json::from_value(saved).unwrap();
    let mut fresh = farm(id, seed);
    fresh.restore_snapshot(&saved, |_| unreachable!()).unwrap();
    fresh
}

/// The first midnight at or after `moves` of this world's own calendar.
fn night(w: &World<'_>, moves: u64) -> u64 {
    let calendar = w.companion_calendar();
    let second = calendar.seconds(moves);
    moves + (second.div_ceil(DAY_SECONDS) * DAY_SECONDS - second) * SECOND
}

fn first_date(w: &World<'_>) -> u64 {
    *w.features.breeding.as_ref().unwrap().next[w.active_zone()]
        .values()
        .next()
        .unwrap()
}

/// A cow tamed with pet food is BN's pet: its calf is a pet too, and stays
/// one after a save and load. Without the food the calf is wild.
#[test]
fn a_fed_cow_has_a_pet_calf() {
    for fed in [true, false] {
        let mut born = 0;
        for seed in 0..12 {
            let mut w = farm("mon_cow", seed);
            if fed {
                w.feed_animal(crate::Direction::East).unwrap();
            } else {
                w.advance_time(1).unwrap();
            }
            let midnight = night(&w, first_date(&w));
            reach(&mut w, midnight);
            let calves: Vec<_> = w
                .monsters()
                .iter()
                .filter(|m| m.kind.id() == "mon_cow_calf")
                .collect();
            if calves.is_empty() {
                continue;
            }
            born += 1;
            for calf in calves {
                assert_eq!(
                    (calf.bn_friendly(), calf.bn_pet_effect(), calf.leash_pet()),
                    (fed, fed, fed)
                );
            }
            let back = farm_load("mon_cow", seed, save(&w));
            assert_eq!(save(&back), save(&w));
            assert!(back
                .monsters()
                .iter()
                .filter(|m| m.kind.id() == "mon_cow_calf")
                .all(|m| m.bn_pet_effect() == fed));
        }
        assert!(born > 0);
    }
}

/// The pup of a fed dog is a pet of a mountable species without any food of
/// its own, so it has the pet rules of riding animals at once.
#[test]
fn a_pet_born_animal_counts_as_tamed() {
    let mut pups = 0;
    for seed in 0..12 {
        let mut w = farm("mon_dog", seed);
        let now = w.elapsed_moves;
        w.zombies[0].accept_food(now);
        w.advance_time(1).unwrap();
        let midnight = night(&w, first_date(&w));
        reach(&mut w, midnight);
        for pup in w.monsters().iter().filter(|m| m.kind.id() == "mon_dog_pup") {
            assert!(pup.is_animal_mount());
            pups += 1;
        }
    }
    assert!(pups > 0);
}

/// The saved birth time of the item with this id.
fn born_at(value: &Value, id: u64) -> Option<i64> {
    let rows: Box<dyn Iterator<Item = &Value>> = match value {
        Value::Object(map) if map.get("id") == Some(&id.into()) && map.contains_key("born_at") => {
            return map["born_at"].as_i64();
        }
        Value::Object(map) => Box::new(map.values()),
        Value::Array(rows) => Box::new(rows.iter()),
        _ => return None,
    };
    rows.into_iter().find_map(|row| born_at(row, id))
}

/// BN lays the egg with the date as its birthday. A hen whose date passed
/// some days before the call leaves an egg of that age.
#[test]
fn a_laid_egg_is_as_old_as_its_date() {
    let mut eggs = 0;
    for seed in 0..12 {
        let mut w = farm("mon_chicken", seed);
        w.advance_time(1).unwrap();
        let due = first_date(&w);
        let midnight = night(&w, due + 3 * DAYS);
        reach(&mut w, midnight);
        for egg in w.instances().filter(|i| w.item_id(i.kind) == "egg_chicken") {
            let born = born_at(&save(&w), egg.id).expect("saved egg");
            // The age is whole seconds, measured in the second that ends here.
            assert!(born.abs_diff(due as i64) < SECOND, "{born} {due}");
            eggs += 1;
        }
    }
    assert!(eggs > 0);
}

/// A parent that ate in the last day raises the largest litter by 30 percent.
#[test]
fn a_fed_parent_in_a_world_has_the_larger_litter() {
    let most = |fed: bool| {
        (0..60)
            .map(|seed| {
                let mut w = yard("herd", seed);
                let midnight = midnight_after(PERIOD);
                if fed {
                    w.zombies[0].accept_food(midnight - SECOND);
                }
                reach(&mut w, midnight);
                young(&w)
            })
            .max()
            .unwrap()
    };
    assert!(most(false) <= 20);
    assert!((21..=26).contains(&most(true)));
}

/// A yard of a campaign that ages its food.
fn larder(id: &str, seed: u64) -> World<'static> {
    let mut w = yard(id, seed);
    w.set_survivor(crate::Survivor::new(data())).unwrap();
    w.enable_needs().unwrap();
    w
}

/// What: a save with a laid egg loads again, whether the egg is food or not.
/// Why: only food has an age, and a load refuses a birth time on any other
/// item. How: a hen and a gum layer bear some hours after their date in a
/// campaign with needs; the egg is as old as its date, the gum has no age.
#[test]
fn laid_items_with_and_without_food_data_load_again() {
    for (id, item) in [("hen", "egg"), ("gummer", "gum")] {
        let seed = (0..200)
            .find(|&seed| {
                let mut w = larder(id, seed);
                reach(&mut w, midnight_after(PERIOD));
                let laid = w.instances().any(|i| w.item_id(i.kind) == item);
                laid
            })
            .unwrap();
        let mut w = larder(id, seed);
        reach(&mut w, midnight_after(PERIOD));
        let laid = w.instances().find(|i| w.item_id(i.kind) == item).unwrap();
        let saved = save(&w);
        let born = born_at(&saved, laid.id).unwrap_or(0);
        if item == "egg" {
            assert!(born.abs_diff(PERIOD as i64) < SECOND, "{born}");
        } else {
            assert_eq!(born, 0);
        }
        let back = load(larder(id, seed), saved.clone()).unwrap();
        assert_eq!(save(&back), saved);
    }
}

/// monster::on_load acts on a date that passed while the survivor was away,
/// without waiting for midnight, and a save in between changes nothing.
#[test]
fn a_return_acts_on_a_passed_date_at_once() {
    let seed = seed_for("hen", true);
    let mut w = yard("hen", seed);
    reach(&mut w, PERIOD - 7200 * SECOND);
    w.enter_zone("far", Some(empty())).unwrap();
    reach(&mut w, PERIOD + 7200 * SECOND);
    assert!(PERIOD + 7200 * SECOND < midnight_after(PERIOD));
    w.enter_zone("valley", None).unwrap();
    let mut back = load(yard("hen", seed), save(&w)).unwrap();
    assert_eq!(save(&back), save(&w));
    w.advance_time(1).unwrap();
    back.advance_time(1).unwrap();
    assert!(eggs(&w) > 0);
    assert_eq!(next_date(&w), 2 * PERIOD);
    assert_eq!(save(&back), save(&w));
}

/// A yard of terrain `odd`: under the parent only, or everywhere but there.
fn patched(id: &str, seed: u64, odd: &str, flags: Value, under: bool) -> World<'static> {
    let data = Catalog::from_json(
        &json!([
            {"type":"terrain","id":"t_dirt","name":"dirt","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
            {"type":"terrain","id":odd,"name":"odd","move_cost":2,"symbol":",","flags":flags},
            {"type":"material","id":"flesh","rotting":true,"chip_resist":1},
            {"type":"COMESTIBLE","id":"egg","weight":"57 g","volume":"50 ml","calories":80,
             "spoils_in":"7 days","comestible_type":"FOOD"},
            {"type":"MONSTER","id":"young","material":"flesh","weight":"2 kg","hp":8,"speed":0,
             "flags":["PATH_AVOID_DANGER_1"]},
            {"type":"MONSTER","id":"beast","material":"flesh","weight":"2 kg","hp":8,"speed":0,
             "flags":["IMMOBILE"],"reproduction":{"baby_monster":"young","baby_count":2,"baby_timer":"5 days"}},
            {"type":"MONSTER","id":"layer","material":"flesh","weight":"2 kg","hp":8,"speed":0,
             "flags":["IMMOBILE"],"reproduction":{"baby_egg":"egg","baby_count":2,"baby_timer":"5 days"}}
        ])
        .to_string(),
    )
    .unwrap();
    let data: &'static Catalog = Box::leak(Box::new(data));
    let (around, middle) = if under {
        (".........", "....,....")
    } else {
        (",,,,,,,,,", ",,,,.,,,,")
    };
    let mut rows = vec![around; 9];
    rows[4] = middle;
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":rows,"fill_ter":"t_dirt","terrain":{",":odd}}))
            .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), at(0, 0)).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.enable_lifecycle(seed).unwrap();
    w.spawn_monster(at(4, 4), id).unwrap();
    w
}

/// map::spawn_monsters places a young only where it can walk, so a species
/// that avoids danger is not born into lava.
#[test]
fn young_are_not_born_into_lava() {
    for seed in 0..10 {
        let mut w = patched("beast", seed, "t_lava", json!("TRANSPARENT"), false);
        reach(&mut w, midnight_after(PERIOD));
        assert_eq!(young(&w), 0);
    }
}

/// BN lays with add_item_or_charges: a square that takes no items passes the
/// eggs on to a neighbour.
#[test]
fn eggs_leave_a_square_that_takes_no_items() {
    let mut laid = 0;
    for seed in 0..10 {
        let mut w = patched(
            "layer",
            seed,
            "t_bin",
            json!(["TRANSPARENT", "NOITEM"]),
            true,
        );
        reach(&mut w, midnight_after(PERIOD));
        assert!(w.items_at(at(4, 4)).is_empty());
        laid += eggs(&w);
    }
    assert!(laid > 0);
}

/// A save can hold the last item id. No egg fits then, and nothing fails.
#[test]
fn a_full_id_space_lays_no_egg() {
    let mut w = yard("hen", seed_for("hen", true));
    w.items.last_id = u64::MAX;
    reach(&mut w, midnight_after(PERIOD));
    assert_eq!(eggs(&w), 0);
}

/// A creature that grew into a breeding species, on the game's own path or
/// BN's imported one, is dated from the first look, not from its arrival.
#[test]
fn a_grown_parent_is_dated_from_now() {
    let mut w = yard("young", 0);
    w.elapsed_moves = 100 * DAYS;
    let hen = data().monster_definition("hen").unwrap();
    w.zombies[0].transform(hen);
    w.advance_time(1).unwrap();
    assert_eq!(next_date(&w), 100 * DAYS + 1 + PERIOD);
}

/// A dead creature keeps no date.
#[test]
fn the_dead_lose_their_dates() {
    let mut w = yard("cow", 0);
    w.advance_time(1).unwrap();
    assert_eq!(next_date(&w), PERIOD);
    w.kill_monster(0);
    w.advance_time(1).unwrap();
    assert!(w.features.breeding.as_ref().unwrap().next["valley"].is_empty());
    let saved = save(&w);
    assert_eq!(save(&load(yard("cow", 0), saved.clone()).unwrap()), saved);
}

/// A SUMMER species bears nothing for a spring date and can for a summer one.
/// The default calendar turns to summer on day 30, 15 days after the start.
#[test]
fn only_dates_in_season_bear() {
    for seed in 0..20 {
        let mut w = yard("summer_hen", seed);
        reach(&mut w, midnight_after(2 * PERIOD));
        assert_eq!(eggs(&w), 0, "{seed}");
    }
    let born = (0..40).any(|seed| {
        let mut w = yard("summer_hen", seed);
        for n in 1..=6 {
            reach(&mut w, midnight_after(n * PERIOD));
        }
        eggs(&w) > 0
    });
    assert!(born);
}

/// One long absence walks every date in one call, so the later odds fall to
/// 1 in 3, 5, 7: forty dates give a female about 3 litters, not 40. No more
/// young fit than the 48 squares around the parent.
#[test]
fn a_long_absence_is_bounded() {
    let mut most = 0;
    for seed in 0..30 {
        let mut w = yard("herd", seed);
        let back = midnight_after(40 * PERIOD);
        reach(&mut w, back);
        assert!(next_date(&w) > back && next_date(&w) <= back + PERIOD);
        assert!(young(&w) <= 48);
        most = most.max(young(&w));
        let dates = back / PERIOD;
        let mut one_by_one = yard("cow", seed);
        reach(&mut one_by_one, back);
        assert!((young(&one_by_one) as u64) < dates / 3, "{seed}");
    }
    assert!(most > 20, "{most}");
}

/// BN finds an egg older than twice its shelf life of 7 days rotted away.
/// A female whose date is met 10 days late leaves eggs, one met 20 days late
/// leaves none. The slow hen is no ANIMAL, so its 30 days stay as they are.
#[test]
fn eggs_of_old_dates_have_rotted_away() {
    let due = 30 * DAYS;
    let laid = |seed, late: u64| {
        let mut w = yard("slow_hen", seed);
        reach(&mut w, midnight_after(due + late * DAYS));
        eggs(&w)
    };
    let female = (0..100).find(|&seed| laid(seed, 0) > 0).unwrap();
    assert!(laid(female, 10) > 0);
    assert_eq!(laid(female, 20), 0);
}

/// Save between two dates and after a birth, load into a new game and play on.
/// The same young must appear and the saves stay equal.
#[test]
fn saves_resume_with_the_same_young() {
    for id in ["cow", "hen"] {
        let seed = seed_for(id, true);
        let mut w = yard(id, seed);
        reach(&mut w, PERIOD / 2);
        let mut back = load(yard(id, seed), save(&w)).unwrap();
        assert_eq!(save(&back), save(&w));
        for n in 1..=4 {
            reach(&mut w, midnight_after(n * PERIOD));
            reach(&mut back, midnight_after(n * PERIOD));
            assert_eq!(save(&back), save(&w));
            back = load(yard(id, seed), save(&back)).unwrap();
            assert_eq!(save(&back), save(&w));
        }
        assert!(young(&w) + eggs(&w) as usize > 0);
    }
}

/// A save must not lose the dates of the young it has, name a date that play
/// cannot set, or keep dates made under other reproduction data.
#[test]
fn restores_reject_impossible_dates() {
    let seed = seed_for("cow", true);
    let mut w = yard("cow", seed);
    reach(&mut w, midnight_after(PERIOD));
    let good = save(&w);
    let reject = |edit: &dyn Fn(&mut Value)| {
        let mut bad = good.clone();
        edit(&mut bad);
        assert!(load(yard("cow", seed), bad.clone()).is_err(), "{bad}");
    };
    reject(&|v| {
        v["features"].as_object_mut().unwrap().remove("breeding");
    });
    reject(&|v| v["features"]["breeding"]["rules"] = 1.into());
    reject(&|v| v["features"]["breeding"]["next"]["valley"]["0"] = u64::MAX.into());
    reject(&|v| v["features"]["breeding"]["next"]["nowhere"] = json!({"0": 1}));
    reject(&|v| v["features"]["breeding"]["friendly_eggs"] = json!([99]));
    // A date before any interval has passed, one sooner than the parent is
    // old enough for, a birth that never happened and a map never left.
    reject(&|v| v["features"]["breeding"]["next"]["valley"]["0"] = 0.into());
    reject(&|v| v["features"]["breeding"]["next"]["valley"]["0"] = (PERIOD - 1).into());
    let unborn = (super::super::SlotRange::Births.start() + 90).to_string();
    reject(&|v| v["features"]["breeding"]["next"]["valley"][unborn.as_str()] = PERIOD.into());
    reject(&|v| v["features"]["breeding"]["returned"] = "nowhere".into());
}

/// A campaign of 0.209.0 keeps its rules: no date, no young, no new field.
#[test]
fn earlier_campaigns_do_not_breed() {
    let wave = Wave::of_release("0.209.0").unwrap();
    for seed in 0..10 {
        let mut w = yard_in("cow", seed, wave);
        reach(&mut w, midnight_after(3 * PERIOD));
        assert_eq!(w.monsters().len(), 1);
        assert!(w.features.breeding.is_none());
        let saved = save(&w);
        assert!(saved["features"].get("breeding").is_none());
        let back = load(yard_in("cow", seed, wave), saved.clone()).unwrap();
        assert_eq!(save(&back), saved);
    }
}

/// What: a breeding monster originating from a wandering horde (`"horde"`)
/// is skipped by `breeding_parents`. Why: `"horde"` has no entry in
/// `life.zones`, so recording a date under it made snapshots unloadable.
/// How: attach a horde visitor origin to a cow, cross midnight, assert no
/// `"horde"` date is recorded, and round-trip the snapshot.
#[test]
fn horde_origin_monster_is_skipped_by_breeding_dates() {
    let seed = seed_for("cow", true);
    let horde_yard = || {
        let mut w = yard("cow", seed);
        w.set_survivor(crate::Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        let slot = super::super::SlotRange::Visitors.start();
        w.zombies[0].spawn_index = slot;
        let origin = serde_json::from_value(json!({
            "zone": super::super::migration::hordes::ORIGIN,
            "slot": 0,
            "born": 0,
        }))
        .unwrap();
        std::sync::Arc::make_mut(
            w.lifecycle
                .as_mut()
                .unwrap()
                .zones
                .get_mut("valley")
                .unwrap(),
        )
        .visitors
        .insert(slot, origin);
        w
    };
    let mut w = horde_yard();
    assert!(w.breeding_parents().is_empty());
    reach(&mut w, midnight_after(PERIOD));
    assert!(w.features.breeding.as_ref().map_or(true, |b| !b
        .next
        .contains_key(super::super::migration::hordes::ORIGIN)));
    if let Some(breeding) = &w.features.breeding {
        breeding.validate(&w, &horde_yard()).unwrap();
    }
    // Without a breeding date on `"horde"`, the breeding section of a snapshot is clean.
    let saved = save(&w);
    assert!(saved["features"].get("breeding").is_none());
}

/// What: a hallucination of a beast has no date for its young, and a save
/// that holds such a date opens without it. Why: games up to 0.212.0 dated
/// it, and then refused their own save. How: imagine a hen, let a turn pass,
/// and add the date to the save by hand.
#[test]
fn a_hallucination_has_no_young() {
    let mut w = yard("hen", 1);
    w.spawn_hallucination("hen", at(6, 6)).unwrap();
    let slot = w.monsters().iter().find(|m| m.is_hallucination());
    let slot = slot.unwrap().spawn_index;
    w.advance_time(SECOND as u32).unwrap();
    let mut saved = save(&w);
    let dates = &mut saved["features"]["breeding"]["next"]["valley"];
    assert_eq!(dates.as_object().unwrap().len(), 1);
    dates[slot.to_string()] = json!(PERIOD);
    let back = load(yard("hen", 1), saved).unwrap();
    assert_eq!(save(&back), save(&w));
}
