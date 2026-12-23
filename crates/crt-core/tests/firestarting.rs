//! Lighting fires as BN's `firestarter_actor` and ACT_START_FIRE do. The
//! times follow from the `moves` of each tool and the fuel on the square.
use crt_core::{
    character::CharacterProfile, Action, Calendar, Catalog, Direction, FieldKind::Fire, MapSpec,
    Point, Survivor, UseRule, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

/// The survivor stands west of [`HERE`].
const ME: Point = Point { x: 3, y: 4 };
const HERE: Point = Point { x: 4, y: 4 };
const ALL: u32 = u32::MAX;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let mut data = Catalog::load_for_mission(&root).unwrap();
        data.enable_implant_rules();
        data
    })
}

struct Site {
    /// The ground of every square. A rock floor has a roof, dirt has not.
    ground: &'static str,
    furniture: Option<&'static str>,
    hour: u8,
    wave: Option<Wave>,
    seed: u64,
    implants: Option<u64>,
    /// Walls on every side of [`HERE`] but the west one.
    pen: bool,
}

impl Default for Site {
    fn default() -> Self {
        Self {
            ground: "t_rock_floor",
            furniture: None,
            hour: 12,
            wave: Some(Wave::CURRENT),
            seed: 42,
            implants: None,
            pen: false,
        }
    }
}

fn build(site: &Site) -> World<'static> {
    let mut rows = vec![".........".to_owned(); 9];
    let mut furniture = json!({});
    if let Some(id) = site.furniture {
        rows[4] = "....f....".into();
        furniture = json!({ "f": id });
    }
    if site.pen {
        rows[3] = "...WWW...".into();
        rows[4] = ".....W...".into();
        rows[5] = "...WWW...".into();
    }
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": site.ground,
        "terrain": {".": site.ground, "f": site.ground, "W": "t_wall_wood"},
        "furniture": furniture,
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), ME).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    let mut profile = CharacterProfile::valley(w.survivor().unwrap(), 15);
    profile.skills.insert("survival".into(), 0);
    w.enable_training(&profile).unwrap();
    if let Some(wave) = site.wave {
        w.enable_wave(wave).unwrap();
    }
    let calendar = Calendar::new(0, site.hour, 14).unwrap();
    w.enable_settlement(calendar).unwrap();
    w.enable_environment(calendar, site.seed).unwrap();
    w.enable_senses(calendar).unwrap();
    if let Some(power) = site.implants {
        w.enable_surgery(&["bio_power_storage", "bio_lighter"], power, 20)
            .unwrap();
    }
    w
}

fn carry(w: &mut World<'_>, id: &str) -> u64 {
    let item = w.give_starting_item(data().item_kind(id).unwrap()).unwrap();
    // Some tools come empty; give them twenty charges.
    let _ = w.set_initial_charge(item, 20);
    item
}

fn lie(w: &mut World<'_>, p: Point, id: &str) {
    w.place_item_by_id(p, id, 1).unwrap();
}

fn held(w: &World<'_>, p: Point, id: &str) -> usize {
    w.instances()
        .filter(|it| it.position == Some(p) && w.item_id(it.kind) == id)
        .count()
}

fn fire(w: &World<'_>) -> (u8, i64) {
    let age = w.signed_field_age_at(HERE, Fire).unwrap_or(0);
    (w.field_at(HERE, Fire), age)
}

fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn refusal(w: &mut World<'_>) -> String {
    let before = saved(w);
    let error = w.light_by_job(HERE, ALL).unwrap_err().to_string();
    assert_eq!(saved(w), before);
    error
}

/// Light [`HERE`] with one tool and `fuel` there. Returns the world moves.
fn light(tool: &str, fuel: &str) -> (World<'static>, u64) {
    let mut w = build(&Site::default());
    carry(&mut w, tool);
    lie(&mut w, HERE, fuel);
    assert!(w.light_by_job(HERE, ALL).unwrap(), "{tool} {fuel}");
    let time = w.elapsed_moves();
    (w, time)
}

