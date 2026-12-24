//! Martial techniques throw as BN's fling_creature: real style and technique
//! data, one row of floor, the survivor at x = 2 and the target east of them.
use crt_core::{
    Action::{self, Hurl, Step, Wait},
    AttackReport, Catalog,
    Direction::{East, North, NorthEast, West},
    MapSpec, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{collections::BTreeSet, path::Path, sync::OnceLock};

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}
fn data_dir(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../data")
        .join(name)
}

/// A catalog needs some terrain, item or monster beside its techniques.
fn techniques(mut rows: Vec<Value>) -> anyhow::Result<Catalog> {
    rows.push(json!({"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":"."}));
    Catalog::from_json(&serde_json::to_string(&rows)?)
}

fn catalog() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let terrain = |id: &str, cost: u8, symbol: &str, flags: &[&str]| {
            json!({"type":"terrain","id":id,"name":id,"move_cost":cost,"symbol":symbol,"flags":flags})
        };
        let mut wall = terrain("t_wall", 0, "#", &["WALL"]);
        wall["bash"] = json!({"str_min":40,"str_max":210,"ter_set":"t_floor","sound":"a","sound_fail":"b"});
        let mut pane = terrain("t_pane", 0, "|", &["TRANSPARENT"]);
        pane["bash"] = json!({"str_min":3,"str_max":6,"ter_set":"t_floor","sound":"a","sound_fail":"b"});
        // As a house window: a part of `bash`, and the rest from its parent.
        let window = json!({"type":"terrain","id":"t_curtained","copy-from":"t_pane","symbol":"\"",
            "bash":{"items":[]}});
        let monster = |id: &str, extra: Value| {
            let mut row = json!({"type":"MONSTER","id":id,"copy-from":"target"});
            row.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            row
        };
        let mut rows = vec![
            terrain("t_floor", 2, ".", &["FLAT", "TRANSPARENT"]),
            terrain("t_water", 4, "~", &["SWIMMABLE", "TRANSPARENT"]),
            terrain("t_shards", 2, "_", &["SHARP", "TRANSPARENT"]),
            wall,
            pane,
            window,
            json!({"type":"MONSTER","id":"target","hp":1500,"speed":0,"vision_day":10,"vision_night":10,
                "aggression":100,"morale":100,"melee_skill":0,"weight":"81500 g","flags":["SEES"]}),
            monster("frail", json!({"hp":4})),
            monster("mote", json!({"hp":1})),
            monster("bird", json!({"flags":["SEES","FLIES"]})),
            monster("post", json!({"flags":["SEES","IMMOBILE"]})),
            monster("armed", json!({"monster_weapon":"g_stick"})),
            json!({"type":"item_group","id":"g_stick","subtype":"collection","entries":[{"item":"stick"}]}),
            json!({"type":"GENERIC","id":"stick","weight":"100 g","volume":"100 ml"}),
        ];
        for file in ["martialarts.json", "martialarts_fictional.json", "techniques.json"] {
            let text = std::fs::read_to_string(data_dir("json").join(file)).unwrap();
            rows.extend(serde_json::from_str::<Vec<Value>>(&text).unwrap());
        }
        Catalog::from_json(&serde_json::to_string(&rows).unwrap()).unwrap()
    })
}

/// A new fight of a strong survivor. `wave` picks the rules of the campaign.
fn fight(row: &str, style: &str, seed: u64, wave: Option<Wave>) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({"rows":[row],"fill_ter":"t_floor",
        "terrain":{"#":"t_wall","|":"t_pane","%":"t_curtained","~":"t_water","_":"t_shards"}}))
    .unwrap();
    let data = catalog();
    let mut w = World::new(spec.build(data).unwrap(), p(2)).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.set_survivor(Survivor {
        strength: 20,
        dexterity: 20,
        melee: 10,
        ..Survivor::new(data)
    })
    .unwrap();
    w.enable_injuries().unwrap();
    w.seed_combat(seed);
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_weapon_attacks().unwrap();
    w.enable_settlement(Default::default()).unwrap();
    w.enable_martial_arts(5, &[style]).unwrap();
    w.enable_martial_techniques().unwrap();
    w.enable_martial_selection().unwrap();
    w.set_martial_style(Some(style)).unwrap();
    w
}

