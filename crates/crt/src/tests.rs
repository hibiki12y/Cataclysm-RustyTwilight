//! Exercise the same mission, controller and frame builder used by the interactive client.

mod accost;
mod buyback;
mod dialogue;
mod lift;
mod look;
mod refusals;
mod safe_mode;

use std::path::Path;
use std::sync::OnceLock;

use crt_core::{Catalog, Item, Survivor, ZombieKind};
use unicode_width::UnicodeWidthStr;

use crate::checkpoint;
use crate::controls::{Mode, Session};
use crate::mission::{Mission, Phase};
use crate::view::{Language, View};

pub(crate) fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        Catalog::load_for_mission(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .unwrap()
    })
}

fn valley(seed: u64) -> Session<'static> {
    Session::new(Mission::valley(catalog(), seed, None, None, Default::default()).unwrap())
}

fn survival(seed: u64) -> Session<'static> {
    Session::new(
        Mission::valley(
            catalog(),
            seed,
            Some(Survivor::new(catalog())),
            None,
            Default::default(),
        )
        .unwrap(),
    )
}

fn assert_fits(session: &Session, cols: u16, rows: u16) {
    for language in [Language::Ko, Language::En] {
        let view = View {
            language,
            color: false,
        };
        let frame = view.frame(session, cols, rows);
        assert!(frame.lines().count() <= usize::from(rows));
        for line in frame.lines() {
            assert!(
                line.width() <= usize::from(cols),
                "{line:?} was {} columns, limit {cols}",
                line.width()
            );
        }
        assert!(frame.contains('@'));
        assert!(!frame.contains('\x1b'));
    }
}

fn check_screen(run: &Session, labels: &[(&str, &str)]) {
    for (cols, rows) in [(56, 21), (80, 24)] {
        assert_fits(run, cols, rows);
        for language in [Language::Ko, Language::En] {
            let frame = View {
                language,
                color: false,
            }
            .frame(run, cols, rows);
            for &(ko, en) in labels {
                assert!(frame.contains(language.text(ko, en)), "{frame}");
            }
        }
    }
}

/// The longest seed, both languages, both map scales and navigation overlays must fit the terminal.
#[test]
fn viewport_fits_across_resizes() {
    let mut session = valley(u64::MAX);
    for keys in ["", "g", "m", "m", "r"] {
        session.replay(keys).unwrap();
        for (cols, rows) in [(56, 21), (75, 22), (76, 21), (80, 24), (110, 34)] {
            assert_fits(&session, cols, rows);
        }
        assert_eq!(session.mission.world.elapsed_moves(), 0);
    }
}

/// Opening the map pauses input. Guidance and a restart must leave the original route intact.
#[test]
fn overmap_and_guidance_do_not_change_the_mission() {
    let mut session = valley(42);
    let view = View {
        language: Language::Ko,
        color: false,
    };
    let initial = view.frame(&session, 80, 24);
    session.key('m').unwrap();
    let board = view.frame(&session, 80, 24);
    assert!(board.contains("지역 지도") && board.contains("B4") && board.contains("E2"));
    assert!(session.key('8').is_err());
    assert_eq!(session.mission.world.elapsed_moves(), 0);
    session.replay("mg").unwrap();
    let guided = view.frame(&session, 80, 24);
    assert!(guided.contains('•') && guided.contains("경로"));
    assert_eq!(session.mission.world.elapsed_moves(), 0);
    let keys = session.solution();
    let mut after_pickup = false;
    for key in keys.chars() {
        session.key(key).unwrap();
        if !after_pickup && session.mission.phase == Phase::ReachRelay {
            let frame = view.frame(&session, 56, 21);
            assert!(frame.contains("배터리를 챙겼습니다") && frame.contains("E2"));
            assert!(frame.contains('•'));
            after_pickup = true;
        }
    }
    assert!(after_pickup);
    assert_eq!(session.mission.phase, Phase::Transmitted);
    assert_fits(&session, 56, 21);
    session.replay("mr").unwrap();
    assert_eq!(session.mode, Mode::Move);
    assert!(!session.guide);
    assert_eq!(view.frame(&session, 80, 24), initial);
    assert_eq!(session.solution(), keys);
}

