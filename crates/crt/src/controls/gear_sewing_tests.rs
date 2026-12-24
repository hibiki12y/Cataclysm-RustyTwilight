use super::{tests::choose_row, tests::row_named, *};
use crate::{
    client::tests::{assert_same, Table},
    controls::{
        gear_testing::{check_frames, game, game_as, game_at, reload, send},
        panels::SELECT,
        uses::PANEL,
    },
    mission::{CampaignRules, ClockStart},
    view::{panels::current, Language},
};
use crt_core::{character::CharacterOptions, FigureKind, Wave};
use serde_json::json;

const KITS: usize = 8;

/// Eight kits, a pair of jeans each, and leather.
fn start(rules: CampaignRules) -> (Session<'static>, Vec<u64>) {
    let mut items = Vec::new();
    for _ in 0..KITS {
        items.extend(["tailors_kit", "jeans"]);
    }
    items.extend(["leather"; 60]);
    // The start is under a roof, where sewing needs a lamp.
    items.push("atomic_lamp");
    let noon = ClockStart {
        hour: Some(12),
        ..Default::default()
    };
    game_at(rules, noon, &items)
}

fn figure(game: &Session, item: u64, kind: FigureKind) -> f64 {
    let figures = game.mission.world.figures(item);
    figures
        .iter()
        .find(|f| f.kind == kind)
        .map_or(0., |f| f.value)
}

fn open_garment(table: &mut Table, game: &mut Session<'static>, kit: u64, jeans: u64) {
    send(table, json!({"cmd": "panel", "id": "use-item"}), game);
    for row in [
        entry_row(kit).unwrap(),
        Choice {
            verb: Verb::Garment,
            host: kit,
            other: jeans,
            extra: 0,
        }
        .row()
        .unwrap(),
    ] {
        send(table, choose_row(row, SELECT), game);
        send(table, choose_row(row, '.'), game);
    }
}

/// The player pads a pair of jeans from the use menu until the dice let it on:
/// thread and leather go, the armour and the encumbrance grow, the game keeps
/// it over a save, and destroying the padding takes it all away again. The
/// history gives the same game.
#[test]
fn a_mod_is_sewn_on_and_destroyed_from_the_use_menu() {
    let (mut game, ids) = start(CampaignRules::default());
    let mut table = Table::new(&game);
    let mut padded = None;
    'kits: for pair in ids.chunks(2).take(KITS) {
        let (kit, jeans) = (pair[0], pair[1]);
        open_garment(&mut table, &mut game, kit, jeans);
        let add = row_named(&game, "Add", "Leather padding");
        send(&mut table, choose_row(add, SELECT), &mut game);
        check_frames(&game, |language| {
            vec![language.text("가죽 덧댐", "Leather padding").into()]
        });
        for _ in 0..3 {
            let list = current(&game, Language::En).unwrap();
            if !list.rows.iter().any(|r| r.id == add && r.enabled) {
                break;
            }
            let before = (
                figure(&game, jeans, FigureKind::Encumbrance),
                figure(&game, jeans, FigureKind::GuardBash),
                game.mission.world.sewing_thread(kit),
            );
            send(&mut table, choose_row(add, '.'), &mut game);
            assert!(game.mission.world.sewing_thread(kit) < before.2);
            if !game.mission.world.clothing_mods_of(jeans).is_empty() {
                assert!(figure(&game, jeans, FigureKind::Encumbrance) > before.0);
                assert!(figure(&game, jeans, FigureKind::GuardBash) > before.1);
                padded = Some((kit, jeans, before));
                break 'kits;
            }
        }
        send(&mut table, json!({"cmd": "back"}), &mut game);
        send(&mut table, json!({"cmd": "back"}), &mut game);
        send(&mut table, json!({"cmd": "back"}), &mut game);
    }
    let (_, jeans, (encumbrance, bash, _)) = padded.expect("the padding went on once");

    let mut game = {
        let copy = reload(&game);
        assert_same(&game, &copy, "saved with the padding on");
        copy
    };
    let destroy = row_named(&game, "Destroy", "Leather padding");
    send(&mut table, choose_row(destroy, SELECT), &mut game);
    send(&mut table, choose_row(destroy, '.'), &mut game);
    check_frames(&game, |language| {
        vec![language
            .text("돌려받지 못합니다", "You will not gain any materials back.")
            .into()]
    });
    let sure = row_named(&game, "Destroy", "Leather padding");
    let turns = game.mission.world.elapsed_moves();
    send(&mut table, choose_row(sure, '.'), &mut game);
    assert!(game.mission.world.clothing_mods_of(jeans).is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), turns);
    // Damage from a failed try lowers the armour, so it can only be less.
    assert_eq!(figure(&game, jeans, FigureKind::Encumbrance), encumbrance);
    assert!(figure(&game, jeans, FigureKind::GuardBash) <= bash);

    let (mut copy, _) = start(CampaignRules::default());
    copy.replay(game.commands()).unwrap();
    while current(&game, Language::En).is_some() {
        send(&mut table, json!({"cmd": "back"}), &mut game);
    }
    assert_same(&game, &copy, "replayed");
}