fn new(row: &str, style: &str, seed: u64) -> World<'static> {
    fight(row, style, seed, Some(Wave::CURRENT))
}

/// Attack east with `technique` for each seed where the blow lands and uses
/// it. The world before the attack comes along.
fn blows(
    row: &str,
    (style, technique): (&str, &str),
    seeds: u64,
    setup: impl Fn(&mut World<'static>),
) -> impl Iterator<Item = (World<'static>, World<'static>)> {
    let (row, style, technique) = (row.to_owned(), style.to_owned(), technique.to_owned());
    let found: Vec<_> = (0..seeds)
        .filter_map(|seed| {
            let mut w = new(&row, &style, seed);
            setup(&mut w);
            w.set_technique(Some(&technique)).unwrap();
            let before = w.clone();
            w.apply(Step(East));
            let used = w.combat_report()?.attacks.first()?.technique.clone();
            (used.as_deref() == Some(technique.as_str())).then_some((before, w))
        })
        .collect();
    assert!(!found.is_empty(), "{technique} never landed");
    found.into_iter()
}

const KICK: (&str, &str) = ("style_karate", "tec_karate_roundhouse");
const THROW: (&str, &str) = ("style_judo", "tec_judo_throw");

fn spawn(at: u16, id: &'static str) -> impl Fn(&mut World<'static>) {
    move |w| w.spawn_monster(p(at), id).unwrap()
}

/// The record of the flight: the only one with a path.
fn flight<'w>(w: &'w World<'_>) -> Option<&'w AttackReport> {
    let attacks = &w.combat_report()?.attacks;
    attacks.iter().find(|a| a.trajectory.is_some())
}
fn raw(record: &AttackReport) -> u32 {
    record.damage.iter().map(|row| u32::from(row.raw)).sum()
}
fn down(w: &World<'_>) -> u64 {
    w.monsters()[0].down_until()
}
fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn restore(w: &mut World<'static>, save: &Value) -> anyhow::Result<()> {
    w.restore_snapshot(&serde_json::from_value(save.clone())?, |_| unreachable!())
}

/// Acceptance: the throwing data of BN's techniques is read and its counts are
/// fixed. Load every technique of data/json and of the mods and count the
/// fields.
#[test]
fn the_catalog_reads_the_throwing_data_of_bn_and_the_mods() {
    fn rows(dir: &Path, out: &mut Vec<Value>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                rows(&path, out);
            } else if path.extension().is_some_and(|e| e == "json") {
                let text = std::fs::read_to_string(&path).unwrap();
                if let Ok(Value::Array(all)) = serde_json::from_str(&text) {
                    out.extend(all.into_iter().filter(|r| r["type"] == "technique"));
                }
            }
        }
    }
    let load = |dir: &str| {
        let mut all = Vec::new();
        rows(&data_dir(dir), &mut all);
        techniques(all).unwrap()
    };
    let count =
        |c: &Catalog, f: fn(&crt_core::Technique) -> bool| c.techniques().filter(|t| f(t)).count();
    let core = load("json");
    assert_eq!(count(&core, |t| t.knockback > 0), 32);
    assert_eq!(count(&core, |t| t.push.powerful), 10);
    assert_eq!(count(&core, |t| t.push.controlled), 9);
    assert_eq!(count(&core, |t| t.push.spread > 0), 5);
    assert_eq!(count(&core, |t| t.push.spread == 1), 4);
    let follow: BTreeSet<_> = core
        .techniques()
        .filter(|t| t.push.follow)
        .map(|t| t.id.as_str())
        .collect();
    assert_eq!(
        follow,
        BTreeSet::from([
            "tec_wingchun_hook_knockback",
            "tec_wingchun_punch_knockback"
        ])
    );
    let grab = core.technique("tec_pankration_grabthrow").unwrap();
    assert_eq!(
        (grab.knockback, grab.push.spread, grab.push.controlled),
        (2, 2, true)
    );
    let mods = load("mods");
    assert!(count(&mods, |t| t.knockback > 0) >= 11);
    assert_eq!(count(&mods, |t| t.push.powerful), 3);
    let kinetic = mods.technique("tec_weapon_kinetic_knockback").unwrap();
    assert_eq!((kinetic.knockback, kinetic.throw_range()), (3, 3));
}