/// Probe a fixed seed range in release mode without paying for a thousand regions on every edit.
#[test]
#[ignore = "extended release check for 1024 generated regions"]
fn valley_seed_sweep() {
    for seed in 0..1024 {
        let mut session = valley(seed);
        let keys = session.solution();
        session.replay(&keys).unwrap();
        assert_eq!(session.mission.phase, Phase::Transmitted, "seed {seed}");
        assert_eq!(session.mission.world.player(), session.mission.relay);
        let moves = session.mission.world.elapsed_moves();
        assert_eq!(session.mission.limit, (moves * 7).div_ceil(500) * 100);
        assert!(session.mission.remaining() > 0);
    }
}

/// The opening places monsters on all six doorsteps and both bridge decks, never indoors.
#[test]
fn survival_guards_cover_buildings_and_bridges() {
    use crt_core::overmap::{Landscape, Overmap, Site};
    use std::collections::HashSet;

    for seed in [0, 1, 42, u64::MAX] {
        let game = survival(seed).mission;
        let region = &game.valley.as_ref().unwrap().region;
        let mut sectors = HashSet::new();
        let mut bridges = 0;
        let mut buildings = 0;
        for zombie in game.world.zombies() {
            let square = zombie.position;
            let sector = Overmap::sector_of(square);
            assert!(sectors.insert(sector));
            let cell = game.world.map().at(square).unwrap();
            match region.sector(sector).unwrap().landscape {
                Landscape::Building(site) => {
                    let expected = if site == Site::Tower {
                        ZombieKind::Tough
                    } else {
                        ZombieKind::Basic
                    };
                    assert_eq!(zombie.kind, expected);
                    assert_eq!(cell.terrain.id, "t_sidewalk");
                    assert_eq!(region.doorstep(sector), Some(square));
                    buildings += 1;
                }
                Landscape::Bridge => {
                    assert_eq!(zombie.kind, ZombieKind::Decayed);
                    assert_eq!(cell.terrain.id, "t_bridge");
                    assert_eq!(region.doorstep(sector), None);
                    bridges += 1;
                }
                other => panic!("unexpected guard in {other:?}"),
            }
            assert_ne!(square, game.battery);
            assert_ne!(square, game.relay);
            assert_ne!(square, game.world.player());
        }
        assert_eq!((buildings, bridges), (6, 2));
    }
}

/// A lethal response on the last step takes precedence over both transmission and expiry.
#[test]
fn death_precedes_transmission_and_timeout() {
    use crt_core::{Action, Direction, Point, World};
    let mut game = survival(42).mission;
    let mut stats = catalog().zombie().unwrap();
    stats.speed = 100;
    stats.melee_dice = 100;
    stats.melee_dice_sides = 1;
    game.world = World::new(game.world.map().clone(), Point { x: 101, y: 76 }).unwrap();
    game.battery = Point { x: 101, y: 77 };
    game.world
        .place_item(game.battery, Item::Battery, 1)
        .unwrap();
    game.apply(Action::Step(Direction::South));
    assert_eq!(game.phase, Phase::ReachRelay);
    game.world
        .spawn_zombie(Point { x: 101, y: 79 }, stats)
        .unwrap();
    game.relay = Point { x: 101, y: 78 };
    game.limit = 200;
    game.apply(Action::Step(Direction::South));
    assert_eq!(game.world.player(), game.relay);
    assert_eq!(game.world.hp(), 0);
    assert_eq!(game.world.count(Item::Battery), 1);
    assert_eq!(game.phase, Phase::Dead);
    assert_eq!(game.target(), None);
    game.apply(Action::Wait);
    assert_eq!(game.world.elapsed_moves(), 200);
}

/// Keep tiles and commands fixed. Placement order now assigns persistent instance ids,
/// so swapping two kinds changes which physical item an id identifies after reload.
#[test]
fn checkpoint_rules_cover_initial_ground_stacks() {
    let initial = Mission::new(catalog()).unwrap();
    let save = |point, stacks: &[(Item, u16)]| {
        let mut mission = initial.clone();
        for &(item, count) in stacks {
            mission.world.place_item(point, item, count).unwrap();
        }
        checkpoint::encode(catalog(), &Session::new(mission)).unwrap()
    };
    let spot = crt_core::Point { x: 5, y: 2 };
    let supplies = [(Item::Bandage, 3), (Item::Bat, 1)];
    let bytes = save(spot, &supplies);
    assert_eq!(bytes, save(spot, &supplies));
    assert_ne!(bytes, save(spot, &[(Item::Bat, 1), (Item::Bandage, 3)]));
    assert_ne!(bytes, save(spot, &[(Item::Bandage, 3), (Item::Bat, 2)]));
    assert_ne!(bytes, save(spot, &[(Item::Bandage, 3), (Item::Jacket, 1)]));
    assert_ne!(bytes, save(crt_core::Point { x: 6, y: 2 }, &supplies));
    assert!(matches!(
        checkpoint::decode(&bytes, catalog()),
        Err(error) if error.to_string().contains("save data mismatch")
    ));
}