/// The action is data of 37 items of BN, inherited ones included. Count them
/// and check four rows of the data, one of them with the default slow time.
#[test]
fn every_firestarter_of_bn_has_its_numbers() {
    let rules: Vec<_> = data()
        .item_ids()
        .filter_map(|id| {
            let uses = &data().item_definition(id)?.uses;
            uses.values().find_map(|used| match used.rule {
                UseRule::Firestarter(rule) => {
                    Some((id, rule.moves, rule.moves_slow, rule.need_sunlight))
                }
                _ => None,
            })
        })
        .collect();
    assert_eq!(rules.len(), 37, "{rules:?}");
    for row in [
        ("glasses_reading", 1000, 25000, true),
        ("matches", 40, 1000, false),
        ("candle_lit", 100, 1000, false),
        ("torch_lit", 30, 300, false),
    ] {
        assert!(rules.contains(&row), "{row:?}");
    }
}

/// Every item with the action that is not a gun lights a square with a wooden
/// floor and tinder, also the ones without the flag FIRESTARTER. The fire has
/// BN's intensity one and an age of ten minutes, and the fuel stays.
#[test]
fn every_tool_lights_a_wooden_floor() {
    let ids: Vec<&str> = data()
        .item_ids()
        .filter(|id| {
            let def = data().item_definition(id).unwrap();
            let kind = data().item_kind(id).unwrap();
            data().gun_stats(kind).is_none()
                // The fake item of an implant cannot be carried.
                && !id.starts_with("bio_")
                && def.uses.values().any(|u| matches!(u.rule, UseRule::Firestarter(_)))
        })
        .collect();
    let mut failed = Vec::new();
    for &id in &ids {
        let mut w = build(&Site {
            ground: "t_floor",
            ..Site::default()
        });
        carry(&mut w, id);
        for size in ["light_battery_cell", "light_minus_battery_cell"] {
            carry(&mut w, size);
        }
        lie(&mut w, HERE, "straw_pile");
        match w.light_by_job(HERE, ALL) {
            Ok(true) if fire(&w) == (1, 600) && held(&w, HERE, "straw_pile") == 1 => {}
            other => failed.push(format!("{id}: {other:?} {:?}", fire(&w))),
        }
    }
    assert_eq!(failed, Vec::<String>::new());
}

/// BN `is_flammable`: furniture, a floor, a puddle of oil and a body
/// burn, with no firewood anywhere. Bare dirt, a steel brazier and nomex do
/// not. Oil gives a stronger fire that holds ten minutes of fuel a level.
#[test]
fn whatever_burns_can_be_lit() {
    let dirt = Site {
        ground: "t_dirt",
        ..Site::default()
    };
    let start = |site: &Site| {
        let mut w = build(site);
        carry(&mut w, "lighter");
        w
    };
    for site in [
        Site {
            furniture: Some("f_table"),
            ..dirt
        },
        Site {
            ground: "t_floor",
            ..Site::default()
        },
    ] {
        let mut w = start(&site);
        assert!(w.light_by_job(HERE, ALL).unwrap());
        assert_eq!((fire(&w), w.elapsed_moves()), ((1, 600), 500));
    }
    let mut w = start(&Site {
        ground: "t_dirt",
        ..Site::default()
    });
    assert_eq!(refusal(&mut w), "There's nothing to light there.");
    for id in ["brazier", "nomex_socks"] {
        lie(&mut w, HERE, id);
        assert_eq!(refusal(&mut w), "There's nothing to light there.", "{id}");
    }
    let oil = crt_core::FieldKind::Oil;
    for (level, expected) in [(1, (2, -600)), (2, (2, -1200)), (3, (3, -1800))] {
        let mut w = start(&Site {
            ground: "t_dirt",
            ..Site::default()
        });
        w.add_field(HERE, oil, level).unwrap();
        assert!(w.light_by_job(HERE, ALL).unwrap());
        assert_eq!((fire(&w), w.field_at(HERE, oil)), (expected, 0), "{level}");
    }
    let mut w = start(&Site {
        ground: "t_dirt",
        pen: true,
        ..Site::default()
    });
    w.enable_lifecycle(51).unwrap();
    w.seed_combat(4);
    w.enable_combat().unwrap();
    w.spawn_monster(HERE, "mon_squirrel").unwrap();
    for _ in 0..200 {
        if w.corpses().next().is_none() {
            w.apply(Action::Step(Direction::East));
        }
    }
    assert_eq!(w.corpses().next().map(|body| body.position), Some(HERE));
    assert!(w.items_at(HERE).is_empty());
    assert!(w.light_by_job(HERE, ALL).unwrap());
    assert_eq!(fire(&w), (1, 600));
}

