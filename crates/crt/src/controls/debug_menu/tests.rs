//! Regression and determinism tests for the hidden `debug_menu` panel.

use super::*;
use crate::{
    checkpoint,
    client::tests::checkout,
    controls::{
        bn::CHAT,
        panels::{action_letter, Deed},
        Mode,
    },
    mission::{CampaignRules, Start},
    view::{panels, Language},
};
use crt_core::{character::CharacterOptions, gates, Point, Survivor, Wave, DEBUG_UNLOCK_PHRASE};

fn scenario_session(
    wave: Wave,
) -> (
    Session<'static>,
    &'static crt_core::Catalog,
    &'static crt_core::MapLibrary,
) {
    let (data, maps) = checkout();
    let character = CharacterOptions {
        name: Some("Tester".into()),
        scenario: "evacuee".into(),
        profession: "unemployed".into(),
        map_start: true,
        freeform: true,
        ..Default::default()
    };
    let start = Start {
        campaign: true,
        scenario_world: true,
        campaign_rules: CampaignRules::Wave(wave),
        seed: Some(42),
        character: Some(&character),
        frontier_spawns: Some(false),
        survivor: Some(Survivor::new(data)),
        combat: true,
        ranged: true,
        ..Default::default()
    };
    let game = Session::new(start.build(data, Some(maps)).unwrap());
    // Ensure a clean starting zone for deterministic tests.
    let _ = game.mission.world.debug_menu_unlocked();
    (game, data, maps)
}

fn yell_sentence(game: &mut Session<'static>, text: &str) {
    game.open_panel(CHAT.id).unwrap();
    let list = panels::current(game, Language::En).unwrap();
    let row = list
        .rows
        .iter()
        .find(|r| r.shortcut == Some('b'))
        .expect("chat-yell row");
    let id = row.id;
    game.choose(CHAT.id, id, Deed::Act('.')).unwrap();
    game.replace_panel_text(text).unwrap();
    game.key('\n').unwrap();
}

/// Before shouting the secret phrase, `debug_menu` must be absent from
/// `Session::lists()`, rejected by `open_panel("debug_menu")`, omitted from
/// `C`, and stay locked after an ordinary shout.
#[test]
fn hidden_before_unlock_and_normal_shout_does_not_unlock() {
    let (mut game, _, _) = scenario_session(Wave::CURRENT);
    assert!(!game.mission.world.debug_menu_unlocked());
    assert!(!game.lists().any(|def| def.id == PANEL.id));
    assert!(game.open_panel(PANEL.id).is_err());

    game.open_panel(CHAT.id).unwrap();
    let list = panels::current(&game, Language::En).unwrap();
    assert!(!list.rows.iter().any(|r| r.shortcut == Some('d')));
    game.cancel();

    yell_sentence(&mut game, "hello world!");
    assert!(!game.mission.world.debug_menu_unlocked());
    assert_eq!(game.mode, Mode::Move);
    assert!(!game.lists().any(|def| def.id == PANEL.id));
    assert!(game.open_panel(PANEL.id).is_err());
}

/// Pre-`DEBUG_DREAM_MENU` waves must keep the debug menu permanently locked
/// even when shouting the exact secret phrase. Uses `DEBUG_DREAM_MENU - 1` so
/// it exercises Wave 29 on 0.237.0 and Wave 30 once merged onto Wave 31.
#[test]
fn pre_wave_does_not_unlock_debug_menu() {
    let pre = Wave::try_from(gates::DEBUG_DREAM_MENU - 1).unwrap();
    let (mut game, _, _) = scenario_session(pre);
    yell_sentence(&mut game, DEBUG_UNLOCK_PHRASE);
    assert!(!game.mission.world.debug_menu_unlocked());
    assert_eq!(game.mode, Mode::Move);
    assert!(!game.lists().any(|def| def.id == PANEL.id));
    game.open_panel(CHAT.id).unwrap();
    let list = panels::current(&game, Language::En).unwrap();
    assert!(!list.rows.iter().any(|r| r.shortcut == Some('d')));
}