/// A long series of failed attempts must retain the visible message without filling the save.
#[test]
fn checkpoints_preserve_free_actions_and_pending_doors() {
    let mut run = survival(42);
    run.replay("g sss").unwrap();
    run.replay(&"f".repeat(70_000)).unwrap();
    assert_eq!(run.mission.world.elapsed_moves(), 300);
    assert_eq!(run.commands(), "sssf");
    let view = View {
        language: Language::Ko,
        color: false,
    };
    for key in ['f', 'o'] {
        run.key(key).unwrap();
        let bytes = checkpoint::encode(catalog(), &run).unwrap();
        let restored = checkpoint::decode(&bytes, catalog()).unwrap();
        assert_eq!(view.frame(&run, 80, 24), view.frame(&restored, 80, 24));
        run = restored;
    }
    run.key('s').unwrap();
    assert_eq!(run.commands(), "sssos");
    run.replay("csgm").unwrap();
    let bytes = checkpoint::encode(catalog(), &run).unwrap();
    let mut restored = checkpoint::decode(&bytes, catalog()).unwrap();
    assert_eq!(restored.mode, Mode::Overmap);
    assert_eq!(restored.mission.last, run.mission.last);
    assert_eq!(
        restored.mission.world.zombies(),
        run.mission.world.zombies()
    );
    restored.replay("mr").unwrap();
    assert_eq!(restored.commands(), "");
    assert_eq!(restored.mission.world.count(Item::Bandage), 0);
    assert_eq!(
        view.frame(&restored, 80, 24),
        view.frame(&survival(42), 80, 24)
    );
}

/// A successful toggle has no time cost but changes future moves. Repeated toggles
/// and failed gear selections must not fill a save or discard the final pace.
#[test]
fn free_pace_changes_survive_compaction_and_reload() {
    use crt_core::Outcome;
    let mut run = survival(42);
    let reload = |s: &Session| {
        checkpoint::decode(&checkpoint::encode(catalog(), s).unwrap(), catalog()).unwrap()
    };
    let start = crate::report(&run.mission);
    run.replay(&"!e".repeat(70_000)).unwrap();
    assert_eq!(run.commands(), "!!e");
    assert_eq!(crate::report(&run.mission), start);
    run = reload(&run);
    run.replay("!").unwrap();
    assert_eq!(run.commands(), "!");
    assert_eq!(run.mission.last, Some((Outcome::Running, 0)));
    run = reload(&run);
    assert!(run.mission.world.is_running());
    assert_eq!(run.mission.last, Some((Outcome::Running, 0)));
    run.replay("a ! ! !").unwrap();
    assert_eq!(run.commands(), "!a!");
    assert_eq!(run.mission.last, Some((Outcome::Walking, 0)));
    run = reload(&run);
    run.replay("d").unwrap();
    assert_eq!(run.mission.world.elapsed_moves(), 150);
    assert!(!run.mission.world.is_running());
    run.replay("!r").unwrap();
    assert_eq!(run.commands(), "");
    assert_eq!(crate::report(&run.mission), start);
}

/// The pace key must never consume a pending direction or alter a paused mission.
#[test]
fn pace_key_is_only_active_in_survival_movement() {
    for mut session in [Session::new(Mission::new(catalog()).unwrap()), valley(42)] {
        assert!(session.key('!').is_err());
        assert!(crate::report(&session.mission).get("movement").is_none());
    }
    for key in ['i', 'm', 'o', 'c', '/'] {
        let mut session = survival(42);
        session.key('!').unwrap();
        session.key(key).unwrap();
        let mode = session.mode;
        assert!(session.key('!').is_err(), "{key}");
        assert_eq!(session.mode, mode);
        assert!(session.mission.world.is_running());
        assert_eq!(session.commands(), "!");
    }
    let mut session = survival(42);
    session.replay(&session.solution()).unwrap();
    let complete = crate::report(&session.mission);
    session.key('!').unwrap();
    assert_eq!(crate::report(&session.mission), complete);
}

