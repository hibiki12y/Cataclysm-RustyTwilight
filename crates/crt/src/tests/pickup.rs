//! Selection and navigation through the real controller and rendered terminal.

use super::*;
use crate::controls::Sort;
use crate::mission::PickupMode;
use crt_core::{Direction, Outcome};

fn manual_valley(seed: u64, survival: bool) -> Session<'static> {
    Session::new(
        Mission::valley(
            catalog(),
            seed,
            survival.then(|| Survivor::new(catalog())),
            None,
            PickupMode::Manual,
        )
        .unwrap(),
    )
}

/// Run both seeded modes without automatic collection. Interrupt even inside
/// an item number, then finish the generated route from the restored input state.
#[test]
#[ignore = "extended release check for 1024 manual survival and peaceful missions"]
fn manual_pickup_seed_sweep() {
    for seed in 0..1024 {
        for survival in [false, true] {
            let mut run = manual_valley(seed, survival);
            let keys = run.solution();
            let split = if seed % 2 == 0 {
                keys.find(",1.").unwrap() + 2
            } else {
                seed as usize % keys.len()
            };
            let (start, end) = keys.split_at(split);
            run.replay(start).unwrap();
            let saved = checkpoint::encode(catalog(), &run).unwrap();
            let mut resumed = checkpoint::decode(&saved, catalog()).unwrap();
            resumed.replay(end).unwrap();
            run.replay(end).unwrap();
            assert_eq!(
                crate::report(&run.mission),
                crate::report(&resumed.mission),
                "seed {seed}"
            );
            let game = resumed.mission;
            assert_eq!(game.phase, Phase::Transmitted, "seed {seed}");
            assert_eq!(game.world.player(), game.relay);
            assert_eq!(game.world.count(Item::Battery), 0);
            assert_eq!(game.world.count(Item::Bandage), 0);
            assert_eq!(game.world.bat_equipped(), survival);
            assert_eq!(game.world.jacket_equipped(), survival);
            assert_eq!(
                game.limit,
                (game.world.elapsed_moves() * 7).div_ceil(500) * 100
            );
        }
    }
}

fn reload(session: &Session) -> Session<'static> {
    let bytes = checkpoint::encode(catalog(), session).unwrap();
    checkpoint::decode(&bytes, catalog()).unwrap()
}

/// Advance from the depot before dropping the battery. Both maps and the
/// guide must follow it until recovery, including after a save and reload.
#[test]
fn dropped_battery_becomes_the_actual_target() {
    let mut run = manual_valley(42, false);
    let solution = run.solution();
    let (outbound, return_leg) = solution.split_once(",1.").unwrap();
    let (first, rest) = return_leg.split_at(22);
    run.replay(&format!("{outbound},1.{first}")).unwrap();
    let original = run.mission.battery;
    let here = run.mission.world.player();
    let east = here.neighbor(Direction::East).unwrap();
    let before = run.mission.world.elapsed_moves();
    assert_eq!(run.mission.target(), Some(run.mission.relay));
    run.replay(";1d6g").unwrap();
    assert_eq!(
        run.mission.last,
        Some((Outcome::Dropped(Item::Battery), 125))
    );
    assert_eq!(run.mission.target(), Some(east));
    assert_ne!(east, original);
    assert_eq!(run.mission.world.item_at(east), Some(Item::Battery));
    run = reload(&run);
    assert_eq!(run.mission.phase, Phase::FindBattery);
    assert_eq!(run.mission.target(), Some(east));
    let view = View {
        language: Language::En,
        color: false,
    };
    assert!(view.frame(&run, 56, 21).contains("[,] Pick up battery"));
    run.replay("m").unwrap();
    assert_fits(&run, 56, 21);
    let map = view.frame(&run, 80, 24);
    assert!(
        map.contains("* Battery") && map.contains("*  C4  Battery"),
        "{map}"
    );
    assert!(map.contains(&format!("({}, {})", east.x, east.y)));
    run.replay("m,1.m").unwrap();
    assert_eq!(run.mission.world.elapsed_moves(), before + 225);
    assert_eq!(run.mission.target(), Some(run.mission.relay));
    let recovered = view.frame(&run, 56, 21);
    assert!(
        recovered.contains("*  B4  Depot") && !recovered.contains("C4  Battery"),
        "{recovered}"
    );
    run.replay(&format!("m{rest}")).unwrap();
    assert_eq!(run.mission.phase, Phase::Transmitted);
}