/// Shouting `DEBUG_UNLOCK_PHRASE` via `C -> b` unlocks `debug_menu`, opens it
/// immediately, and `C -> d` reopens it for 0 moves with no extra action
/// recorded in `game.commands()`.
#[test]
fn secret_shout_unlocks_opens_and_reopens_free() {
    let (mut game, _, _) = scenario_session(Wave::CURRENT);
    yell_sentence(&mut game, DEBUG_UNLOCK_PHRASE);
    assert!(game.mission.world.debug_menu_unlocked());
    assert_eq!(game.mode, Mode::Panel);
    assert_eq!(game.panel().unwrap().id, PANEL.id);
    assert!(game.lists().any(|def| def.id == PANEL.id));

    let list_en = panels::current(&game, Language::En).unwrap();
    let list_ko = panels::current(&game, Language::Ko).unwrap();
    assert_eq!(list_en.rows.len(), 4);
    assert_eq!(list_ko.rows.len(), 4);
    for row in &list_en.rows {
        let key = row.shortcut.expect("category shortcut");
        assert!(action_letter(key), "invalid shortcut {key:?}");
    }

    let moves_before = game.mission.world.elapsed_moves();
    let cmds_before = game.commands().to_owned();
    game.key('\u{1b}').unwrap();
    assert_eq!(game.mode, Mode::Move);

    game.open_panel(CHAT.id).unwrap();
    let chat = panels::current(&game, Language::En).unwrap();
    let d_row = chat
        .rows
        .iter()
        .find(|r| r.shortcut == Some('d'))
        .expect("[Debug] row in C menu");
    game.pick(CHAT.id, d_row.id, '.').unwrap();
    assert_eq!(game.mode, Mode::Panel);
    assert_eq!(game.panel().unwrap().id, PANEL.id);
    assert_eq!(game.mission.world.elapsed_moves(), moves_before);
    assert_eq!(game.commands(), cmds_before);
}