/// Failed selections cost nothing. A carried item can be toggled from the paused inventory.
#[test]
fn shelter_gear_can_be_removed_re_equipped_and_reset() {
    use crt_core::Outcome;
    let mut run = survival(42);
    let initial = crate::report(&run.mission);
    for (key, item) in [
        ('E', Item::Bat),
        ('T', Item::Cudgel),
        ('Z', Item::Flail),
        ('V', Item::Jacket),
        ('X', Item::Kevlar),
    ] {
        let outcome = Outcome::MissingGear(item);
        run.key('i').unwrap();
        run.key(key).unwrap();
        assert_eq!(run.mode, Mode::Move);
        assert_eq!(run.mission.last, Some((outcome, 0)));
        assert_eq!(crate::report(&run.mission), initial);
        let bytes = checkpoint::encode(catalog(), &run).unwrap();
        run = checkpoint::decode(&bytes, catalog()).unwrap();
        assert_eq!(run.mission.last, Some((outcome, 0)));
    }
    run.replay("a iE dd iV a").unwrap();
    assert_eq!(run.commands(), "aeddva");
    assert_eq!(run.mission.world.elapsed_moves(), 600);
    for (keys, damage, protection) in [("ie", 40, 3), ("iv", 40, 0), ("v", 40, 3), ("e", 66, 3)] {
        run.replay(keys).unwrap();
        assert_eq!(run.mode, Mode::Move);
        let world = &run.mission.world;
        assert_eq!(
            (world.attack_damage(), world.protection()),
            (damage, protection)
        );
        assert_eq!((world.count(Item::Bat), world.count(Item::Jacket)), (1, 1));
        let bytes = checkpoint::encode(catalog(), &run).unwrap();
        let restored = checkpoint::decode(&bytes, catalog()).unwrap();
        assert_eq!(
            crate::report(&restored.mission),
            crate::report(&run.mission)
        );
        run = restored;
    }
    assert_eq!(run.mission.world.elapsed_moves(), 1000);
    run.key('r').unwrap();
    assert_eq!(crate::report(&run.mission), initial);
    run.replay("aeddva").unwrap();
    assert!(run.mission.world.bat_equipped() && run.mission.world.jacket_equipped());
}

/// Fixed and peaceful missions keep their original controls and inventory.
#[test]
fn gear_commands_require_survival() {
    for mut run in [Session::new(Mission::new(catalog()).unwrap()), valley(42)] {
        for key in ['e', 't', 'z', 'v', 'x', '/'] {
            assert!(run.key(key).is_err());
            run.key('i').unwrap();
            assert!(run.key(key).is_err());
            assert_eq!(run.mode, Mode::Inventory);
            run.key('i').unwrap();
        }
        assert_eq!(run.commands(), "");
        assert_eq!(run.mission.world.elapsed_moves(), 0);
        assert!(crate::report(&run.mission).get("equipment").is_none());
    }
}

/// Opening the overmap must pause combat even when the selected gear is in the bag.
#[test]
fn overmap_blocks_equipment_changes() {
    let mut run = survival(42);
    run.replay("aaa ddddd aa e v m").unwrap();
    let before = crate::report(&run.mission);
    for key in ['e', 't', 'z', 'v', 'x', '/'] {
        assert!(run.key(key).is_err());
        assert_eq!(run.mode, Mode::Overmap);
        assert_eq!(crate::report(&run.mission), before);
    }
}