/// A spread that BN could not have written is a load error; a whole float is
/// read, as BN's JSON has it.
#[test]
fn a_bad_throwing_number_is_a_load_error() {
    let load = |spread: Value| {
        techniques(vec![
            json!({"type":"technique","id":"t","knockback_dist":1,"knockback_spread":spread}),
        ])
    };
    for bad in [json!(-1), json!(0.5), json!(9), json!("1")] {
        assert!(load(bad.clone()).is_err(), "{bad}");
    }
    assert_eq!(
        load(json!(1.0))
            .unwrap()
            .technique("t")
            .unwrap()
            .push
            .spread,
        1
    );
}

/// Acceptance: a throw hurts on open ground too. A powerful kick has speed
/// 12.5: one square, then force 1 or 2 from the ground, raw 6 or 12, and the
/// fall of monster::impact.
#[test]
fn a_kick_on_open_ground_hurts_on_landing() {
    let mut seen = BTreeSet::new();
    for (_, w) in blows(".........", KICK, 96, spawn(3, "target")) {
        let record = flight(&w).unwrap();
        let trail = record.trajectory.as_ref().unwrap();
        assert_eq!((&trail.path[..], trail.landing), (&[p(4)][..], p(4)));
        assert_eq!(w.monsters()[0].position, p(4));
        seen.insert(raw(record));
        assert!([0, 100, 200, 300, 400].contains(&down(&w)));
        // The blow is still the first record.
        assert!(w.combat_report().unwrap().attacks[0].trajectory.is_none());
    }
    assert_eq!(seen, BTreeSet::from([6, 12]));
}

/// A wall takes the whole speed: one damage row from the wall, none from the
/// ground, and the target stays.
#[test]
fn a_wall_stops_the_throw_and_hurts_once() {
    for (_, w) in blows("....#....", KICK, 48, spawn(3, "target")) {
        let record = flight(&w).unwrap();
        assert_eq!(record.trajectory.as_ref().unwrap().landing, p(3));
        assert_eq!(record.damage.len(), 1);
        assert!([6, 12].contains(&raw(record)));
    }
}

/// A creature in the way takes the same blow, force 2 to 4 at speed 12.5.
/// Both lose it; the thrown one also loses the kick.
#[test]
fn a_creature_in_the_way_takes_the_same_blow() {
    let setup = |w: &mut World<'static>| {
        w.spawn_monster(p(3), "target").unwrap();
        w.spawn_monster(p(4), "target").unwrap();
    };
    let mut seen = BTreeSet::new();
    for (_, w) in blows(".........", KICK, 96, setup) {
        let attacks = &w.combat_report().unwrap().attacks;
        assert_eq!(attacks[1].trajectory.as_ref().unwrap().landing, p(3));
        assert_eq!(raw(&attacks[1]), raw(&attacks[2]));
        seen.insert(raw(&attacks[1]));
        assert_eq!(u32::from(1500 - w.monsters()[1].hp), raw(&attacks[2]));
        assert!(w.monsters()[0].hp < 1500 - raw(&attacks[1]) as u16);
    }
    assert_eq!(seen, BTreeSet::from([12, 18, 24]));
}

/// A creature that dies lets the flight go on with the rest of the speed. A
/// tiny force rounds to no damage and stops it instead.
#[test]
fn a_kill_in_the_way_lets_the_throw_go_on() {
    for (id, landing) in [("frail", 4), ("mote", 3)] {
        let setup = move |w: &mut World<'static>| {
            w.spawn_monster(p(3), "target").unwrap();
            w.spawn_monster(p(4), id).unwrap();
        };
        for (_, w) in blows(".........", KICK, 48, setup) {
            assert_eq!(w.monsters()[0].position, p(landing), "{id}");
            assert_eq!(w.monsters().len(), if id == "frail" { 1 } else { 2 });
            assert_eq!(w.kills(), u32::from(id == "frail"));
        }
    }
}