/// Exercise every debug tool category, confirm shortcut validity under
/// `action_letter`, and verify both `checkpoint::encode -> decode_with_maps`
/// round-trip and full action replay match bit-for-bit on key state.
#[test]
fn all_debug_tools_work_and_round_trip_checkpoint_and_replay() {
    let (mut game, data, maps) = scenario_session(Wave::CURRENT);
    yell_sentence(&mut game, DEBUG_UNLOCK_PHRASE);
    assert_eq!(game.panel().unwrap().id, PANEL.id);

    // Map & Overmap page: verify all shortcuts are valid under action_letter.
    game.key('m').unwrap();
    let map_page = panels::current(&game, Language::Ko).unwrap();
    for r in &map_page.rows {
        assert!(
            action_letter(r.shortcut.unwrap()),
            "bad map shortcut {:?}",
            r.shortcut
        );
    }
    // Reveal current Z and all Z-levels.
    game.key('a').unwrap();
    let [cx, cy] = game.mission.world.atlas_position();
    assert!(game
        .mission
        .world
        .remembered_overmap_tile([cx + 10, cy + 10, 0]));
    assert!(!game
        .mission
        .world
        .remembered_overmap_tile([cx + 10, cy + 10, -1]));
    game.key('b').unwrap();
    assert!(game
        .mission
        .world
        .remembered_overmap_tile([cx + 10, cy + 10, -1]));

    // Inspect page renders diagnostics.
    game.key('i').unwrap();
    let inspect = panels::current(&game, Language::En).unwrap();
    assert!(inspect.rows.iter().any(|r| r.cells[0].contains("zone_id:")));
    assert!(inspect.rows.iter().any(|r| r.cells[0].contains("omt_id:")));
    game.key('\u{1b}').unwrap();

    // Search & teleport to an unvisited OMT site.
    let start_zone = game.mission.world.active_zone().to_owned();
    game.key('c').unwrap();
    let sites = panels::current(&game, Language::En).unwrap();
    let distant_row = sites
        .rows
        .iter()
        .find(|r| {
            r.enabled
                && (r.id & TAG_MASK) == TAG_OMT
                && r.cells[0].contains("d=")
                && !r.cells[0].contains("d=0")
        })
        .expect("distant OMT site");
    let distant_id = distant_row.id;
    let distant_omt = decode_omt(distant_id).unwrap();
    game.pick(PANEL.id, distant_id, '.').unwrap();
    assert_eq!(
        game.mission.world.atlas_position(),
        [distant_omt[0], distant_omt[1]]
    );
    game.key('\u{1b}').unwrap();

    // Teleport via (x, y, z) text prompt.
    game.key('d').unwrap();
    game.replace_panel_text(&format!("{}, {}, 0", cx + 15, cy + 15))
        .unwrap();
    game.key('\n').unwrap();
    assert_ne!(game.mission.world.active_zone(), start_zone);
    assert_eq!(game.mission.world.atlas_position(), [cx + 15, cy + 15]);

    // Step up (Z+1) over open sky is refused cleanly (#421), keeping Z=0
    // and leaving the checkpoint reloadable even after probing the sky zone.
    let sky_err = game.key('u').unwrap_err();
    assert!(sky_err.to_string().contains("no safe landing"), "{sky_err}");
    assert_eq!(game.mission.world.elevation(), 0);
    let sky_bytes = checkpoint::encode(data, &game).expect("encode after refused sky step");
    checkpoint::decode_with_maps(&sky_bytes, data, maps).expect("decode after refused sky step");

    // Step down (Z-1) and back up (Z+1) on the starting shelter work cleanly.
    game.key('d').unwrap();
    game.replace_panel_text(&format!("{cx}, {cy}, 0")).unwrap();
    game.key('\n').unwrap();
    game.key('f').unwrap();
    assert_eq!(game.mission.world.elevation(), -1);
    game.key('u').unwrap();
    assert_eq!(game.mission.world.elevation(), 0);

    // Return to the open field for local tile teleport and spawning checks.
    game.key('d').unwrap();
    game.replace_panel_text(&format!("{}, {}, 0", cx + 15, cy + 15))
        .unwrap();
    game.key('\n').unwrap();

    // Local tile teleport via Step::Square.
    let target_local = Point {
        x: game.mission.world.player().x.saturating_add(2).min(119),
        y: game.mission.world.player().y,
    };
    game.key('e').unwrap();
    game.choose(PANEL.id, ROW_MAP_LOCAL, Deed::Square(target_local))
        .unwrap();
    assert_eq!(game.mission.world.player(), target_local);

    // Back to root -> Spawning page.
    game.key('\u{1b}').unwrap();
    game.key('c').unwrap();
    let spawn_page = panels::current(&game, Language::En).unwrap();
    for r in &spawn_page.rows {
        assert!(
            action_letter(r.shortcut.unwrap()),
            "bad spawn shortcut {:?}",
            r.shortcut
        );
    }

    // Spawn vehicle (bicycle / first available).
    let vehicles_before = game.mission.world.vehicles().count();
    game.key('v').unwrap();
    let veh_list = panels::current(&game, Language::En).unwrap();
    let pick_veh = veh_list
        .rows
        .iter()
        .find(|r| r.cells[0] == "bicycle")
        .unwrap_or(&veh_list.rows[0])
        .id;
    game.pick(PANEL.id, pick_veh, '.').unwrap();
    assert!(game.mission.world.vehicles().count() > vehicles_before);
    game.key('\u{1b}').unwrap();

    // Wish item.
    game.key('i').unwrap();
    let item_list = panels::current(&game, Language::En).unwrap();
    let pick_item = item_list
        .rows
        .iter()
        .find(|r| r.terms.iter().any(|t| t == "rock"))
        .unwrap_or(&item_list.rows[0])
        .id;
    game.pick(PANEL.id, pick_item, '.').unwrap();
    game.key('\u{1b}').unwrap();

    // Spawn hostile + friendly monster, then clear hostile only.
    game.key('h').unwrap();
    let mon_h = panels::current(&game, Language::En).unwrap();
    let pick_h = mon_h
        .rows
        .iter()
        .find(|r| r.terms.iter().any(|t| t == "mon_zombie"))
        .unwrap_or(&mon_h.rows[0])
        .id;
    game.pick(PANEL.id, pick_h, '.').unwrap();
    game.key('\u{1b}').unwrap();

    game.key('f').unwrap();
    let mon_f = panels::current(&game, Language::En).unwrap();
    let pick_f = mon_f
        .rows
        .iter()
        .find(|r| r.terms.iter().any(|t| t == "mon_dog"))
        .unwrap_or(&mon_f.rows[0])
        .id;
    game.pick(PANEL.id, pick_f, '.').unwrap();
    game.key('\u{1b}').unwrap();

    let count_before_clear = game.mission.world.monsters().len();
    game.key('x').unwrap();
    assert!(game.mission.world.monsters().len() < count_before_clear);
    assert!(game
        .mission
        .world
        .monsters()
        .iter()
        .any(|m| m.kind.id() == "mon_dog" || count_before_clear == 1));

    // Back to root -> Player & Cheats page.
    game.key('\u{1b}').unwrap();
    game.key('a').unwrap();
    let player_page = panels::current(&game, Language::En).unwrap();
    for r in &player_page.rows {
        assert!(
            action_letter(r.shortcut.unwrap()),
            "bad player shortcut {:?}",
            r.shortcut
        );
    }
    game.key('v').unwrap();
    assert!(game.mission.world.debug_clairvoyance());
    assert_eq!(
        game.mission.world.light_at(game.mission.world.player()),
        100
    );
    game.key('g').unwrap();
    assert!(game.mission.world.debug_god_mode());
    game.key('h').unwrap();
    game.key('l').unwrap();
    assert!(game.mission.world.debug_recipes_unlocked());
    assert_eq!(game.mission.world.skill("melee"), 10);

    // Back to root -> Time & Weather page.
    game.key('\u{1b}').unwrap();
    game.key('t').unwrap();
    let time_page = panels::current(&game, Language::En).unwrap();
    for r in &time_page.rows {
        assert!(
            action_letter(r.shortcut.unwrap()),
            "bad time shortcut {:?}",
            r.shortcut
        );
    }
    let t0 = game.mission.world.elapsed_moves();
    game.key('a').unwrap();
    assert_eq!(game.mission.world.elapsed_moves(), t0 + 3600 * 100);
    game.key('b').unwrap();
    assert_eq!(game.mission.world.elapsed_moves(), t0 + 7 * 3600 * 100);
    game.key('n').unwrap();
    game.key('d').unwrap();
    game.key('c').unwrap();
    let weather_list = panels::current(&game, Language::En).unwrap();
    let pick_w = weather_list
        .rows
        .iter()
        .find(|r| r.cells[0] == "rain" || r.cells[0] == "thunder")
        .unwrap_or(&weather_list.rows[0]);
    let chosen_weather = pick_w.cells[0].clone();
    let chosen_w_id = pick_w.id;
    game.pick(PANEL.id, chosen_w_id, '.').unwrap();
    assert_eq!(
        game.mission.world.weather().map(|w| w.id.as_str()),
        Some(chosen_weather.as_str())
    );

    // Checkpoint encode -> decode_with_maps round-trip.
    let bytes = checkpoint::encode(data, &game).expect("checkpoint encode");
    let decoded = checkpoint::decode_with_maps(&bytes, data, maps).expect("checkpoint decode");
    assert!(decoded.mission.world.debug_menu_unlocked());
    assert!(decoded.mission.world.debug_clairvoyance());
    assert!(decoded.mission.world.debug_god_mode());
    assert!(decoded.mission.world.debug_recipes_unlocked());
    assert_eq!(decoded.mission.world.skill("melee"), 10);
    assert_eq!(decoded.mission.world.player(), game.mission.world.player());
    assert_eq!(
        decoded.mission.world.active_zone(),
        game.mission.world.active_zone()
    );
    assert_eq!(
        decoded.mission.world.elapsed_moves(),
        game.mission.world.elapsed_moves()
    );
    assert_eq!(
        decoded.mission.world.vehicles().count(),
        game.mission.world.vehicles().count()
    );
    assert_eq!(
        decoded.mission.world.monsters().len(),
        game.mission.world.monsters().len()
    );
    assert_eq!(
        decoded.mission.world.weather().map(|w| w.id.as_str()),
        Some(chosen_weather.as_str())
    );
    assert!(decoded
        .mission
        .world
        .remembered_overmap_tile([cx + 10, cy + 10, -1]));

    // Action replay from fresh initial state.
    let mut replayed = Session::new(game.initial.clone());
    replayed.replay(game.commands()).expect("action replay");
    assert!(replayed.mission.world.debug_menu_unlocked());
    assert!(replayed.mission.world.debug_clairvoyance());
    assert!(replayed.mission.world.debug_god_mode());
    assert_eq!(replayed.mission.world.player(), game.mission.world.player());
    assert_eq!(
        replayed.mission.world.active_zone(),
        game.mission.world.active_zone()
    );
    assert_eq!(
        replayed.mission.world.elapsed_moves(),
        game.mission.world.elapsed_moves()
    );
    assert_eq!(
        replayed.mission.world.vehicles().count(),
        game.mission.world.vehicles().count()
    );
    assert_eq!(
        replayed.mission.world.monsters().len(),
        game.mission.world.monsters().len()
    );
    assert_eq!(
        replayed.mission.world.weather().map(|w| w.id.as_str()),
        Some(chosen_weather.as_str())
    );
}