/// A drill asks for tinder on the lit square. Tinder in the pockets or on
/// another square does not count.
#[test]
fn a_drill_needs_tinder_on_the_square() {
    for tool in ["fire_drill", "fire_drill_large", "flint_steel"] {
        let mut w = build(&Site::default());
        carry(&mut w, tool);
        lie(&mut w, HERE, "stick");
        carry(&mut w, "tinder");
        lie(&mut w, Point { x: 5, y: 4 }, "tinder");
        assert_eq!(refusal(&mut w), "This item requires tinder to light.");
        lie(&mut w, HERE, "tinder");
        assert!(w.light_by_job(HERE, ALL).unwrap(), "{tool}");
    }
}

/// BN lights at once below two turns and then asks for no tinder: the large
/// drill takes 173 moves on a large box at survival one, 200 at survival
/// zero. Only the second is checked for tinder.
#[test]
fn a_short_ignition_asks_for_no_tinder() {
    let mut w = build(&Site::default());
    carry(&mut w, "fire_drill_large");
    lie(&mut w, HERE, "box_large");
    assert_eq!(refusal(&mut w), "This item requires tinder to light.");
    w.practice("survival", 100_000, 1);
    assert_eq!(w.skill("survival"), 1);
    assert!(w.light_by_job(HERE, ALL).unwrap());
    // The box fed the new fire for one second: 600 + 1 - 10.
    assert_eq!((w.elapsed_moves(), fire(&w)), (173, (1, 591)));
}

/// The time depends on tool and fuel. A long ignition takes whole turns.
#[test]
fn the_time_is_that_of_bn() {
    assert_eq!(light("lighter", "stick").1, 500);
    assert_eq!(light("lighter", "novel_crime_murdergrape").1, 300);
    assert_eq!(light("lighter", "box_large").1, 50);
    assert_eq!(light("matches", "stick").1, 1000);
    assert_eq!(light("fire_drill", "tinder").1, 25000);
}

/// A long ignition practices survival by `gain`, which is three for a
/// lighter. A short one gives nothing. Compare with a copy that practices.
#[test]
fn only_a_long_ignition_gives_practice() {
    for (fuel, gain) in [("stick", 3), ("box_large", 0)] {
        let mut w = build(&Site::default());
        carry(&mut w, "lighter");
        lie(&mut w, HERE, fuel);
        let mut expected = w.clone();
        if gain > 0 {
            expected.practice("survival", gain, 5);
        }
        assert!(w.light_by_job(HERE, ALL).unwrap());
        assert_eq!(
            format!("{:?}", w.training().unwrap().skills),
            format!("{:?}", expected.training().unwrap().skills),
            "{fuel}"
        );
    }
}

/// Matches lose one of their charges when the fire burns, a torch none. A
/// flamethrower without its rounds is refused.
#[test]
fn a_tool_pays_when_the_fire_burns() {
    let mut w = build(&Site::default());
    let id = carry(&mut w, "matches");
    lie(&mut w, HERE, "stick");
    let full = w.tool_charges(id).unwrap();
    assert!(!w.light_by_job(HERE, 500).unwrap());
    assert_eq!(w.tool_charges(id), Some(full));
    assert!(w.continue_work(ALL).is_ok());
    assert_eq!(w.tool_charges(id), Some(full - 1));
    let mut w = build(&Site::default());
    carry(&mut w, "flamethrower");
    lie(&mut w, HERE, "stick");
    assert_eq!(refusal(&mut w), "This tool doesn't have enough charges.");
}

