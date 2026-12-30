//! Open vessels (bucket, glass, pot, bowl) in a game that is no import.
use super::*;
use crate::{catalog::checkout::data, Action, Calendar, Cell, Map, Wave, WorldSnapshot};

const HERE: Point = Point { x: 2, y: 1 };
const EAST: Point = Point { x: 3, y: 1 };

fn room(east: &str) -> World<'static> {
    let data = data();
    let tile = |id| Cell {
        terrain: data.terrain(id).unwrap(),
        furniture: None,
    };
    let mut cells = vec![tile("t_floor"); 15];
    cells[8] = tile(east);
    World::new(Map::from_cells(data, 5, 3, cells), HERE).unwrap()
}

fn start(wave: Wave) -> World<'static> {
    start_beside(wave, "t_floor")
}

fn start_beside(wave: Wave, east: &str) -> World<'static> {
    let mut w = room(east);
    w.enable_wave(wave).unwrap();
    w.set_survivor(crate::Survivor::new(data())).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_needs().unwrap();
    let noon = Calendar::new(0, 12, 14).unwrap();
    w.enable_settlement(noon).unwrap();
    w.enable_environment(noon, 7).unwrap();
    w.enable_food_temperature().unwrap();
    w.enable_water_sources(7).unwrap();
    w
}

fn kind(id: &str) -> Item {
    data().item_kind(id).unwrap()
}

fn carry(w: &mut World<'_>, id: &str) -> u64 {
    w.give_starting_item(kind(id)).unwrap()
}

fn charges(w: &World<'_>, id: u64) -> u16 {
    w.contents(id).map_or(0, |s| s.charges)
}

/// A held vessel with this much clean water.
fn held(w: &mut World<'_>, id: &str, n: u16) -> u64 {
    let vessel = carry(w, id);
    w.wield_starting_item(vessel).unwrap();
    w.add_liquid(vessel, kind("water_clean"), n).unwrap();
    vessel
}

/// Loose water at the feet.
fn puddle(w: &World<'_>) -> u32 {
    loose(w, HERE)
}

fn loose(w: &World<'_>, at: Point) -> u32 {
    w.instances()
        .filter(|it| it.position == Some(at) && w.item_id(it.kind) == "water_clean")
        .map(|it| w.item_units(it.id))
        .sum()
}