/// Revealing the overmap without ever changing zones (`areas.is_empty()`) must
/// still re-cover saved reveals on `checkpoint::decode_with_maps` so
/// `debug_covered_overmap_sites` stays populated after reload.
#[test]
fn reveal_overmap_without_zone_change_persists_covered_sites() {
    let (mut game, data, maps) = scenario_session(Wave::CURRENT);
    yell_sentence(&mut game, DEBUG_UNLOCK_PHRASE);
    game.key('m').unwrap();
    game.key('a').unwrap();
    let sites_before = game.mission.debug_overmap_sites(DEBUG_REVEAL_RADIUS);
    assert!(!sites_before.is_empty());

    let bytes = checkpoint::encode(data, &game).expect("checkpoint encode");
    let decoded = checkpoint::decode_with_maps(&bytes, data, maps).expect("checkpoint decode");
    let sites_after = decoded.mission.debug_overmap_sites(DEBUG_REVEAL_RADIUS);
    assert_eq!(sites_after.len(), sites_before.len());
}

/// Typing a `/` filter in `debug_menu` must prevent direct shortcut dispatch
/// for rows hidden by the active filter.
#[test]
fn filtered_out_debug_menu_shortcut_is_rejected() {
    let (mut game, _, _) = scenario_session(Wave::CURRENT);
    yell_sentence(&mut game, DEBUG_UNLOCK_PHRASE);
    assert_eq!(game.panel().unwrap().id, PANEL.id);

    game.key('/').unwrap();
    game.replace_panel_text("Time").unwrap();
    game.key('\n').unwrap();
    let shown = panels::visible(&game);
    assert_eq!(shown, vec![ROW_CAT_TIME]);
    // 'm' belongs to Map & Overmap, which is filtered out.
    assert!(game.key('m').is_err());
    assert!(game.panel().unwrap().pages.is_empty());
}