/// A weak pane (strength 6) always breaks under an 81.5 kg body, and the
/// flight goes on through it.
#[test]
fn a_thrown_body_breaks_a_weak_obstacle() {
    for (_, w) in blows("....|....", KICK, 48, spawn(3, "target")) {
        assert_eq!(w.monsters()[0].position, p(4));
        assert!([0, 6, 12].contains(&raw(flight(&w).unwrap())));
    }
}

/// What: a flung body also breaks a window whose data writes only a part of its
/// `bash` block, as the house windows of BN do. Why: BN takes the strength from
/// the parent, and a throw must see the same window as a blow. How: throw the
/// target at such a window; it flies through as through the plain pane.
#[test]
fn a_thrown_body_breaks_a_window_with_inherited_strength() {
    for (_, w) in blows("....%....", KICK, 48, spawn(3, "target")) {
        assert_eq!(w.monsters()[0].position, p(4));
        assert!([0, 6, 12].contains(&raw(flight(&w).unwrap())));
    }
}

/// The distance is 1 to knockback_dist, and a powerful throw adds no square
/// below distance 4: the landings of a powerful 3 are 4, 5 and 6.
#[test]
fn the_distance_of_a_throw_is_drawn() {
    let kick = ("style_scorpion", "tec_scorpion_brutal");
    let seen: BTreeSet<_> = blows(".........", kick, 1000, spawn(3, "target"))
        .map(|(_, w)| w.monsters()[0].position.x)
        .collect();
    assert_eq!(seen, BTreeSet::from([4, 5, 6]));
}

/// The throw comes before the blow. A target that the throw kills takes no
/// blow: the record keeps the technique with no damage.
#[test]
fn a_target_that_the_throw_kills_takes_no_blow() {
    for (_, w) in blows(".........", KICK, 48, spawn(3, "frail")) {
        let attacks = &w.combat_report().unwrap().attacks;
        assert!(w.monsters().is_empty() && w.kills() == 1);
        assert!(attacks[0].damage.is_empty());
        assert_eq!(
            flight(&w).unwrap().trajectory.as_ref().unwrap().landing,
            p(4)
        );
    }
}

/// Acceptance: a controlled technique knocks down for 3 seconds or more,
/// also when its own impact rolls less.
#[test]
fn a_controlled_throw_knocks_down_for_three_seconds() {
    let seen: BTreeSet<_> = blows(".........", THROW, 96, spawn(3, "target"))
        .map(|(_, w)| {
            assert_eq!(w.monsters()[0].position, p(4));
            down(&w)
        })
        .collect();
    assert_eq!(seen, BTreeSet::from([300, 400]));
    // At a wall the target does not move: only down_dur and the impact count.
    let stopped: BTreeSet<_> = blows("....#....", THROW, 96, spawn(3, "target"))
        .map(|(_, w)| down(&w))
        .collect();
    assert!(stopped.contains(&100), "{stopped:?}");
}

/// Acceptance: another technique knocks down for one second in 3 of 4 throws
/// without any impact. Water gives such a landing.
#[test]
fn a_throw_without_an_impact_knocks_down_three_times_in_four() {
    let push = ("style_taekwondo", "tec_taekwondo_push");
    let all: Vec<_> = blows("....~....", push, 900, spawn(3, "target"))
        .map(|(_, w)| {
            assert_eq!(raw(flight(&w).unwrap()), 0);
            down(&w)
        })
        .collect();
    assert!(all.len() >= 400, "{}", all.len());
    assert!(all.iter().all(|&n| n == 0 || n == 100));
    let share = all.iter().filter(|&&n| n == 100).count() * 100 / all.len();
    assert!((65..=85).contains(&share), "{share}");
}

/// Fliers are thrown but neither hurt by the ground nor knocked down;
/// IMMOBILE targets are not thrown at all.
#[test]
fn fliers_land_softly_and_fixed_targets_stay() {
    for (_, w) in blows(".........", KICK, 32, spawn(3, "bird")) {
        assert_eq!(w.monsters()[0].position, p(4));
        assert_eq!((raw(flight(&w).unwrap()), down(&w)), (0, 0));
    }
    for (_, w) in blows(".........", KICK, 32, spawn(3, "post")) {
        assert_eq!(w.monsters()[0].position, p(3));
        assert!(flight(&w).is_none());
    }
}