/// A game saved in the middle of a drill or a lens goes on to the same end.
/// The lens keeps BN's moves left: 4194 less three turns of 596.
#[test]
fn a_saved_ignition_ends_like_one_run() {
    for (tool, budget, total) in [("fire_drill", 1234, 25000), ("magnifying_glass", 300, 800)] {
        let make = || {
            let mut w = build(&sunny());
            carry(&mut w, tool);
            lie(&mut w, HERE, "tinder");
            w
        };
        let mut whole = make();
        assert!(whole.light_by_job(HERE, ALL).unwrap());
        assert_eq!(whole.elapsed_moves(), total, "{tool}");
        let mut half = make();
        assert!(!half.light_by_job(HERE, budget).unwrap());
        if tool == "magnifying_glass" {
            let notes = &half.current_work().unwrap().notes;
            assert_eq!(*notes, json!({"gain": 13, "left": 2403}));
        }
        let text = serde_json::to_string(&half.snapshot().unwrap()).unwrap();
        let mut resumed = make();
        resumed
            .restore_snapshot(&serde_json::from_str(&text).unwrap(), |_| unreachable!())
            .unwrap();
        resumed.continue_work(ALL).unwrap();
        assert_eq!(saved(&resumed), saved(&whole), "{tool}");
    }
}

/// A saved record that the job cannot write is refused on restore.
#[test]
fn a_broken_record_is_refused() {
    let make = || {
        let mut w = build(&sunny());
        carry(&mut w, "magnifying_glass");
        lie(&mut w, HERE, "stick");
        w
    };
    let mut w = make();
    assert!(!w.light_by_job(HERE, 300).unwrap());
    let good = saved(&w);
    let text = good.to_string();
    let notes = r#""notes":{"gain":13,"left":"#;
    assert!(text.contains(notes), "{text}");
    for bad in [
        r#""notes":{"gain":13,"left":-1,"old":"#,
        r#""notes":{"gain":0,"left":"#,
        r#""notes":{"gain":13,"more":1,"left":"#,
    ] {
        let snapshot = serde_json::from_str(&text.replace(notes, bad)).unwrap();
        assert!(make()
            .restore_snapshot(&snapshot, |_| unreachable!())
            .is_err());
    }
}

/// ACT_START_FIRE is `no_resume`: time that passes without it drops it, and
/// no charge is spent.
#[test]
fn a_left_ignition_starts_again() {
    let mut w = build(&Site::default());
    let id = carry(&mut w, "matches");
    lie(&mut w, HERE, "stick");
    let full = w.tool_charges(id);
    assert!(!w.light_by_job(HERE, 600).unwrap());
    w.advance_time(100).unwrap();
    assert!(w.current_work().is_none());
    assert_eq!((w.tool_charges(id), fire(&w).0), (full, 0));
    assert!(w.light_by_job(HERE, ALL).unwrap());
    assert_eq!(w.elapsed_moves(), 700 + 1000);
}

/// A site on a noon with a clear sky, which a lens needs.
fn sunny() -> Site {
    static SEED: OnceLock<u64> = OnceLock::new();
    let seed = *SEED.get_or_init(|| {
        (0..500)
            .find(|&seed| {
                let w = build(&Site {
                    seed,
                    ..Site::default()
                });
                w.weather().is_some_and(|w| w.id == "clear")
            })
            .expect("a clear noon")
    });
    Site {
        seed,
        ..Site::default()
    }
}

/// BN's `light_mod` asks for `is_sheltered`: a lens works under a roof and
/// not under the open sky, against its message. At night it never works.
#[test]
fn a_lens_works_only_under_a_roof_in_the_sun() {
    let refused = "You need direct sunlight to light a fire with this.";
    for site in [
        Site {
            ground: "t_dirt",
            ..sunny()
        },
        Site { hour: 0, ..sunny() },
    ] {
        let mut w = build(&site);
        carry(&mut w, "magnifying_glass");
        lie(&mut w, HERE, "stick");
        assert_eq!(refusal(&mut w), refused);
    }
    let mut w = build(&sunny());
    carry(&mut w, "magnifying_glass");
    lie(&mut w, HERE, "stick");
    let note = w.fire_advice(HERE).unwrap();
    assert!(note.is_none(), "{note:?}");
    assert!(w.light_by_job(HERE, ALL).unwrap());
    assert_eq!((w.elapsed_moves(), fire(&w)), (800, (1, 600)));
}