/// Checks: `omt_teleport_notice` reports both the requested and actual OMT
/// coordinates when `pick_debug_landing` lands on a neighboring tile (`#426`).
/// Why: testers need to know which building's mapgen they landed in.
/// How: compare a mismatched request against the session's current `omt_coords`.
#[test]
fn omt_teleport_notice_reports_redirected_destination() {
    let (game, _, _) = scenario_session(Wave::CURRENT);
    let actual = game.mission.debug_mapgen_info().omt_coords;
    let requested = [actual[0] + 1, actual[1], actual[2]];
    let landing = game.mission.world.player();

    let redirected = omt_teleport_notice(&game, requested, landing, true);
    let en = redirected.text(super::Language::En);
    assert!(en.contains(&format!(
        "{},{},{}",
        requested[0], requested[1], requested[2]
    )));
    assert!(en.contains(&format!("{},{},{}", actual[0], actual[1], actual[2])));
    assert_eq!(redirected.tone(), Tone::Warn);

    let exact = omt_teleport_notice(&game, actual, landing, false);
    assert_eq!(exact.tone(), Tone::Good);
    assert!(exact
        .text(super::Language::En)
        .starts_with("Teleported to OMT"));

    // Step up / down reuse omt_teleport_notice when redirected (#426).
    let step_up_redir = step_z_notice(&game, 1, [actual[0], actual[1] + 2, actual[2]], landing);
    assert_eq!(step_up_redir.tone(), Tone::Warn);
    let step_up_en = step_up_redir.text(super::Language::En);
    assert!(step_up_en.contains(&format!("{},{},{}", actual[0], actual[1] + 2, actual[2])));
    assert!(step_up_en.contains(&format!("{},{},{}", actual[0], actual[1], actual[2])));
    let step_dn_redir = step_z_notice(&game, -1, [actual[0], actual[1] + 2, actual[2]], landing);
    assert_eq!(step_dn_redir.tone(), Tone::Warn);
    let step_up_exact = step_z_notice(&game, 1, actual, landing);
    assert_eq!(step_up_exact.tone(), Tone::Good);
    assert!(step_up_exact
        .text(super::Language::En)
        .starts_with("Moved up to Z"));
    let step_dn_exact = step_z_notice(&game, -1, actual, landing);
    assert_eq!(step_dn_exact.tone(), Tone::Good);
    assert!(step_dn_exact
        .text(super::Language::En)
        .starts_with("Moved down to Z"));
}