/// Search and sort without spending time. Only the selected physical id
/// should be recorded, even when the query is interrupted by a checkpoint.
#[test]
fn filtering_selects_the_visible_copy_and_cancel_is_free() {
    let mut run = manual_valley(42, true);
    let initial = crate::report(&run.mission);
    run.replay("i,/BASEBALL ").unwrap();
    assert!(run.menu.editing);
    run = reload(&run);
    run.replay("bat.").unwrap();
    assert_eq!(run.menu.filter, "baseball bat");
    let items = run.menu.rows(&run.mission.world, run.mode);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].kind, Item::Bat);
    run.replay(",,tt").unwrap();
    assert_eq!(run.menu.sort, Sort::Weight);
    let items = run.menu.rows(&run.mission.world, run.mode);
    assert!(items
        .windows(2)
        .all(|pair| run.mission.world.dimensions(pair[0]).0
            >= run.mission.world.dimensions(pair[1]).0));
    run.replay("t").unwrap();
    assert_eq!(run.menu.sort, Sort::Volume);
    let items = run.menu.rows(&run.mission.world, run.mode);
    assert!(items
        .windows(2)
        .all(|pair| run.mission.world.dimensions(pair[0]).1
            >= run.mission.world.dimensions(pair[1]).1));
    run.replay("s2").unwrap();
    assert_eq!(run.menu.id, Some(2));
    run.cancel();
    assert_eq!(crate::report(&run.mission), initial);
    assert_eq!(run.commands(), "");
    run.replay(",/bolted bat.s.").unwrap();
    assert_eq!(run.mission.world.weapon_instance(), Some(13));
    assert_eq!(run.commands(), ",13.");
    assert_eq!(run.mission.world.elapsed_moves(), 100);
    run.replay(";13d;").unwrap();
    assert_eq!(run.mode, Mode::Move);
    assert_eq!(run.commands(), ",13.");
    assert_eq!(
        crate::report(&reload(&run).mission),
        crate::report(&run.mission)
    );
}

/// A failed request costs no time. Verify the same decision in the menu,
/// the resulting status and the save for an item that will not fit.
#[test]
fn item_menus_preview_capacity_and_partial_drop_costs() {
    let mut run = manual_valley(42, true);
    for (keys, ko, en) in [
        (",2", "집어 들기 ×1  1.00s", "Wield ×1  1.00s"),
        (".,10", "수납 불가", "No room"),
        (".", "수납 공간이 부족합니다.", "Not enough storage space."),
        (",5.,10.;10--", "버리기 ×1  1.01s", "Drop ×1  1.01s"),
        ("+", "버리기 ×2  1.02s", "Drop ×2  1.02s"),
        ("d", "놓을 방향", "Drop where?"),
    ] {
        run.replay(keys).unwrap();
        run = reload(&run);
        for (cols, rows) in [(56, 21), (80, 24)] {
            assert_fits(&run, cols, rows);
            for language in [Language::Ko, Language::En] {
                let frame = View {
                    language,
                    color: false,
                }
                .frame(&run, cols, rows);
                assert!(frame.contains(language.text(ko, en)), "{frame}");
                if run.mode.item_list() {
                    assert!(frame.contains(language.text("Esc 취소", "Esc cancel")));
                    assert!(frame.contains(language.text("T 정렬", "T Sort")));
                }
            }
        }
    }
    assert_eq!(run.mission.world.elapsed_moves(), 300);
    run.replay("8").unwrap();
    assert_eq!(run.mission.world.elapsed_moves(), 402);
    assert_eq!(run.mission.world.instance(10).unwrap().count, 1);
    assert_eq!(run.mission.world.instance(14).unwrap().count, 2);
    run.replay(";10*0").unwrap();
    assert!(run.key('.').is_err());
    run.replay(";").unwrap();
    assert_eq!(run.mission.world.elapsed_moves(), 402);
}

/// The first row is selected implicitly. Choosing a quantity there must
/// bind it to that pack even if a later sort puts the jacket first.
#[test]
fn sorting_does_not_redirect_a_partial_drop() {
    for count_keys in ["*1", "--"] {
        let mut run = manual_valley(42, true);
        run.replay(",5.,10.;t").unwrap();
        assert_eq!(
            run.menu.rows(&run.mission.world, run.mode)[0].kind,
            Item::Bandage
        );
        run.replay(count_keys).unwrap();
        run = reload(&run);
        run.replay("t.").unwrap();
        assert_eq!(
            run.mission.last,
            Some((Outcome::Dropped(Item::Bandage), 101))
        );
        assert_eq!(run.mission.world.instance(10).unwrap().count, 2);
        assert_eq!(run.mission.world.armor_instance(), Some(5));
    }
}