/// What the fur lining of a kit would do is shown before it is sewn, and its
/// missing fur is named.
#[test]
fn a_mod_without_material_says_what_is_missing() {
    let (mut game, ids) = start(CampaignRules::default());
    let mut table = Table::new(&game);
    open_garment(&mut table, &mut game, ids[0], ids[1]);
    let add = row_named(&game, "Add", "Fur lining");
    send(&mut table, choose_row(add, SELECT), &mut game);
    let list = current(&game, Language::En).unwrap();
    assert!(list.rows.iter().any(|r| r.id == add && !r.enabled));
    check_frames(&game, |language| {
        vec![language
            .text("재료가 모자랍니다", "Not enough material.")
            .into()]
    });
}

/// A campaign of a released version has no row for the tool.
#[test]
fn an_old_campaign_has_no_sewing_row() {
    let old = CampaignRules::Wave(Wave::of_release("0.209.0").unwrap());
    let (mut game, ids) = game(old, &["tailors_kit", "jeans"]);
    game.open_panel(PANEL.id).unwrap();
    let list = current(&game, Language::En).unwrap();
    let gear = entry_row(ids[0]).unwrap();
    assert!(list.rows.iter().all(|row| row.id != gear));
}

/// A pair of jeans that was reinforced from the item list has nothing left to
/// repair, so the tool offers practice: it takes charges and time, and the
/// history gives the same game.
#[test]
fn practice_is_offered_once_nothing_is_left_to_repair() {
    let start = || {
        let mut items = vec!["tailors_kit", "jeans", "atomic_lamp"];
        items.extend(["tailors_kit"; 3]);
        items.extend(["rag"; 120]);
        let noon = ClockStart {
            hour: Some(12),
            ..Default::default()
        };
        let tailor = CharacterOptions {
            skills: [("tailor".into(), 3)].into(),
            freeform: true,
            ..Default::default()
        };
        game_as(CampaignRules::default(), noon, Some(&tailor), &items)
    };
    let (mut game, ids) = start();
    let (kit, jeans) = (ids[0], ids[1]);
    let mut table = Table::new(&game);
    for _ in 0..180 {
        if game.mission.world.sewing_practice_offered(jeans) {
            break;
        }
        if !game.mode.item_list() {
            send(&mut table, json!({"cmd": "key", "key": ";"}), &mut game);
        }
        for digit in jeans.to_string().chars().chain(['m']) {
            send(&mut table, json!({"cmd": "key", "key": digit}), &mut game);
        }
    }
    assert!(game.mission.world.sewing_practice_offered(jeans));
    if game.mode.item_list() {
        send(&mut table, json!({"cmd": "key", "key": ";"}), &mut game);
    }
    open_garment(&mut table, &mut game, kit, jeans);
    let practice = row_named(&game, "Practice", "Tailoring practice");
    send(&mut table, choose_row(practice, SELECT), &mut game);
    check_frames(&game, |language| {
        vec![language
            .text("옷이 상할 수 있습니다", "It may damage the garment")
            .into()]
    });
    let (thread, turns) = (
        game.mission.world.sewing_thread(kit),
        game.mission.world.elapsed_moves(),
    );
    send(&mut table, choose_row(practice, '.'), &mut game);
    assert!(game.mission.world.sewing_thread(kit) < thread);
    assert!(game.mission.world.elapsed_moves() > turns);
    let (mut copy, _) = start();
    copy.replay(game.commands()).unwrap();
    while current(&game, Language::En).is_some() {
        send(&mut table, json!({"cmd": "back"}), &mut game);
    }
    assert_same(&game, &copy, "replayed");
}