/// Regression (#451): the `'h'` monster-spawn menu entry preserves a species'
/// default attitude, so labels and confirmation notices must report neutral
/// wildlife (`mon_rabbit`, `mon_deer`) as neutral, friendly overrides as
/// friendly, and aggressive species (`mon_zombie`) as hostile.
#[test]
fn spawn_monster_menu_and_notice_match_actual_attitude() {
    let (mut game, _, _) = scenario_session(Wave::CURRENT);
    yell_sentence(&mut game, DEBUG_UNLOCK_PHRASE);
    game.key('c').unwrap();

    let spawn_en = panels::current(&game, Language::En).unwrap();
    let spawn_ko = panels::current(&game, Language::Ko).unwrap();
    let row_h_en = spawn_en
        .rows
        .iter()
        .find(|r| r.id == ROW_SPAWN_MONSTER_H)
        .unwrap();
    let row_h_ko = spawn_ko
        .rows
        .iter()
        .find(|r| r.id == ROW_SPAWN_MONSTER_H)
        .unwrap();
    assert!(
        row_h_en.cells[0].contains("default attitude"),
        "{row_h_en:?}"
    );
    assert!(!row_h_en.cells[0].to_lowercase().contains("hostile"));
    assert!(row_h_ko.cells[0].contains("기본 성향"), "{row_h_ko:?}");
    assert!(!row_h_ko.cells[0].contains("적대"));

    let pick_species = |game: &mut Session<'static>, page_key: char, species: &str| {
        game.key(page_key).unwrap();
        let list = panels::current(game, Language::En).unwrap();
        let row = list
            .rows
            .iter()
            .find(|r| r.terms.iter().any(|t| t == species))
            .unwrap_or_else(|| panic!("missing {species}"));
        let id = row.id;
        game.pick(PANEL.id, id, '.').unwrap();
        game.key('\u{1b}').unwrap();
        let (_, entry) = game.visible_messages().next().expect("spawn notice");
        (
            entry.message.text(Language::En).to_owned(),
            entry.message.text(Language::Ko).to_owned(),
        )
    };

    let (en, ko) = pick_species(&mut game, 'h', "mon_rabbit");
    assert!(
        en.starts_with("Spawned neutral monster: mon_rabbit"),
        "{en}"
    );
    assert!(ko.starts_with("몬스터 생성 (중립): mon_rabbit"), "{ko}");

    let (en, ko) = pick_species(&mut game, 'h', "mon_deer");
    assert!(en.starts_with("Spawned neutral monster: mon_deer"), "{en}");
    assert!(ko.starts_with("몬스터 생성 (중립): mon_deer"), "{ko}");

    let (en, ko) = pick_species(&mut game, 'f', "mon_rabbit");
    assert!(
        en.starts_with("Spawned friendly monster: mon_rabbit"),
        "{en}"
    );
    assert!(ko.starts_with("몬스터 생성 (우호): mon_rabbit"), "{ko}");

    let (en, ko) = pick_species(&mut game, 'h', "mon_zombie");
    assert!(
        en.starts_with("Spawned hostile monster: mon_zombie"),
        "{en}"
    );
    assert!(ko.starts_with("몬스터 생성 (적대): mon_zombie"), "{ko}");
}

