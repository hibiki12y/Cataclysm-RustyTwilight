//! Games in a world whose options the player chose.

use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Mutex,
};

use crt_core::{
    setup::{world_options, OptionKind, WorldSetup},
    OptionValue,
};

use super::*;

/// A survivor for this world. Some options forbid the usual one.
fn draft(data: &Catalog) -> CharacterOptions {
    let cities = data.options().int("CITY_SIZE") != Some(0);
    let pools = data.options().text("CHARACTER_POINT_POOLS");
    CharacterOptions {
        name: Some("이현".into()),
        scenario: if cities { "evacuee" } else { "wilderness" }.into(),
        profession: "unemployed".into(),
        map_start: true,
        freeform: !matches!(pools, Some("multi_pool" | "no_freeform")),
        ..Default::default()
    }
}

/// Start, play some minutes, save, open and save again.
fn plays(data: &Catalog, turns: usize) -> Vec<u8> {
    let (_, maps) = checkout();
    let options = draft(data);
    let mut game = Session::new(start(data, 42, &options).build(data, Some(maps)).unwrap());
    for _ in 0..turns {
        game.key('.').unwrap();
    }
    let bytes = checkpoint::encode(data, &game).unwrap();
    let opened = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert!(checkpoint::encode(data, &opened).unwrap() == bytes);
    bytes
}

/// What: a setup without choices is the game of today. Why: it must not move
/// a world, nor add to its save. How: the same seed with and without it, also
/// when a client names every default.
#[test]
fn a_world_without_choices_is_the_same_world() {
    let (data, _) = checkout();
    let before = plays(data, 3);
    let named = world_options(data.options());
    let named = WorldSetup {
        options: (named.into_iter())
            .map(|option| (option.id.to_owned(), option.default))
            .collect(),
        ..Default::default()
    };
    for setup in [WorldSetup::default(), named] {
        let world = data.for_world(&setup).unwrap();
        assert!(plays(&world, 3) == before);
    }
}

/// What: a save keeps the choices, and opens only under them. Why: the map
/// comes from the seed and the options each time a save is opened. How: save a
/// world with a name and small cities, find the options in the file, open it
/// on the shared data by itself, and refuse it on another world.
#[test]
fn a_save_opens_with_the_options_of_its_world() {
    let (data, maps) = checkout();
    let mut setup = WorldSetup {
        name: Some("새 터전".into()),
        ..Default::default()
    };
    setup.set_option("CITY_SIZE", "2").unwrap();
    let world = data.for_world(&setup).unwrap();
    let bytes = plays(&world, 1);
    assert!(bytes != plays(data, 1));
    let error = checkpoint::decode_with_maps(&bytes, data, maps)
        .err()
        .unwrap();
    assert!(error.to_string().contains("other options"), "{error:#}");

    let path = std::env::temp_dir().join(format!("crt-world-setup-{}", std::process::id()));
    std::fs::write(&path, &bytes).unwrap();
    let saved = checkpoint::load(&path);
    std::fs::remove_file(&path).unwrap();
    let saved = saved.unwrap();
    assert_eq!(saved.world, setup);
    let again = saved.world_catalog(data).unwrap().unwrap();
    assert_eq!(again.world_setup(), &setup);
    checkpoint::restore_authorized(saved, &again, Some(maps), &[]).unwrap();
}

/// What: a game on a random day of a frozen season, long after the cataclysm.
/// Why: the first day comes from the seed and the options, and a save must
/// find the same one. How: start it, compare the clock with the rule of the
/// options, and open its save.
#[test]
fn a_late_start_keeps_its_date() {
    let (data, maps) = checkout();
    let mut setup = WorldSetup::default();
    for (name, value) in [
        ("INITIAL_DAY", "-1"),
        ("SPAWN_DELAY", "300"),
        ("INITIAL_TIME", "23"),
        ("SEASON_LENGTH", "14"),
        ("ETERNAL_SEASON", "true"),
    ] {
        setup.set_option(name, value).unwrap();
    }
    let world = data.for_world(&setup).unwrap();
    let asked = crt_core::setup::Asked {
        seed: 42,
        ..Default::default()
    };
    let expected = world.beginning(asked).unwrap();
    assert!(expected.day >= 300 && expected.random);
    let bytes = plays(&world, 3);
    let game = checkpoint::decode_with_maps(&bytes, &world, maps).unwrap();
    let mission = &game.mission;
    assert_eq!(mission.calendar(), Some(expected.calendar));
    assert_eq!(mission.clock().unwrap().hour, 23);
    assert_eq!(mission.world.days_since_cataclysm(), Some(300));
}

/// What: every option at both ends of its range. Why: a rule that reads an
/// option must stand its extremes, in play and in a save. How: a world for
/// each value, with some turns of play, saved and opened. The rates of the
/// item categories share one world, because one rule reads them all.
#[test]
fn every_option_can_stand_its_extremes() {
    let (data, _) = checkout();
    let mut cases = vec![];
    let mut shared = [WorldSetup::default(), WorldSetup::default()];
    for option in world_options(data.options()) {
        let values = match option.kind {
            OptionKind::Bool => [false, true].map(OptionValue::Bool).to_vec(),
            OptionKind::Int { min, max, .. } => [min, max].map(OptionValue::Int).to_vec(),
            OptionKind::Float { min, max, .. } => [min, max].map(OptionValue::Float).to_vec(),
            OptionKind::Choice => (option.choices.iter())
                .map(|choice| OptionValue::Text(choice.id.to_owned()))
                .collect(),
        };
        if option.group.is_some() {
            for (setup, value) in shared.iter_mut().zip(values) {
                setup.options.insert(option.id.to_owned(), value);
            }
            continue;
        }
        let values = values.into_iter().filter(|value| *value != option.default);
        cases.extend(values.map(|value| WorldSetup {
            options: [(option.id.to_owned(), value)].into(),
            ..Default::default()
        }));
    }
    cases.extend(shared.map(|setup| setup.checked().unwrap()));
    let next = AtomicUsize::new(0);
    let slow = Mutex::new(vec![]);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while let Some(setup) = cases.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let begun = std::time::Instant::now();
                    let world = data.for_world(setup).unwrap();
                    assert!(world.world_setup() == setup);
                    plays(&world, 5);
                    let first = setup.options.iter().next().unwrap();
                    slow.lock().unwrap().push((begun.elapsed(), first));
                }
            });
        }
    });
    let mut slow = slow.into_inner().unwrap();
    slow.sort_by_key(|(time, _)| std::cmp::Reverse(*time));
    println!("{:?}", &slow[..5]);
}