/// Save while aiming behind a closed door, then open the door and attack without stepping out.
/// The failed swing can be reloaded but must disappear from the next committed action log.
#[test]
fn reload_preserves_pending_and_failed_reach_attacks() {
    use crt_core::Outcome;
    let reload = |session: &Session| {
        checkpoint::decode(&checkpoint::encode(catalog(), session).unwrap(), catalog()).unwrap()
    };
    let mut run = survival(42);
    run.replay("aaa iZ ddd sss").unwrap();
    let before = crate::report(&run.mission);
    run.key('/').unwrap();
    assert!(run.key('.').is_err());
    assert!(run.key('e').is_err());
    let mut run = reload(&run);
    assert_eq!(run.mode, Mode::Reach);
    // An empty replay (`crt --load <save> --replay ""`) validates a checkpoint
    // saved while waiting for a direction without failing or dropping the mode.
    run.replay("").unwrap();
    assert_eq!(run.mode, Mode::Reach);
    assert!(run.replay("/").is_err());
    assert_eq!(run.commands(), "aaazdddsss");
    assert_eq!(crate::report(&run.mission), before);
    run.key('S').unwrap();
    assert_eq!(run.mode, Mode::Move);
    assert_eq!(run.commands(), "aaazdddsss/s");
    let mut run = reload(&run);
    assert_eq!(run.mission.last, Some((Outcome::NoTarget, 0)));
    assert_eq!(crate::report(&run.mission), before);
    run.key('s').unwrap();
    assert_eq!(run.mission.last, Some((Outcome::Opened, 100)));
    run.replay("/2").unwrap();
    assert_eq!(run.commands(), "aaazdddssss/2");
    assert_eq!(run.mission.last, Some((Outcome::Hit, 99)));
    let mut restored = reload(&run);
    assert_eq!(
        restored.mission.world.zombies(),
        run.mission.world.zombies()
    );
    restored.replay("/s").unwrap();
    assert_eq!(restored.mission.last, Some((Outcome::Killed, 99)));
    assert_eq!(restored.mission.world.player(), run.mission.world.player());
    restored.replay("r").unwrap();
    assert_eq!(restored.mission.world.reach(), 1);
    assert_eq!(restored.mission.world.count(Item::Flail), 0);
}

/// Each valley has three cabins. The closest supply square has one seeded spare in survival,
/// and all other cabin squares keep just the original bandages.
#[test]
fn cabin_cache_follows_the_shelter_and_uses_all_gear_choices() {
    use crt_core::overmap::{Landscape, Site, REGION_SIZE};
    use crt_core::Point;

    assert!(valley(42).mission.valley.unwrap().cache.is_none());
    for (seed, gear) in [
        (0, Item::Bat),
        (1, Item::Jacket),
        (2, Item::Kevlar),
        (6, Item::Cudgel),
        (7, Item::Flail),
        (42, Item::Bat),
    ] {
        let game = survival(seed).mission;
        let valley = game.valley.as_ref().unwrap();
        let cache = valley.cache.unwrap();
        let start = game.world.player();
        let distance = |p: Point| start.x.abs_diff(p.x) + start.y.abs_diff(p.y);
        let mut cabins = 0;
        let mut stocked = 0;
        for y in 0..REGION_SIZE {
            for x in 0..REGION_SIZE {
                let sector = Point { x, y };
                if valley.region.sector(sector).unwrap().landscape
                    != Landscape::Building(Site::Cabin)
                {
                    continue;
                }
                cabins += 1;
                let pos = valley.region.supply_square(sector).unwrap();
                assert!(distance(cache) <= distance(pos));
                if pos == cache {
                    stocked += 1;
                    assert_eq!(game.world.items_at(pos), [(Item::Bandage, 3), (gear, 1)]);
                } else {
                    assert_eq!(game.world.items_at(pos), [(Item::Bandage, 3)]);
                }
            }
        }
        assert_eq!((cabins, stocked), (3, 1));
    }
}