/// Regression (#450): both local tile teleport and same-zone OMT teleport on a
/// real scenario map must rebuild scent immediately so live `scent_at(player)`
/// matches a reloaded checkpoint.
#[test]
fn same_zone_omt_and_local_teleport_update_scent_immediately() {
    let (mut game, data, maps) = scenario_session(Wave::CURRENT);
    yell_sentence(&mut game, DEBUG_UNLOCK_PHRASE);
    let [ax, ay] = game.mission.world.atlas_position();
    let z = i32::from(game.mission.world.elevation());
    let start_zone = game.mission.world.active_zone().to_owned();
    let start_pos = game.mission.world.player();
    let target = Point {
        x: start_pos.x.saturating_add(15).min(119),
        y: start_pos.y,
    };

    let landed = game
        .mission
        .world
        .debug_teleport_omt(maps, [ax, ay, z], Some(target))
        .unwrap();
    assert_eq!(game.mission.world.active_zone(), start_zone);
    assert_ne!(landed, start_pos);
    let live_omt_scent = game.mission.world.scent_at(landed);
    assert!(
        live_omt_scent > 0,
        "expected live scent after same-zone OMT teleport"
    );
    let omt_bytes = checkpoint::encode(data, &game).unwrap();
    let omt_reloaded = checkpoint::decode_with_maps(&omt_bytes, data, maps).unwrap();
    assert_eq!(live_omt_scent, omt_reloaded.mission.world.scent_at(landed));

    let local_target = Point {
        x: landed.x.saturating_add(15).min(119),
        y: landed.y,
    };
    game.mission.debug_teleport_local(local_target).unwrap();
    let live_local_scent = game.mission.world.scent_at(local_target);
    assert!(
        live_local_scent > 0,
        "expected live scent after local teleport"
    );
    let local_bytes = checkpoint::encode(data, &game).unwrap();
    let local_reloaded = checkpoint::decode_with_maps(&local_bytes, data, maps).unwrap();
    assert_eq!(
        live_local_scent,
        local_reloaded.mission.world.scent_at(local_target)
    );
}

/// What: debug Wish Item and Spawn Monster filters match localized Korean and
/// English display names as well as internal IDs (#532).
/// Why: `PAGE_ITEMS` and `PAGE_MONSTERS_*` previously pushed only `id` into
/// `row.terms`, so searching localized names in KO returned 0/0.
/// How: build both debug pages in `Language::Ko` and assert the localized name,
/// English name, and raw id appear in `row.terms`.
#[test]
fn debug_item_and_monster_wish_filters_match_korean_and_english_names() {
    let (game, data, _) = scenario_session(Wave::CURRENT);
    let mut item_menu = game.panel.clone();
    item_menu.pages.push(crate::controls::panels::Page {
        key: super::PAGE_ITEMS,
        row: 0,
    });
    let items = super::content(&game, &item_menu, Language::Ko);
    let knife = items
        .rows
        .iter()
        .find(|r| r.terms.iter().any(|t| t == "knife_folding"))
        .expect("knife_folding row");
    let ko_item = Language::Ko.item_name_by_id(data, "knife_folding");
    let en_item = &data.item_definition("knife_folding").unwrap().name;
    assert!(
        knife.terms.iter().any(|t| t == ko_item),
        "{:?}",
        knife.terms
    );
    assert!(
        knife.terms.iter().any(|t| t == en_item),
        "{:?}",
        knife.terms
    );

    let mut mon_menu = game.panel.clone();
    mon_menu.pages.push(crate::controls::panels::Page {
        key: super::PAGE_MONSTERS_HOSTILE,
        row: 0,
    });
    let mons = super::content(&game, &mon_menu, Language::Ko);
    let zed = mons
        .rows
        .iter()
        .find(|r| r.terms.iter().any(|t| t == "mon_zombie"))
        .expect("mon_zombie row");
    let ko_mon = Language::Ko.monster_name_by_id(data, "mon_zombie");
    let en_mon = &data.monster_definition("mon_zombie").unwrap().name;
    assert!(zed.terms.iter().any(|t| t == ko_mon), "{:?}", zed.terms);
    assert!(zed.terms.iter().any(|t| t == en_mon), "{:?}", zed.terms);
}

