//! Kill the boomers of the BN catalog beside the survivor and compare the
//! burst with numbers measured in the original game.
use crt_core::{
    Action, BnSave, BodyPart, Calendar, Catalog,
    CombatCondition::{Blinded, Glowing},
    Direction, FieldKind, MapSpec, Outcome, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

const HERE: Point = Point { x: 5, y: 5 };
const SOURCE: Point = Point { x: 6, y: 5 };
/// The first three touch the boomer. The others are one step too far away.
const ZOMBIES: [Point; 5] = [
    Point { x: 7, y: 5 },
    Point { x: 6, y: 4 },
    Point { x: 7, y: 6 },
    Point { x: 8, y: 5 },
    Point { x: 6, y: 7 },
];
const DELAY: u64 = 250 * 100;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

#[derive(Clone, Copy)]
struct Scene {
    source: &'static str,
    wave: bool,
    /// The rules of 0.209.0, in which nobody pushes a monster into debt.
    pushless: bool,
    goggles: bool,
    zombies: bool,
    /// The kind of the creatures on the squares in `ZOMBIES`.
    neighbor: &'static str,
    ground: &'static str,
    implant: Option<&'static str>,
    /// Decides the splashes, the staggering and the broken cover.
    seed: u64,
    hour: u8,
    /// Deep water west of the survivor.
    pond: bool,
    /// Furniture north-east of the boomer.
    cover: Option<&'static str>,
}

const HUGE: Scene = Scene {
    source: "mon_boomer_huge",
    wave: true,
    pushless: false,
    goggles: false,
    zombies: true,
    neighbor: "mon_zombie",
    ground: "t_dirt",
    implant: None,
    seed: 5,
    hour: 12,
    pond: false,
    cover: None,
};
const BOOMER: Scene = Scene {
    source: "mon_boomer",
    ..HUGE
};

impl Scene {
    fn yard(self) -> World<'static> {
        let mut rows = vec!["...............".to_owned(); 15];
        if self.cover.is_some() {
            rows[4].replace_range(7..8, "c");
        }
        if self.pond {
            rows[5].replace_range(4..5, "~");
        }
        let mut spec = json!({
            "rows":rows,"fill_ter":self.ground,"terrain":{"~":"t_water_dp"}
        });
        if let Some(id) = self.cover {
            spec["furniture"] = json!({ "c": id });
        }
        let spec: MapSpec = serde_json::from_value(spec).unwrap();
        World::new(spec.build(data()).unwrap(), HERE).unwrap()
    }

    /// The source is on its last hit point, so any hit kills it. The
    /// goggles are already on, because dressing would take time.
    fn start(self) -> World<'static> {
        let mut w = self.fresh();
        let mut state = save(&w);
        let monsters = state.pointer_mut("/zones/0/monsters").unwrap();
        monsters[0]["hp"] = json!(1);
        if self.goggles {
            let goggles = &state["inventory"]["carried"][1]["object"]["id"];
            state["inventory"]["worn"] = json!([goggles]);
        }
        w.restore_snapshot(&serde_json::from_value(state).unwrap(), |_| Ok(self.yard()))
            .unwrap();
        w
    }

    fn fresh(self) -> World<'static> {
        let mut w = self.yard();
        if self.wave {
            let wave = if self.pushless {
                Wave::of_release("0.209.0").unwrap()
            } else {
                Wave::CURRENT
            };
            w.enable_wave(wave).unwrap();
        }
        w.set_survivor(Survivor {
            strength: 20,
            dexterity: 20,
            melee: 10,
            ..Survivor::new(data())
        })
        .unwrap();
        w.enable_injuries().unwrap();
        w.seed_combat(42);
        w.enable_combat().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        let noon = Calendar::new(0, self.hour, 30).unwrap();
        w.enable_senses(noon).unwrap();
        w.enable_environment(noon, 7).unwrap();
        w.enable_lifecycle(self.seed).unwrap();
        w.enable_death_effects().unwrap();
        w.enable_settlement(noon).unwrap();
        if self.pond {
            w.enable_mobility(10).unwrap();
        }
        if let Some(id) = self.implant {
            w.enable_bionics(&[id], 0).unwrap();
        }
        let [sword, _] = ["nodachi", "survivor_goggles"]
            .map(|id| w.give_starting_item(data().item_kind(id).unwrap()).unwrap());
        w.wield_starting_item(sword).unwrap();
        w.spawn_monster(SOURCE, self.source).unwrap();
        if self.zombies {
            for p in ZOMBIES {
                w.spawn_monster(p, self.neighbor).unwrap();
            }
        }
        w
    }

    /// Strike once. The time of the swing passes after the burst.
    fn burst(self) -> World<'static> {
        let mut w = self.start();
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Killed);
        w
    }

    fn resume(self, played: &World<'_>) -> World<'static> {
        let mut w = self.fresh();
        w.restore_snapshot(&serde_json::from_value(save(played)).unwrap(), |_| {
            Ok(self.yard())
        })
        .unwrap();
        assert_eq!(save(&w), save(played));
        w
    }
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn swing(w: &World<'_>, scene: Scene) -> u64 {
    w.elapsed_moves() - scene.start().elapsed_moves()
}

fn ring(p: Point) -> u16 {
    p.x.abs_diff(SOURCE.x).max(p.y.abs_diff(SOURCE.y))
}

/// Four measured deaths. A boomer blinds bare eyes for 24 seconds, a huge one
/// for 25 and adds goo for four minutes. Sealed goggles stop the blindness
/// only. Nobody loses health and nothing becomes radioactive. The bile fills
/// the first ring, and the rest of it stays in the second.
#[test]
fn bursts_match_the_measured_deaths() {
    for (scene, blind, glow, peak) in [
        (BOOMER, 24, 0, 1),
        (HUGE, 25, 240, 2),
        (
            Scene {
                goggles: true,
                ..BOOMER
            },
            0,
            0,
            1,
        ),
        (
            Scene {
                goggles: true,
                ..HUGE
            },
            0,
            240,
            2,
        ),
    ] {
        let w = scene.burst();
        let swing = swing(&w, scene);
        let left = |seconds: u64| (seconds * 100).checked_sub(swing);
        let conditions = w.combat_conditions();
        assert_eq!(conditions.get(&Blinded).copied(), left(blind));
        assert_eq!(conditions.get(&Glowing).copied(), left(glow));
        assert_eq!(
            conditions.len(),
            usize::from(blind > 0) + usize::from(glow > 0)
        );
        assert_eq!(w.hp(), scene.start().hp());
        assert_eq!(w.exposure().map_or(0, |e| e.radiation), 0);
        assert!(w.monsters().iter().all(|m| m.hp == 80));

        let state = save(&w);
        let speed = u64::from(
            data()
                .monster_definition("mon_zombie")
                .unwrap()
                .stats()
                .speed,
        );
        let monsters = state
            .pointer("/zones/0/monsters")
            .unwrap()
            .as_array()
            .unwrap();
        assert_eq!(monsters.len(), 5);
        for (i, m) in monsters.iter().enumerate() {
            let owed = m["timers"]
                .get("pet_push_debt")
                .map_or(0, |n| n.as_u64().unwrap());
            let expected = if i < 3 { DELAY - swing * speed } else { 0 };
            assert_eq!(owed, expected, "zombie {i}");
        }

        let mut outer = 0;
        for p in (0..15).flat_map(|y| (0..15).map(move |x| Point { x, y })) {
            let bile = w.field_at(p, FieldKind::Bile);
            match ring(p) {
                0 | 1 => assert_eq!(bile, peak, "{p:?}"),
                2 => {
                    assert!(bile <= peak, "{p:?}");
                    outer += bile;
                }
                _ => assert_eq!(bile, 0, "{p:?}"),
            }
        }
        assert!((1..=6 * peak).contains(&outer), "{outer}");
    }
}

/// Save while the survivor is blind and the zombies still stagger, then once
/// more while only the goo is left. Both copies must play on like the
/// uninterrupted game, and every effect must end on time.
#[test]
fn saving_inside_a_burst_changes_nothing() {
    let scene = Scene {
        zombies: false,
        ..HUGE
    };
    let mut w = scene.burst();
    let killed_at = w.elapsed_moves() - swing(&w, scene);
    let mut early = scene.resume(&w);
    assert!(!w.can_see(Point { x: 9, y: 5 }));
    w.advance_time((killed_at + 2_499 - w.elapsed_moves()) as u32)
        .unwrap();
    assert_eq!(w.combat_conditions()[&Blinded], 1);
    early
        .advance_time(w.elapsed_moves() as u32 - early.elapsed_moves() as u32)
        .unwrap();
    assert_eq!(save(&early), save(&w));
    w.advance_time(1).unwrap();
    assert!(!w.combat_conditions().contains_key(&Blinded));
    assert!(w.can_see(Point { x: 9, y: 5 }));
    let mut late = scene.resume(&w);
    for copy in [&mut w, &mut late] {
        copy.advance_time((24_000 - 2_500 - 1) as u32).unwrap();
        assert_eq!(copy.combat_conditions()[&Glowing], 1);
        copy.advance_time(1).unwrap();
        assert!(copy.combat_conditions().is_empty());
    }
    assert_eq!(save(&late), save(&w));

    let mut w = HUGE.burst();
    let mut copy = HUGE.resume(&w);
    for _ in 0..4 {
        w.advance_time(97).unwrap();
        copy.advance_time(97).unwrap();
        assert_eq!(save(&copy), save(&w));
    }
}

/// Goo is a weak light. At midnight it brightens the survivor's own square,
/// and the square is dark again when the goo is gone.
#[test]
fn goo_lights_a_dark_square() {
    let scene = Scene {
        zombies: false,
        goggles: true,
        hour: 0,
        ..HUGE
    };
    let dark = scene.start().light_at(HERE);
    let mut w = scene.burst();
    let glowing = w.light_at(HERE);
    assert!(glowing > dark, "{glowing} > {dark}");
    assert_eq!(scene.resume(&w).light_at(HERE), glowing);
    w.advance_time(24_000).unwrap();
    assert_eq!(w.light_at(HERE), dark);
}

/// A campaign from an earlier release has no wave. The same strike leaves the
/// old cloud and nothing else, and its save has no new names in it.
#[test]
fn earlier_campaigns_keep_the_quiet_death() {
    for (scene, range) in [(BOOMER, 14..=16), (HUGE, 28..=32)] {
        let scene = Scene {
            wave: false,
            cover: Some("f_chair"),
            ..scene
        };
        let mut w = scene.burst();
        assert!(w.combat_conditions().is_empty());
        let state = save(&w).to_string();
        assert!(!state.contains("pet_push_debt") && !state.contains("glowing"));
        let total: u16 = (0..15)
            .flat_map(|y| (0..15).map(move |x| Point { x, y }))
            .map(|p| u16::from(w.field_at(p, FieldKind::Bile)))
            .sum();
        assert!(range.contains(&total), "{total}");
        let mut copy = scene.resume(&w);
        w.advance_time(300).unwrap();
        copy.advance_time(300).unwrap();
        assert_eq!(save(&copy), save(&w));
    }
}

/// One neighbor in ten staggers to a free square beside it. The fourth and
/// fifth zombie never move, because the pressure does not reach them.
#[test]
fn one_neighbor_in_ten_staggers_aside() {
    let mut moved = 0;
    for seed in 0..100 {
        let w = Scene { seed, ..BOOMER }.burst();
        for (i, m) in w.monsters().iter().enumerate().take(3) {
            let step = m
                .position
                .x
                .abs_diff(ZOMBIES[i].x)
                .max(m.position.y.abs_diff(ZOMBIES[i].y));
            assert!(step <= 1 && m.position != HERE);
            moved += step;
        }
    }
    // Three hundred chances of one in ten.
    assert!((15..=45).contains(&moved), "{moved}");
}

/// The pressure breaks weak furniture in some deaths. The seed of the death
/// decides, so the survivor's own bashing rolls stay unchanged.
#[test]
fn pressure_breaks_weak_cover() {
    let at = Point { x: 7, y: 4 };
    let broken = |wave| {
        (0..40)
            .filter(|&seed| {
                let scene = Scene {
                    wave,
                    seed,
                    zombies: false,
                    cover: Some("f_chair"),
                    ..BOOMER
                };
                let before = save(&scene.start())["settlement"]["rolls"].clone();
                let w = scene.burst();
                assert_eq!(save(&w)["settlement"]["rolls"], before);
                w.map().at(at).unwrap().furniture.is_none()
            })
            .count()
    };
    assert_eq!(broken(false), 0);
    assert!((1..40).contains(&broken(true)));
}

/// The pressure also breaks weak bridges. The creatures on them must be able
/// to stay where they are, because a save with a drowned dog or with a dog
/// inside a tree cannot be loaded. The plank or shelter under such a creature
/// holds. A zombie does not breathe, so its bridge may break. The survivor
/// always keeps dry feet.
#[test]
fn nobody_loses_the_ground_below() {
    for (ground, rest) in [
        ("t_pontoon_dp", "t_water_dp"),
        ("t_riverbridge_dp", "t_water_dp"),
        ("t_leanto", "t_tree_pine"),
    ] {
        for (neighbor, sinks) in [
            ("mon_dog", false),
            ("mon_cow", false),
            ("mon_zombie", rest == "t_water_dp"),
        ] {
            let (mut empty, mut taken) = (0, 0);
            for seed in 0..60 {
                let scene = Scene {
                    neighbor,
                    ground,
                    seed,
                    ..BOOMER
                };
                let w = scene.burst();
                for p in (4..7).flat_map(|y| (5..8).map(move |x| Point { x, y })) {
                    if w.map().at(p).unwrap().terrain.id != rest {
                        continue;
                    }
                    assert_ne!(p, w.player(), "{ground} {neighbor} {seed}");
                    if w.monsters().iter().any(|m| m.position == p) {
                        taken += 1;
                    } else {
                        empty += 1;
                    }
                }
                scene.resume(&w);
            }
            assert!(empty > 0, "{ground} {neighbor}");
            assert_eq!(taken > 0, sinks, "{ground} {neighbor}");
        }
    }
}

/// Protective lenses roll seven dice against the bile. The two dice of a
/// boomer cannot beat them, and the five dice of a huge one seldom do. Bare
/// eyes always lose. The lenses do not keep the goo off the rest of the body.
#[test]
fn implanted_lenses_keep_the_eyes_clean() {
    let hits = |base: Scene, implant, effect| {
        (0..40)
            .filter(|&seed| {
                let scene = Scene {
                    implant,
                    seed,
                    zombies: false,
                    ..base
                };
                let w = scene.burst();
                scene.resume(&w);
                w.combat_conditions().contains_key(&effect)
            })
            .count()
    };
    let lenses = Some("bio_armor_eyes");
    assert_eq!(hits(BOOMER, None, Blinded), 40);
    assert_eq!(hits(BOOMER, lenses, Blinded), 0);
    assert!(hits(HUGE, lenses, Blinded) < 15);
    assert_eq!(hits(HUGE, lenses, Glowing), 40);
}

/// A save cannot stretch the effects or the delay beyond what a burst gives,
/// and a world without the rules refuses the goo.
#[test]
fn impossible_effects_are_refused() {
    // A move debt of pushes has no bound, so the delay of a burst can be told
    // from a forged one only in a game whose monsters do not push.
    let huge = Scene {
        pushless: true,
        ..HUGE
    };
    let w = huge.burst();
    let state = save(&w);
    let refused = |scene: Scene, state: Value| {
        let mut target = scene.fresh();
        let before = save(&target);
        let state = serde_json::from_value(state).unwrap();
        assert!(target
            .restore_snapshot(&state, |_| Ok(scene.yard()))
            .is_err());
        assert_eq!(save(&target), before);
    };
    let effects = "/tactics/effects/conditions";
    for (path, value) in [
        ("blinded", w.elapsed_moves() + 2_501),
        ("glowing", w.elapsed_moves() + 24_001),
    ] {
        let mut wrong = state.clone();
        *wrong.pointer_mut(&format!("{effects}/{path}")).unwrap() = json!(value);
        refused(huge, wrong);
    }
    // One dead boomer explains one delay, and before the death there is none.
    let timers = state["zones"][0]["monsters"][1]["timers"].clone();
    for (mut wrong, debt) in [(state, 2 * DELAY), (save(&huge.start()), 1)] {
        let zombie = &mut wrong["zones"][0]["monsters"][1];
        zombie["credit"] = json!(0);
        zombie["timers"] = timers.clone();
        zombie["timers"]["pet_push_debt"] = json!(debt);
        refused(huge, wrong);
    }
    // A dead zombie explains none, although it is a recorded death.
    let zombie = Scene {
        source: "mon_zombie",
        ..huge
    };
    let mut wrong = save(&zombie.burst());
    let neighbor = &mut wrong["zones"][0]["monsters"][1];
    neighbor["credit"] = json!(0);
    neighbor["timers"] = timers;
    neighbor["timers"]["pet_push_debt"] = json!(1);
    refused(zombie, wrong);
    let old = Scene {
        wave: false,
        ..huge
    };
    let mut wrong = save(&old.burst());
    wrong.pointer_mut(effects).unwrap()["glowing"] = json!(w.elapsed_moves() + 1);
    refused(old, wrong);
}

/// Deep water washes the goo off, but it does not open blinded eyes.
#[test]
fn swimming_washes_the_goo_off() {
    let scene = Scene {
        zombies: false,
        pond: true,
        ..HUGE
    };
    let mut w = scene.burst();
    assert!(w.combat_conditions().contains_key(&Glowing));
    assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
    assert!(w.swimming());
    let left: Vec<_> = w.combat_conditions().into_keys().collect();
    assert_eq!(left, [Blinded]);
    scene.resume(&w);
}

/// A BN save made right after a burst keeps both effects at full length.
/// Longer times are cut to what a burst can give, and the import says so. An
/// import that an earlier release wrote refuses the new effect.
#[test]
fn a_bn_save_brings_both_effects() {
    let world = |save: &BnSave| {
        let rows = json!({"rows":["...."],"fill_ter":"t_floor"});
        let spec: MapSpec = serde_json::from_value(rows).unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
        w.import_bn_save(save).unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        w
    };
    for extra in [0, 1] {
        let mut raw = json!({
            "turn":90062,"player":{
                "name":"CRT Import","abs_pos":[-300,60,0],
                "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"base_age":25,
                "profession":"graffiti_crew","scenario":"evacuee",
                "thirst":30,"fatigue":90,"stamina":7654,"stored_calories":17500,
                "skills":{"melee":{"level":3}},
                "worn":[{"typeid":"jacket_leather"}],"inv":[],
                "effects":{
                    "boomered":{"2":{"eff_type":"boomered","duration":25 + extra,"bp":"eyes",
                        "intensity":1,"start_turn":0}},
                    "glowing":{"4":{"eff_type":"glowing","duration":240 + extra,"bp":"arm_l",
                        "intensity":1,"start_turn":0}}
                }
            }
        });
        for part in BodyPart::MAIN {
            raw["player"]["body"][part.id()] = json!({"hp_cur":84,"hp_max":84});
        }
        let save = BnSave::parse(&format!("# version 30\n{raw}"), data()).unwrap();
        assert_eq!(
            save.warnings()
                .contains("Some combat effects were shortened to their CRT limits."),
            extra > 0
        );
        assert!(!save
            .warnings()
            .contains("Unsupported temporary effects were omitted."));
        let mut w = world(&save);
        save.apply_combat_conditions(&mut w).unwrap();
        assert_eq!(w.combat_conditions()[&Blinded], 2_500);
        assert_eq!(w.combat_conditions()[&Glowing], 24_000);
        let mut copy = world(&save);
        w.advance_time(1_000).unwrap();
        copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(self::save(&copy), self::save(&w));
        assert_eq!(copy.combat_conditions()[&Blinded], 1_500);

        let mut old = serde_json::to_value(&save).unwrap();
        old.as_object_mut().unwrap().remove("wave").unwrap();
        let old: BnSave = serde_json::from_value(old).unwrap();
        assert!(old.apply_combat_conditions(&mut world(&old)).is_err());
    }
}

/// Releases before wave 1 ignored `env_protec`. A mod with an entry that BN
/// cannot read must still load, and its good entries still protect.
#[test]
fn an_implant_with_a_bad_seal_still_loads() {
    for (seals, read) in [
        (
            json!([["eyes", -1], ["head", 7], "torso"]),
            vec![("head", 7)],
        ),
        (json!({"eyes": 7}), vec![]),
    ] {
        let rows = json!([
            {"type":"terrain","id":"t_dirt","name":"dirt","symbol":".","move_cost":2},
            {"type":"bionic","id":"lenses","env_protec":seals}
        ]);
        let data = Catalog::from_json(&rows.to_string()).unwrap();
        let found = &data.bionic("lenses").unwrap().env_protec;
        let found: Vec<_> = found.iter().map(|(part, n)| (part.as_str(), *n)).collect();
        assert_eq!(found, read, "{seals}");
    }
}

/// A save belongs to the rules that it was played with. Bile must beat the
/// environmental protection of an implant and of a garment, so a game that
/// changes either number may not load such a save. Releases up to 0.207 had
/// no bile, and what they saved has to load whatever an implant seals.
#[test]
fn a_save_binds_what_keeps_the_bile_out() {
    let catalog = |lenses: u8, goggles: u8| {
        let mut rows = vec![
            json!({"type":"terrain","id":"t_dirt","name":"dirt","symbol":".","move_cost":2}),
            json!({"type":"bionic","id":"lenses","occupied_bodyparts":[["eyes",1]],"bash_protec":[["eyes",1]],
                "env_protec":[["eyes",lenses]]}),
            json!({"type":"ARMOR","id":"goggles","name":"goggles","weight":"100 g","volume":"100 ml",
                "covers":["eyes"],"coverage":100,"material_thickness":1,
                "environmental_protection":goggles}),
        ];
        rows.extend(BodyPart::ALL.map(|part| {
            json!({"type":"body_part","id":part.id(),"hit_size_relative":[1,1,1],"bionic_slots":10})
        }));
        Catalog::from_json(&Value::Array(rows).to_string()).unwrap()
    };
    fn game<'a>(data: &'a Catalog, release: &str) -> World<'a> {
        let spec = json!({"rows":["....."],"fill_ter":"t_dirt"});
        let spec: MapSpec = serde_json::from_value(spec).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(Wave::of_release(release).unwrap()).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        w.enable_bionics(&["lenses"], 0).unwrap();
        w.enable_lifecycle(5).unwrap();
        w.enable_death_effects().unwrap();
        w
    }
    let played = catalog(7, 5);
    for (release, lenses, goggles, loads) in [
        ("0.208.0", 7, 5, true),
        ("0.208.0", 8, 5, false),
        ("0.208.0", 7, 6, false),
        ("0.207.0", 7, 5, true),
        ("0.207.0", 8, 5, true),
    ] {
        let state = game(&played, release).snapshot().unwrap();
        let changed = catalog(lenses, goggles);
        let loaded = game(&changed, release).restore_snapshot(&state, |_| unreachable!());
        assert_eq!(
            loaded.is_ok(),
            loads,
            "{release} {lenses} {goggles}: {loaded:?}"
        );
    }
}