/// Take the detour to C4 via ordinary keys. Saving before the final step and after collecting
/// the spare must preserve the map, pickup details and equipped unit across both reloads.
#[test]
fn cabin_loot_is_restored_on_reload_and_restart() {
    let mut run = survival(42);
    let pos = crt_core::Point { x: 53, y: 78 };
    let show = |s: &Session, language, cols, rows| {
        View {
            language,
            color: false,
        }
        .frame(s, cols, rows)
    };
    let reload = |s: &Session| {
        checkpoint::decode(&checkpoint::encode(catalog(), s).unwrap(), catalog()).unwrap()
    };
    run.key('m').unwrap();
    for (cols, rows) in [(56, 21), (80, 24)] {
        assert_fits(&run, cols, rows);
        assert!(show(&run, Language::Ko, cols, rows).contains("&  C4  보급품 (53, 78)"));
        assert!(show(&run, Language::En, cols, rows).contains("&  C4  Loot (53, 78)"));
    }
    run.replay(&format!(
        "m aeddva 222221 44444 1 {} 7 44444 7 88",
        "4".repeat(36)
    ))
    .unwrap();
    let pile = [(Item::Bandage, 3), (Item::Bat, 1)];
    assert_eq!(run.mission.world.items_at(pos), pile);
    let mut resumed = reload(&run);
    for s in [&mut run, &mut resumed] {
        s.key('8').unwrap();
        let world = &s.mission.world;
        assert_eq!(world.player(), pos);
        assert!(world.items_at(pos).is_empty());
        assert_eq!(world.last_pickups(), pile);
        assert_eq!((world.count(Item::Bandage), world.count(Item::Bat)), (6, 2));
        assert!(world.bat_equipped() && world.jacket_equipped());
        assert_eq!((world.attack_damage(), world.protection()), (66, 3));
        assert_eq!((world.hp(), world.elapsed_moves()), (90, 6570));
    }
    resumed = reload(&resumed);
    for (cols, rows) in [(56, 21), (80, 24)] {
        assert_fits(&resumed, cols, rows);
        for language in [Language::Ko, Language::En] {
            let frame = show(&resumed, language, cols, rows);
            assert_eq!(frame, show(&run, language, cols, rows));
            assert!(frame.contains(language.text("& 묶음", "& Pile")));
            assert!(frame
                .contains(language.text("! 붕대 × 3  / 방망이 × 1", "! Bandages × 3  / Bat × 1")));
            assert!(frame.contains(language.text("I 소지품", "I bag")));
        }
    }
    resumed.key('m').unwrap();
    assert!(!show(&resumed, Language::En, 80, 24).contains('&'));
    resumed.key('r').unwrap();
    assert_eq!(resumed.mission.world.items_at(pos), pile);
    assert!(resumed.mission.world.last_pickups().is_empty());
    assert_eq!(resumed.mission.world.count(Item::Bat), 0);
}

/// Pin a route with many incoming hits to catch changes in enemy timing and protection.
#[test]
fn survival_route_through_sustained_attacks() {
    let mut run = survival(2_608_802_322_797_945_366);
    run.replay(&run.solution()).unwrap();
    assert_eq!(run.mission.phase, Phase::Transmitted);
    assert_eq!(run.mission.world.hp(), 42);
    assert_eq!(run.mission.world.elapsed_moves(), 22_463);
}

/// The seed 42 walking solution also works when starting at a run. Save on each
/// side of the automatic slowdown and compare the rest of the fight and trip.
#[test]
fn running_to_the_relay_survives_a_mid_route_slowdown() {
    let mut run = survival(42);
    let keys = run.solution();
    let mut direct = survival(42);
    direct.replay(&format!("!{keys}")).unwrap();
    assert_eq!(direct.mission.phase, Phase::Transmitted);
    assert_eq!(direct.mission.world.elapsed_moves(), 13_680);
    assert_eq!(direct.mission.world.hp(), 65);
    assert_eq!(direct.mission.world.kills(), 1);
    let mut stopped = false;
    run.key('!').unwrap();
    for key in keys.chars() {
        let before = run.mission.world.is_running();
        run.key(key).unwrap();
        if run.mission.world.stopped_running() {
            assert!(before && !stopped);
            stopped = true;
            assert!(!run.mission.world.is_running());
        }
        if run.mission.world.stopped_running() || run.mission.world.elapsed_moves() == 50 {
            let bytes = checkpoint::encode(catalog(), &run).unwrap();
            let restored = checkpoint::decode(&bytes, catalog()).unwrap();
            assert_eq!(
                crate::report(&run.mission),
                crate::report(&restored.mission)
            );
            run = restored;
        }
    }
    assert!(stopped);
    assert_eq!(crate::report(&run.mission), crate::report(&direct.mission));
}

/// A reach key after death must leave the inventory accessible without
/// capturing input on the results screen, while keeping the overmap closed.
#[test]
fn reach_cannot_capture_input_on_the_results_screen() {
    let mut run = survival(42);
    run.replay(&format!("ssss{}", ".".repeat(40))).unwrap();
    assert_eq!(run.mission.phase, Phase::Dead);
    let commands = run.commands().to_owned();
    run.replay("/i").unwrap();
    assert_eq!(run.mode, Mode::Inventory);
    run.replay("i/").unwrap();
    assert_eq!(run.mode, Mode::Move);
    assert!(run.key('m').is_err());
    assert_eq!(run.mode, Mode::Move);
    assert_eq!(run.commands(), commands);
}