/// A jacket has room for the integrated laser but cannot hold it loose.
/// Check the preview and rejection, then reload and finish the original route.
#[test]
fn pickup_requiring_a_container_leaves_the_mission_unchanged() {
    let mut run = Session::new(
        Mission::valley(
            catalog(),
            42,
            Some(Survivor::new(catalog())),
            Some("bio_laser_gun"),
            PickupMode::Manual,
        )
        .unwrap(),
    );
    let solution = run.solution();
    let start = ",2.,5.";
    run.replay(start).unwrap();
    let before = crate::report(&run.mission);
    for (keys, ko, en) in [
        (",12", "용기 필요", "Needs container"),
        (
            ".",
            "용기 없이는 주울 수 없습니다.",
            "Cannot pick this up without a container.",
        ),
    ] {
        run.replay(keys).unwrap();
        assert_eq!(crate::report(&run.mission), before);
        run = reload(&run);
        assert_eq!(crate::report(&run.mission), before);
        for (cols, rows) in [(56, 21), (80, 24)] {
            assert_fits(&run, cols, rows);
            for language in [Language::Ko, Language::En] {
                let frame = View {
                    language,
                    color: false,
                }
                .frame(&run, cols, rows);
                assert!(frame.contains(language.text(ko, en)), "{frame}");
            }
        }
    }
    assert_eq!(run.mission.last, Some((Outcome::NeedsContainer, 0)));
    run.replay(solution.strip_prefix(start).unwrap()).unwrap();
    assert_eq!(run.mission.phase, Phase::Transmitted);
}

/// Fit a selection beyond the first page on small and large screens with
/// enough identical weapons to require scrolling at both sizes.
#[test]
fn item_pages_keep_the_highlight_and_identity_on_resize() {
    let mut run = manual_valley(42, true);
    let east = run
        .mission
        .world
        .player()
        .neighbor(Direction::East)
        .unwrap();
    run.mission.world.place_item(east, Item::Bat, 32).unwrap();
    run.replay(",w").unwrap();
    for (cols, rows) in [(56, 21), (80, 24), (56, 21)] {
        assert_fits(&run, cols, rows);
        let frame = View {
            language: Language::En,
            color: false,
        }
        .frame(&run, cols, rows);
        assert!(
            frame.contains("> #45") && frame.contains("37/37"),
            "{frame}"
        );
    }
    run.key('.').unwrap();
    assert_eq!(run.mission.world.weapon_instance(), Some(45));
}

/// A safe and a dangerous run must diverge on a heavy weapon. Resume
/// immediately before a strike to check both the displayed forecast and the clock.
#[test]
fn dangerous_pickup_survives_resume_and_prices_the_next_hit() {
    let mut run = Session::new(
        Mission::valley(
            catalog(),
            42,
            Some(Survivor::new(catalog())),
            Some("anvil"),
            PickupMode::Dangerous,
        )
        .unwrap(),
    );
    run.replay(",12.sssss").unwrap();
    run = reload(&run);
    let before = crate::report(&run.mission);
    assert_eq!(before["dangerous_pickups"], true);
    assert_eq!(before["equipment"]["attack_cost"], 1074);
    assert_eq!(before["load"]["speed"], 95);
    let elapsed = run.mission.world.elapsed_moves();
    run.key('s').unwrap();
    assert_eq!(run.mission.world.elapsed_moves() - elapsed, 1074);
    run.replay("r").unwrap();
    assert!(run.mission.world.dangerous_pickups());
    assert_eq!(run.mission.world.load().speed(), 100);
}

/// BN diamonds weigh 200 mg. Compare the individual item and both total
/// readouts so the same physical load never rounds differently across menus.
#[test]
fn inventory_and_item_list_preserve_subgram_weight() {
    let mut run = Session::new(
        Mission::valley(
            catalog(),
            42,
            Some(Survivor::new(catalog())),
            Some("diamond"),
            PickupMode::Manual,
        )
        .unwrap(),
    );
    run.replay(",5.,12.i").unwrap();
    let view = View {
        language: Language::En,
        color: false,
    };
    let bag = view.frame(&run, 80, 24);
    assert!(bag.contains("1450.2/45000 g"), "{bag}");
    run.key(';').unwrap();
    let items = view.frame(&run, 56, 21);
    assert!(
        items.contains("1450.2 / 45000 g") && items.contains("0.2g"),
        "{items}"
    );
    assert_fits(&run, 56, 21);
}