/// Save, load and save again: both saves must be the same.
fn reload(w: &World<'_>, wave: Wave) -> World<'static> {
    let saved = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    let mut copy = start(wave);
    let parsed: WorldSnapshot = serde_json::from_slice(&saved).unwrap();
    copy.restore_snapshot(&parsed, |_| Ok(room("t_floor")))
        .unwrap();
    assert_eq!(
        saved,
        serde_json::to_vec(&copy.snapshot().unwrap()).unwrap()
    );
    copy
}

/// What: water goes into an open vessel in the hand or on the ground, and
/// not into one in the bag.
/// Why: BN `item::get_remaining_capacity_for_liquid`; CRT refused them all.
/// A game of 0.210.0 must refuse them still, or its record ends elsewhere.
/// How: pour one charge from a jug into four vessels in each place, then
/// load the save with the full vessel.
#[test]
fn an_open_vessel_is_filled_in_the_hand_or_on_the_ground() {
    let old = Wave::of_release("0.210.0").unwrap();
    for wave in [Wave::CURRENT, old] {
        for vessel in ["bucket", "glass", "pot", "ceramic_bowl"] {
            for place in ["hand", "ground", "bag"] {
                let mut w = start(wave);
                let jug = carry(&mut w, "jug_plastic");
                w.add_liquid(jug, kind("water_clean"), 4).unwrap();
                let to = match place {
                    "ground" => w.place_single_by_id(EAST, vessel).unwrap(),
                    _ => carry(&mut w, vessel),
                };
                if place == "hand" && wave == old && w.weapon_stats(kind(vessel)).is_none() {
                    // BN wields a bucket. This game never could.
                    continue;
                }
                if place == "hand" {
                    w.wield_starting_item(to).unwrap();
                }
                let said = w.apply(Action::Pour { from: jug, to });
                let want = match (wave == old, place) {
                    (true, _) => Outcome::IncompatibleLiquid,
                    (_, "bag") => Outcome::OpenVessel,
                    _ => Outcome::Poured(kind("water_clean")),
                };
                assert_eq!(said, want, "{vessel} {place}");
                let full = u16::from(want != Outcome::OpenVessel && wave != old);
                assert_eq!(charges(&w, to), full, "{vessel} {place}");
                let w = reload(&w, wave);
                assert_eq!(charges(&w, to), full, "{vessel} {place}");
            }
        }
    }
}

/// What: a full bucket keeps its water while it is held, dropped or stands on
/// the ground, and loses it at the feet when it goes into the bag.
/// Why: BN `Character::dispose_item` and `item::on_pickup`. In a new game no
/// open vessel could be full before, so these rules only held for imports.
/// How: fill a held bucket, drop it, load, and pick it up with the answer to
/// spill it. Then fill and stow another one.
#[test]
fn a_full_bucket_spills_when_it_goes_into_the_bag() {
    let filled = || {
        let mut w = start(Wave::CURRENT);
        let bucket = held(&mut w, "bucket", 3);
        (w, bucket)
    };
    let (mut w, bucket) = filled();
    assert!(w.held_open_drink().is_some() && w.stow_spills(bucket));
    w.apply(Action::Drop {
        id: bucket,
        count: 1,
        position: HERE,
    });
    assert_eq!((charges(&w, bucket), puddle(&w)), (3, 0));
    let mut w = reload(&w, Wave::CURRENT);
    // BN `pick_one_up` asks first: spill it, or take it into the hand.
    assert_eq!(w.pickup_problem(bucket), Some(crate::PickupProblem::Filled));
    let said = w.apply(Action::EquipPickup(bucket, crate::PickupGear::Spill));
    assert_eq!(said, Outcome::PickedUp(kind("bucket")));
    assert_eq!(w.instance(bucket).unwrap().position, None);
    assert_eq!((charges(&w, bucket), puddle(&w)), (0, 3));

    let (mut w, bucket) = filled();
    w.apply(Action::ToggleInstance(bucket));
    assert_eq!(w.weapon_instance(), None);
    assert_eq!((charges(&w, bucket), puddle(&w)), (0, 3));
    reload(&w, Wave::CURRENT);
}

/// What: water from a source, a purifier and a drink work with a bucket on
/// the ground.
/// Why: in BN these ask only where the bucket stands, not for a lid.
/// How: draw river water beside the survivor, clean it with tablets and
/// drink one charge. The bucket stays on the ground.
#[test]
fn a_bucket_on_the_ground_is_filled_cleaned_and_drunk_from() {
    let mut w = start(Wave::CURRENT);
    let river = Point { x: 1, y: 1 };
    let zone = w.active_zone().to_owned();
    w.place_test_terrain(&zone, river, "t_water_sh").unwrap();
    carry(&mut w, "pur_tablets");
    let bucket = w.place_single_by_id(EAST, "bucket").unwrap();
    let drawn = w.fill_from_source(river, bucket).unwrap();
    assert_eq!((drawn, charges(&w, bucket)), (20, 20));
    let plan = w.water_purification(bucket).expect("tablets");
    assert_eq!(w.purify_water(bucket).unwrap(), plan);
    let stack = w.contents(bucket).unwrap();
    assert_eq!((w.item_id(stack.kind), stack.charges), ("water_clean", 20));
    w.needs.as_mut().unwrap().thirst = 200;
    let said = w.apply(Action::Consume(bucket));
    assert_eq!(said, Outcome::Consumed(kind("water_clean")));
    assert_eq!(charges(&w, bucket), 19);
    assert_eq!(w.instance(bucket).unwrap().position, Some(EAST));
}

/// What: a glass that is held is drunk from, and stays in the hand.
/// Why: BN `Character::consume` takes the drink out of the vessel that holds
/// it, with a lid or without.
/// How: drink both charges of a full glass.
#[test]
fn a_held_glass_is_drunk_empty() {
    let mut w = start(Wave::CURRENT);
    let glass = held(&mut w, "glass", 1);
    w.needs.as_mut().unwrap().thirst = 200;
    let said = w.apply(Action::Consume(glass));
    assert_eq!(said, Outcome::Consumed(kind("water_clean")));
    assert_eq!((charges(&w, glass), w.weapon_instance()), (0, Some(glass)));
}

/// What: a full bucket on a floor that the survivor left is still full.
/// Why: a parked floor is saved in another place than the open one, and the
/// check of the save must know open vessels there too.
/// How: fill a bucket on the ground, leave for another floor, save and load,
/// and come back.
#[test]
fn a_full_bucket_waits_on_another_floor() {
    let mut w = start(Wave::CURRENT);
    let home = w.active_zone().to_owned();
    let bucket = w.place_single_by_id(EAST, "bucket").unwrap();
    w.add_liquid(bucket, kind("water_clean"), 5).unwrap();
    w.enter_zone("cellar", Some(room("t_floor"))).unwrap();
    let mut w = reload(&w, Wave::CURRENT);
    w.enter_zone(&home, None).unwrap();
    assert_eq!(charges(&w, bucket), 5);
    assert_eq!(w.instance(bucket).unwrap().position, Some(EAST));
}

/// What: a full bucket goes into no vehicle and no store.
/// Why: in BN `vehicle::add_item` the contents would run out in the cargo.
/// How: offer a full bucket and an empty one to the cargo.
#[test]
fn a_full_bucket_is_refused_as_cargo() {
    for n in [0, 3] {
        let mut w = start(Wave::CURRENT);
        let bucket = w.place_single_by_id(EAST, "bucket").unwrap();
        if n > 0 {
            w.add_liquid(bucket, kind("water_clean"), n).unwrap();
        }
        assert_eq!(w.store_cargo(bucket).is_err(), n > 0);
        assert_eq!(charges(&w, bucket), n);
    }
}

/// What: a thrown glass shatters where it lands, most of the time, and leaves
/// its water there.
/// Why: BN `ranged::throw_item` breaks glass when `rng( 0, 2000 - ml )` is
/// below 100 for each point of strength; CRT threw it like a stone.
/// How: throw a full glass in games with different rolls. Broken or not, the
/// water is on the square of the landing, in the glass or loose. A game of
/// 0.210.0 throws an empty glass and never breaks it.
#[test]
fn a_thrown_glass_shatters_and_spills() {
    let old = Wave::of_release("0.210.0").unwrap();
    let mut broken = 0;
    for seed in 0..24 {
        for wave in [Wave::CURRENT, old] {
            let mut w = start(wave);
            w.ranged_state().rolls = crate::random::Random(seed);
            let glass = carry(&mut w, "glass");
            w.wield_starting_item(glass).unwrap();
            if wave != old {
                w.add_liquid(glass, kind("water_clean"), 1).unwrap();
            }
            let target = Point { x: 4, y: 1 };
            let said = w.apply(Action::Throw { id: glass, target });
            assert_eq!(said, Outcome::Thrown);
            let at = w.ranged_report().unwrap().impact;
            let whole = w.instance(glass).is_some();
            let news = w.has_news(&crate::WorldNews::Broke {
                item: kind("glass"),
                burst: false,
            });
            assert_eq!(news, !whole);
            if wave == old {
                assert!(whole);
            } else if whole {
                assert_eq!(charges(&w, glass), 1);
            } else {
                broken += 1;
                assert_eq!(loose(&w, at), 1);
            }
            reload(&w, wave);
        }
    }
    // Strength 8 breaks a glass of 250 ml in 800 of 1751 throws.
    assert!((4..=20).contains(&broken), "{broken}");
}

/// What: a balloon bursts when it was thrown more than 75 percent full.
/// Why: the BN property `burst_when_filled`, which CRT did not read.
/// How: throw one balloon with a little water and one that is full.
#[test]
fn a_full_balloon_bursts() {
    let water = kind("water_clean");
    for full in [false, true] {
        let mut w = start(Wave::CURRENT);
        let balloon = carry(&mut w, "balloon");
        let room = w.remaining_charges(balloon, water);
        let n = if full { room } else { room / 2 };
        w.add_liquid(balloon, water, n).unwrap();
        w.apply(Action::Throw {
            id: balloon,
            target: EAST,
        });
        let at = w.ranged_report().unwrap().impact;
        assert_eq!(w.instance(balloon).is_none(), full);
        assert_eq!(loose(&w, at), if full { u32::from(n) } else { 0 });
        reload(&w, Wave::CURRENT);
    }
}

/// What: glass in the hand may break on a wall, spills at the feet and cuts.
/// Why: BN `handle_action.cpp` `smash`; CRT broke glass only on creatures.
/// How: hit a wall with a full glass in games with different rolls. A
/// game of 0.210.0 never breaks it.
#[test]
fn glass_breaks_on_a_wall() {
    let old = Wave::of_release("0.210.0").unwrap();
    let mut broken = 0;
    for seed in 0..24 {
        for wave in [Wave::CURRENT, old] {
            let mut w = start_beside(wave, "t_wall");
            w.seed_combat(seed);
            let glass = carry(&mut w, "glass");
            w.wield_starting_item(glass).unwrap();
            if wave == old {
                w.bash_at(EAST).unwrap();
                assert_eq!(w.weapon_instance(), Some(glass));
                continue;
            }
            w.add_liquid(glass, kind("water_clean"), 1).unwrap();
            w.bash_at(EAST).unwrap();
            if w.weapon_instance().is_some() {
                assert_eq!((charges(&w, glass), puddle(&w)), (1, 0));
                continue;
            }
            broken += 1;
            assert!(w.instance(glass).is_none());
            assert_eq!(puddle(&w), 1);
            assert!(w.last_weapon_wear().unwrap().destroyed);
        }
    }
    // `rng( 0, 1 + 3 ) < 1` for a glass of 250 ml.
    assert!((1..=12).contains(&broken), "{broken}");
}