/// Interrupt every seed at a different point and compare the resumed run with uninterrupted play.
#[test]
#[ignore = "extended release check for 1024 survival missions"]
fn survival_seed_sweep() {
    for seed in 0..1024 {
        let mut run = survival(seed);
        // Each orientation must leave the five original items and the new pair within reach.
        let start = run.mission.world.player();
        run.replay("aaa z ddddd x aa").unwrap();
        let world = &run.mission.world;
        assert_eq!(world.player(), start, "seed {seed}");
        for item in Item::WEAPONS.into_iter().chain(Item::ARMORS) {
            assert_eq!(world.count(item), 1, "seed {seed}, {item:?}");
        }
        assert_eq!(world.weapon(), Some(Item::Flail), "seed {seed}");
        assert_eq!(world.armor(), Some(Item::Kevlar), "seed {seed}");
        assert_eq!(world.elapsed_moves(), 1200, "seed {seed}");
        let extra = run.mission.extra_item().unwrap();
        run.replay("w=").unwrap();
        let world = &run.mission.world;
        assert_eq!(world.count(extra), 2, "seed {seed}");
        assert_eq!(world.weapon(), Some(extra), "seed {seed}");
        assert_eq!(
            world
                .instances()
                .filter(|it| it.kind == extra && it.equipped)
                .count(),
            1,
            "seed {seed}"
        );
        run.key('r').unwrap();
        for kind in ZombieKind::ALL {
            assert!(
                run.mission.world.zombies().iter().any(|z| z.kind == kind),
                "seed {seed}"
            );
        }
        let keys = run.solution();
        let (before, after) = keys.split_at(seed as usize % keys.len());
        run.replay(before).unwrap();
        let bytes = checkpoint::encode(catalog(), &run).unwrap();
        let mut resumed = checkpoint::decode(&bytes, catalog()).unwrap();
        assert_eq!(
            run.mission.world.zombies(),
            resumed.mission.world.zombies(),
            "seed {seed}"
        );
        assert_eq!(
            crate::report(&run.mission),
            crate::report(&resumed.mission),
            "seed {seed}"
        );
        run.replay(after).unwrap();
        resumed.replay(after).unwrap();
        assert_eq!(
            crate::report(&run.mission),
            crate::report(&resumed.mission),
            "seed {seed}"
        );
        let game = run.mission;
        assert!(
            game.world.bat_equipped() && game.world.jacket_equipped(),
            "seed {seed}"
        );
        assert_eq!(game.world.count(Item::Battery), 0);
        let cache = game.valley.as_ref().unwrap().cache.unwrap();
        assert_eq!(game.world.items_at(cache).len(), 2, "seed {seed}");
        assert_eq!(game.phase, Phase::Transmitted, "seed {seed}");
        assert_eq!(game.world.player(), game.relay);
        assert!(game.world.hp() > 0);
        assert_eq!(game.world.kills() as usize + game.world.zombies().len(), 8);
        assert_eq!(
            game.limit,
            (game.world.elapsed_moves() * 7).div_ceil(500) * 100
        );
    }
}

/// New weapons share one shortcut. The map, inventory and save must agree on
/// which copy is equipped, even when the terminal has room for one row only.
#[test]
fn shelter_weapon_shortcut_and_inventory_fit_across_resizes() {
    let mut session = survival(42);
    let initial = crate::report(&session.mission);
    session.replay("=").unwrap();
    assert_eq!(crate::report(&session.mission), initial);
    for keys in ["w", "i", "=", "i", "=", "r"] {
        session.replay(keys).unwrap();
        for (cols, rows) in [(56, 21), (64, 22), (75, 23), (76, 24), (80, 25)] {
            assert_fits(&session, cols, rows);
            for language in [Language::Ko, Language::En] {
                let frame = View {
                    language,
                    color: false,
                }
                .frame(&session, cols, rows);
                assert!(
                    frame.contains(language.text("볼트 방망이", "bolted bat")),
                    "{frame}"
                );
                if session.mode == Mode::Inventory {
                    assert!(
                        frame.contains("× 2") && frame.contains("0.87") && frame.contains("-103")
                    );
                    assert!(frame.contains(language.text("Q 종료", "Q quit")));
                }
                if session.mission.world.weapon().is_some() {
                    assert!(frame.contains("73/0.87s"), "{frame}");
                    assert!(
                        frame.contains("✓=")
                            || frame.contains(language.text("1개 장착 중", "1 equipped"))
                    );
                }
            }
        }
    }
    assert_eq!(crate::report(&session.mission), initial);
}