/// The back throw first turns the target to the other side, and the throw
/// starts there.
#[test]
fn a_back_throw_starts_behind_the_survivor() {
    let throw = ("style_judo", "tec_judo_backthrow");
    for (_, w) in blows(".........", throw, 600, spawn(3, "target")) {
        let trail = flight(&w).unwrap().trajectory.clone().unwrap();
        assert_eq!((trail.origin, trail.landing), (p(1), p(0)));
    }
}

/// A disarm comes after the throw: the weapon lies where the target landed.
#[test]
fn a_disarming_throw_drops_the_weapon_at_the_landing() {
    let throw = ("style_judo", "tec_judo_disarm");
    let mut dropped = 0;
    for (_, w) in blows(".........", throw, 200, spawn(3, "armed")) {
        assert!(w.items_at(p(3)).is_empty());
        if w.monsters()[0].disarmed() {
            assert_eq!(w.items_at(p(4)).len(), 1);
            dropped += 1;
        }
    }
    assert!(dropped > 0);
}

/// Wait once for Wing Chun's buff, then punch: the knockback_follow strike.
fn punch(row: &str, seed: u64, hp: &'static str) -> (World<'static>, u64) {
    let mut w = new(row, "style_wingchun", seed);
    w.spawn_monster(p(3), hp).unwrap();
    w.apply(Wait);
    w.set_technique(Some("tec_wingchun_punch_knockback"))
        .unwrap();
    let start = w.elapsed_moves();
    w.apply(Step(East));
    let spent = w.elapsed_moves() - start;
    (w, spent)
}
fn punched(w: &World<'_>) -> bool {
    w.combat_report().is_some_and(|log| {
        log.attacks[0].technique.as_deref() == Some("tec_wingchun_punch_knockback")
    })
}

/// Acceptance: knockback_follow steps into the square the target left, at no
/// extra time, also when the throw killed it, and not onto SHARP ground or
/// when the target did not leave.
#[test]
fn the_follow_punch_steps_after_the_target_only_when_safe() {
    let mut seen = 0;
    for seed in 0..48 {
        let (open, spent) = punch(".........", seed, "target");
        if !punched(&open) {
            continue;
        }
        let (sharp, sharp_spent) = punch("..._.....", seed, "target");
        let (wall, _) = punch("....#....", seed, "target");
        let (killed, _) = punch(".........", seed, "frail");
        assert_eq!((open.player(), open.monsters()[0].position), (p(3), p(4)));
        assert_eq!(spent, sharp_spent);
        assert_eq!((sharp.player(), sharp.monsters()[0].position), (p(2), p(4)));
        assert_eq!((wall.player(), wall.monsters()[0].position), (p(2), p(3)));
        assert_eq!((killed.player(), killed.monsters().len()), (p(3), 0));
        seen += 1;
    }
    assert!(seen > 0);
}

/// The player aims a controlled throw: Hurl takes the time of an attack, the
/// target flies the chosen way, and the same commands replay the same.
#[test]
fn hurl_throws_the_chosen_way() {
    let mut seen = 0;
    for seed in 0..48 {
        let mut w = new("..........", "style_judo", seed);
        w.spawn_monster(p(3), "target").unwrap();
        w.set_technique(Some("tec_judo_throw")).unwrap();
        assert!(w.can_aim_throw());
        let mut again = w.clone();
        let cost = u64::from(w.attack_cost());
        w.apply(Hurl {
            target: East,
            toward: East,
        });
        again.apply(Hurl {
            target: East,
            toward: East,
        });
        assert_eq!(save(&w), save(&again));
        assert!(w.elapsed_moves() <= cost.max(100));
        if flight(&w).is_some() {
            assert_eq!(w.monsters()[0].position, p(4));
            seen += 1;
        }
    }
    assert!(seen > 0);
}