/// The finger lighter takes 1 kJ and 100 moves and lights whatever burns, at
/// age zero. A second use adds the life of a fire to the age.
#[test]
fn the_finger_lighter_lights_whatever_burns() {
    let site = |power| Site {
        ground: "t_floor",
        implants: Some(power),
        ..Site::default()
    };
    let mut w = build(&site(999));
    assert_eq!(refusal(&mut w), "Not enough bionic power.");
    let mut w = build(&site(2000));
    assert!(w.light_by_job(HERE, ALL).unwrap());
    assert_eq!((w.elapsed_moves(), w.bionic_power_j()), (100, 1000));
    assert_eq!(fire(&w), (1, 1));
    assert!(w.light_by_job(HERE, ALL).unwrap());
    assert_eq!(w.bionic_power_j(), 0);
    assert!(fire(&w).1 < -1700, "{:?}", fire(&w));
}

/// A game of an earlier wave has no job: `ignite_at` still consumes one
/// firewood, takes the 40 moves of the matches and lights a new fire.
#[test]
fn an_earlier_campaign_lights_as_before() {
    for wave in [None, Some(Wave::of_release("0.209.0").unwrap())] {
        let mut w = build(&Site {
            wave,
            ..Site::default()
        });
        carry(&mut w, "matches");
        lie(&mut w, HERE, "stick");
        assert!(!w.lights_by_job());
        assert!(w.light_by_job(HERE, ALL).is_err());
        w.ignite_at(HERE).unwrap();
        assert_eq!((held(&w, HERE, "stick"), w.elapsed_moves()), (0, 40));
        assert_eq!(fire(&w).0, 1);
        assert!(w.current_work().is_none());
    }
}

/// A weak fire that is ten minutes old takes fuel from a firewood zone while
/// the survivor waits, as BN `try_fuel_fire` does.
#[test]
fn a_wait_feeds_a_weak_fire_from_the_zone() {
    let source = Point { x: 2, y: 4 };
    let run = |zone: bool| {
        let mut w = build(&Site::default());
        lie(&mut w, source, "2x4");
        if zone {
            w.add_loot_zone("SOURCE_FIREWOOD", source, source).unwrap();
        }
        w.add_field(HERE, Fire, 1).unwrap();
        w.advance_wait(599 * 100).unwrap();
        assert_eq!(held(&w, HERE, "2x4"), 0);
        w.advance_wait(5 * 100).unwrap();
        (held(&w, HERE, "2x4"), held(&w, source, "2x4"))
    };
    assert_eq!(run(false), (0, 1));
    assert_eq!(run(true), (1, 0));
}

/// A drill on a square without tinder takes one from a firewood zone during
/// its first turn, and leaves the other fuel there.
#[test]
fn a_drill_takes_tinder_from_the_zone() {
    let source = Point { x: 2, y: 4 };
    let mut w = build(&Site::default());
    carry(&mut w, "fire_drill");
    lie(&mut w, HERE, "stick");
    lie(&mut w, source, "stick");
    lie(&mut w, source, "straw_pile");
    w.add_loot_zone("SOURCE_FIREWOOD", source, source).unwrap();
    assert!(w.light_by_job(HERE, ALL).unwrap());
    assert_eq!(held(&w, HERE, "straw_pile"), 1);
    assert_eq!(held(&w, source, "stick"), 1);
}

/// BN moves a fire of intensity one with pushed furniture and keeps its age.
/// A stronger fire stays, and an earlier campaign keeps both in place.
#[test]
fn pushed_furniture_takes_a_small_fire_along() {
    let to = Point { x: 4, y: 3 };
    for (wave, level, moved) in [
        (Some(Wave::CURRENT), 1, true),
        (Some(Wave::CURRENT), 2, false),
        (Some(Wave::of_release("0.209.0").unwrap()), 1, false),
    ] {
        let mut w = build(&Site {
            furniture: Some("f_chair"),
            wave,
            ..Site::default()
        });
        w.add_field(HERE, Fire, level).unwrap();
        w.move_furniture(HERE, to).unwrap();
        let there = (w.field_at(to, Fire) > 0, w.field_at(HERE, Fire) > 0);
        assert_eq!(there, (moved, !moved), "{wave:?} {level}");
    }
}