/// A nonweapon remains ordinary loot. The control must be absent and a replay
/// cannot forge a wield action, even from the paused inventory.
#[test]
fn new_collectible_is_carried_without_a_weapon_action() {
    let mission = Mission::valley(
        catalog(),
        42,
        Some(Survivor::new(catalog())),
        Some("digital_urbex_map"),
        Default::default(),
    )
    .unwrap();
    let mut session = Session::new(mission);
    session.replay("wi").unwrap();
    let state = crate::report(&session.mission);
    assert_eq!(
        state["inventory"],
        serde_json::json!({"digital_urbex_map":2})
    );
    assert!(session.key('=').is_err());
    assert_eq!(crate::report(&session.mission), state);
    assert_eq!(session.mode, Mode::Inventory);
    for (cols, rows) in [(56, 21), (80, 24)] {
        assert_fits(&session, cols, rows);
        let frame = View {
            language: Language::En,
            color: false,
        }
        .frame(&session, cols, rows);
        assert!(frame.contains("× 2") && frame.contains("In bag"), "{frame}");
        assert!(!frame.contains("=  Wield"));
    }
    let bytes = checkpoint::encode(catalog(), &session).unwrap();
    let restored = checkpoint::decode(&bytes, catalog()).unwrap();
    assert_eq!(crate::report(&restored.mission), state);
}

mod batteries;
pub(crate) mod campaign;
mod combat_routes;
mod hand_armor;
mod injury_routes;
#[cfg(feature = "lua")]
mod lua_tables;
mod open_view;
mod pickup;
mod pouring;
mod random_npcs;
mod ranged_routes;
pub(crate) mod traps;
mod tunnels;
mod weapon_wear;
mod world_mods;

/// Replace the route's starting bat with the second of two numbered spares.
/// Replay every route with forced wear and restore right before the breaking
/// blow or after the first hit if the weapon never reaches its damage limit.
#[test]
#[ignore = "extended release check for 1024 worn-weapon missions"]
fn weapon_wear_seed_sweep() {
    let data = catalog();
    let mut destroyed = 0;
    let mut worn = 0;
    for seed in 0..1024 {
        let game = Mission::build_valley(
            data,
            seed,
            Some(Survivor::new(data)),
            Some("bat"),
            Default::default(),
            crate::mission::ShelterKit::Standard,
            crt_core::WeaponWear::Always,
        )
        .unwrap();
        let mut run = Session::new(game);
        let route = run.solution();
        let path = route.strip_prefix("4e66v4").unwrap();
        run.replay(",12.,13.;13e6v4").unwrap();
        assert_eq!(run.mission.world.weapon_instance(), Some(13), "seed {seed}");
        let mut hits = 0;
        let mut checkpoint_at = None;
        for (index, key) in path.char_indices() {
            run.key(key).unwrap();
            let world = &run.mission.world;
            if let Some(event) = world.last_weapon_wear() {
                hits += 1;
                assert_eq!((event.id, event.destroyed), (13, hits == 5), "seed {seed}");
                if hits < 5 {
                    assert_eq!(world.weapon_condition(13).unwrap().damage, hits);
                    if hits == 1 || hits == 4 {
                        checkpoint_at = Some((index + 1, checkpoint::encode(data, &run).unwrap()));
                    }
                } else {
                    assert!(world.instance(13).is_none());
                    assert_eq!(world.weapon_instance(), None);
                    destroyed += 1;
                }
            }
        }
        assert_eq!(run.mission.phase, Phase::Transmitted, "seed {seed}");
        assert_eq!(run.mission.world.weapon_condition(12).unwrap().damage, 0);
        if let Some((index, bytes)) = checkpoint_at {
            worn += 1;
            let mut resumed = checkpoint::decode(&bytes, data).unwrap();
            resumed.replay(&path[index..]).unwrap();
            assert_eq!(
                crate::report(&run.mission),
                crate::report(&resumed.mission),
                "seed {seed}"
            );
            resumed.replay("r").unwrap();
            assert_eq!(
                resumed.mission.world.weapon_condition(13).unwrap().damage,
                0
            );
            assert_eq!(resumed.mission.world.weapon_instance(), None);
            resumed.replay(&route).unwrap();
            assert_eq!(resumed.mission.phase, Phase::Transmitted, "seed {seed}");
        }
    }
    assert_eq!((worn, destroyed), (1022, 605));
}