/// Hurl is refused without time for: a throw toward the survivor, no monster,
/// no controlled technique and an earlier campaign.
#[test]
fn hurl_is_refused_where_nothing_can_be_aimed() {
    let east = |toward| Hurl {
        target: East,
        toward,
    };
    let mut judo = new(".........", "style_judo", 1);
    judo.set_technique(Some("tec_judo_throw")).unwrap();
    let refused = |w: &mut World<'static>, action: Action| {
        let before = save(w);
        w.apply(action);
        assert_eq!(save(w), before);
    };
    refused(&mut judo, east(East));
    judo.spawn_monster(p(3), "target").unwrap();
    refused(&mut judo, east(West));
    judo.set_technique(None).unwrap();
    refused(&mut judo, east(North));
    let mut karate = new(".........", "style_karate", 1);
    karate.spawn_monster(p(3), "target").unwrap();
    karate.set_technique(Some(KICK.1)).unwrap();
    assert!(!karate.can_aim_throw());
    refused(&mut karate, east(NorthEast));
    let mut old = fight(".........", "style_judo", 1, Wave::of_release("0.209.0"));
    old.spawn_monster(p(3), "target").unwrap();
    old.set_technique(Some("tec_judo_throw")).unwrap();
    assert!(!old.can_aim_throw());
    refused(&mut old, east(East));
}

/// Acceptance: a game saved right after a throw loads again and goes on the
/// same way; changed records are refused.
#[test]
fn a_saved_throw_loads_and_goes_on() {
    let setup = |w: &mut World<'static>| {
        w.spawn_monster(p(3), "target").unwrap();
    };
    for technique in [KICK, THROW] {
        let (before, mut w) = blows(".........", technique, 96, setup).next().unwrap();
        let saved = save(&w);
        let mut resumed = before.clone();
        restore(&mut resumed, &saved).unwrap();
        assert_eq!(save(&resumed), saved);
        for _ in 0..6 {
            assert_eq!(w.apply(Step(East)), resumed.apply(Step(East)));
            assert_eq!(save(&w), save(&resumed));
        }
    }
    let (before, w) = blows(".........", KICK, 96, setup).next().unwrap();
    let saved = save(&w);
    let edits: [fn(&mut Value); 4] = [
        |t| t["path"] = json!([{"x":6,"y":0}]),
        |t| t["landing"] = json!({"x":7,"y":0}),
        |t| t["path"] = json!([{"x":4,"y":0},{"x":5,"y":0},{"x":6,"y":0},{"x":7,"y":0},{"x":8,"y":0},{"x":7,"y":0}]),
        |t| t["origin"] = json!({"x":30,"y":0}),
    ];
    for edit in edits {
        let mut changed = saved.clone();
        edit(trajectory(&mut changed).unwrap());
        assert!(restore(&mut before.clone(), &changed).is_err());
    }
}

fn trajectory(value: &mut Value) -> Option<&mut Value> {
    match value {
        Value::Object(map) => {
            if map.get("trajectory").is_some_and(Value::is_object) {
                map.get_mut("trajectory")
            } else {
                map.values_mut().find_map(trajectory)
            }
        }
        Value::Array(all) => all.iter_mut().find_map(trajectory),
        _ => None,
    }
}

/// Acceptance: a campaign of an earlier release pushes as before, with no
/// record of a flight and no damage but the blow, and keeps its rule hash.
#[test]
fn an_earlier_campaign_pushes_as_before() {
    for wave in [None, Wave::of_release("0.209.0")] {
        let mut hits = 0;
        for seed in 0..48 {
            let mut w = fight(".........", "style_karate", seed, wave);
            w.spawn_monster(p(3), "target").unwrap();
            w.set_technique(Some(KICK.1)).unwrap();
            w.apply(Step(East));
            let attacks = &w.combat_report().unwrap().attacks;
            if attacks[0].technique.is_none() {
                continue;
            }
            assert_eq!(attacks.len(), 1);
            assert!(attacks[0].trajectory.is_none());
            assert_eq!((w.monsters()[0].position, down(&w)), (p(4), 0));
            assert_eq!(
                u32::from(1500 - w.monsters()[0].hp),
                attacks[0]
                    .damage
                    .iter()
                    .map(|r| u32::from(r.dealt))
                    .sum::<u32>()
            );
            hits += 1;
        }
        assert!(hits > 0);
    }
    let hash = |wave| save(&fight(".........", "style_karate", 1, wave))["arts"]["rules"].clone();
    assert_eq!(hash(None), hash(Wave::of_release("0.209.0")));
    assert_ne!(hash(None), hash(Some(Wave::CURRENT)));
}