/// What: `debug_mapgen_info` and `PAGE_INSPECT` report `local_temperature_c()`
/// and label underground weather as `surface_weather:`.
/// Why: underground sites previously displayed outdoor weather temperature
/// (e.g. `2.8C` inside sub-zero ice labs) under a plain `weather:` label.
/// How: inspect `PAGE_INSPECT` at `Z=0`, step down to `Z=-1`, and compare both
/// `DebugMapgenInfo::temperature_c` and the rendered inspector line.
#[test]
fn mapgen_inspector_reports_local_temp_and_surface_weather_underground() {
    let (mut game, _, _) = scenario_session(Wave::CURRENT);
    yell_sentence(&mut game, DEBUG_UNLOCK_PHRASE);
    let mut inspect_menu = game.panel.clone();
    inspect_menu.pages.push(crate::controls::panels::Page {
        key: super::PAGE_INSPECT,
        row: 0,
    });
    let surface_page = super::content(&game, &inspect_menu, Language::En);
    let surface_line = surface_page
        .rows
        .iter()
        .find_map(|r| r.cells.first().filter(|c| c.contains("temp:")))
        .expect("surface temp row");
    assert!(surface_line.contains("  weather: "), "{surface_line}");

    game.mission.debug_step_z(-1).unwrap();
    let info = game.mission.debug_mapgen_info();
    assert_eq!(info.omt_coords[2], -1);
    let local = game.mission.world.local_temperature_c();
    let surface = game.mission.world.weather().map(|w| w.temperature_c);
    assert_eq!(info.temperature_c, local);
    assert_ne!(local, surface);

    let under_page = super::content(&game, &inspect_menu, Language::En);
    let under_line = under_page
        .rows
        .iter()
        .find_map(|r| r.cells.first().filter(|c| c.contains("temp:")))
        .expect("underground temp row");
    assert!(under_line.contains("  surface_weather: "), "{under_line}");
    let expected_temp = format!("{:.1}C", local.unwrap());
    assert!(
        under_line.contains(&expected_temp),
        "expected {expected_temp} in {under_line}"
    );
}

/// What: panel `/` filtering matches names translated only in a mod `ko.po`
/// catalog scoped through `Tongue::with_message_korean` (#539).
/// Why: `view/panels.rs` previously passed `Tongue::bundled_korean()` instead
/// of `Tongue::message_korean()`, so filtering Wish Item by a mod Korean name
/// returned `0/0`.
/// How: open the debug Wish Item page on `scenario_session`, scope a synthetic
/// `ko_KR` PO entry translating `folding knife`, filter by that Korean phrase,
/// and assert `panels::current` and `panels::visible` both return `knife_folding`.
#[test]
fn wish_item_filter_matches_mod_ko_po_name() {
    let (mut game, _, _) = scenario_session(Wave::CURRENT);
    yell_sentence(&mut game, DEBUG_UNLOCK_PHRASE);
    game.panel.pages.push(crate::controls::panels::Page {
        key: super::PAGE_ITEMS,
        row: 0,
    });
    game.panel.filter = "은색 시험 단검".to_owned();

    let modded = crate::translate::Tongue::from_po(
        "ko_KR",
        "msgid \"\"\nmsgstr \"Content-Type: text/plain; charset=UTF-8\\nContent-Transfer-Encoding: 8bit\\n\"\n\n\
         msgid \"folding knife\"\nmsgstr \"은색 시험 단검\"\n",
    );
    crate::translate::Tongue::with_message_korean(modded, || {
        let shown = panels::current(&game, modded).expect("wish item list");
        assert!(
            shown
                .rows
                .iter()
                .any(|r| r.terms.iter().any(|t| t == "knife_folding")),
            "{:?}",
            shown
                .rows
                .iter()
                .map(|r| r.cells[0].as_str())
                .collect::<Vec<_>>()
        );
        assert!(!panels::visible(&game).is_empty());
    });
}
