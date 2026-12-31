//! Web lobby save-failure quarantine tests: keep last valid checkpoint intact,
//! keep live WS sessions responsive with EN/KO errors, write bounded `0600`
//! non-16-hex recovery sidecars, and keep `scan_user_saves` counts unaffected.

use super::*;
use crate::web::lobby::state::LobbyState;

/// What: a rejected manual save and `save_quit` inside a live lobby room keep
/// `character.json` untouched, keep the WebSocket session open with clear EN/KO
/// notices so play continues, and write a bounded `0600` recovery sidecar that
/// `scan_user_saves` ignores.
/// Why: save validation failures must never drop players, clobber good saves,
/// or consume guest save-slot quotas.
/// How: start a lobby campaign, save twice to create `.bak`, corrupt `.bak`,
/// send manual `save` and `save_quit` in EN and KO, send a follow-up turn, and
/// inspect disk files and `scan_user_saves` with 4 real hex save directories.
#[test]
fn rejected_lobby_save_preserves_checkpoint_session_and_save_quota() {
    let dir = temp_dir("save-guard");
    let timeouts = ServerTimeouts {
        min_save_interval: Duration::ZERO,
        ..ServerTimeouts::default()
    };
    let (addr, shutdown, server) = start_lobby(&dir, "", timeouts);

    let (code, headers, body) = http_req(
        addr,
        "POST",
        "/api/lobby/register",
        None,
        Some(r#"{"username":"guard","password":"test-password"}"#),
    );
    assert_eq!(code, 200, "{body}");
    let cookie = cookie_pair(&headers);

    let (code, _, body) = http_req(
        addr,
        "POST",
        "/api/lobby/play",
        Some(&cookie),
        Some(
            r#"{"action":"new","draft":{"seed":"42","character":{"name":"Guard","location":"sloc_shelter"}}}"#,
        ),
    );
    assert_eq!(code, 200, "{body}");
    let launch: Value = serde_json::from_str(&body).unwrap();
    let save_id = launch["save_id"].as_str().unwrap().to_owned();
    let save_dir = dir.join("saves").join("guard").join(&save_id);
    let manual_path = save_dir.join("character.json");
    let backup_path = save_dir.join("character.json.bak");
    let recovery_path = save_dir.join("character.json.recovery.json");

    let ws_path = format!("/ws/room/guard?role=player&save_id={save_id}");
    let mut player = WsClient::connect(addr, &ws_path, Some(&cookie)).unwrap();
    let _welcome = player.recv_json();

    // First manual save creates character.json; wait + second save creates .bak.
    player.send_text(r#"{"type":"command","command":{"cmd":"save"}}"#);
    let first = player.recv_json();
    assert_eq!(first["reply"], "done", "{first}");
    player.send_text(r#"{"type":"command","command":{"cmd":"key","key":"5"}}"#);
    let moved = player.recv_json();
    assert_eq!(moved["reply"], "done", "{moved}");
    player.send_text(r#"{"type":"command","command":{"cmd":"save"}}"#);
    let second = player.recv_json();
    assert_eq!(second["reply"], "done", "{second}");

    let original = fs::read(&manual_path).unwrap();
    assert!(backup_path.is_file());

    // Tamper with .bak so the next save fails validation without blocking disk writes.
    fs::write(&backup_path, b"corrupt-backup").unwrap();
    player.send_text(r#"{"type":"command","command":{"cmd":"key","key":"5"}}"#);
    let turn2 = player.recv_json();
    assert_eq!(turn2["reply"], "done", "{turn2}");

    // Manual save fails in EN, keeps connection open, and reports SaveFailed.
    player.send_text(r#"{"type":"language","language":"en_US"}"#);
    let _lang_en = player.recv_json();
    player.send_text(r#"{"type":"command","command":{"cmd":"save"}}"#);
    let refused_en = player.recv_json();
    assert_eq!(refused_en["type"], "refused", "{refused_en}");
    assert_eq!(refused_en["code"], "slot", "{refused_en}");
    let notice_en = serde_json::to_string(&refused_en["snapshot"]["screen"]).unwrap();
    assert!(
        notice_en.contains("Save failed."),
        "missing EN save-failed notice: {notice_en}"
    );
    assert_eq!(fs::read(&manual_path).unwrap(), original);
    assert_eq!(fs::read(&backup_path).unwrap(), b"corrupt-backup");

    // Live play continues; switching to KO and hitting save_quit also stays open.
    player.send_text(r#"{"type":"command","command":{"cmd":"key","key":"5"}}"#);
    let continued = player.recv_json();
    assert_eq!(continued["type"], "snapshot", "{continued}");
    assert_eq!(continued["reply"], "done", "{continued}");

    player.send_text(r#"{"type":"language","language":"ko_KR"}"#);
    let _lang_ko = player.recv_json();
    player.send_text(r#"{"type":"command","command":{"cmd":"save_quit"}}"#);
    let refused_ko = player.recv_json();
    assert_eq!(refused_ko["type"], "refused", "{refused_ko}");
    assert_eq!(refused_ko["code"], "slot", "{refused_ko}");
    let notice_ko = serde_json::to_string(&refused_ko["snapshot"]["screen"]).unwrap();
    assert!(
        notice_ko.contains("저장 실패."),
        "missing KO save-failed notice: {notice_ko}"
    );
    assert_eq!(fs::read(&manual_path).unwrap(), original);

    // Inspect the bounded, private, non-16-hex recovery sidecar.
    assert!(recovery_path.is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&recovery_path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let rec_raw = fs::read(&recovery_path).unwrap();
    assert!(rec_raw.len() <= checkpoint::MAX_RECOVERY_BYTES);
    let rec: Value = serde_json::from_slice(&rec_raw).unwrap();
    assert_eq!(rec["format"], "crt-recovery-v1");
    assert_eq!(rec["snapshot_truncated"], false);
    assert!(rec["recent_commands"].as_str().unwrap().contains("555"));
    assert!(rec["snapshot"].as_str().unwrap().contains("\"checksum\""));

    // Repair backup and verify a clean quit completes cleanly afterwards.
    fs::remove_file(&backup_path).unwrap();
    player.send_text(r#"{"type":"command","command":{"cmd":"save_quit"}}"#);
    let quit = player.recv_json();
    assert_eq!(quit["reply"], "quit", "{quit}");
    drop(player);

    // Verify scan_user_saves ignores recovery sidecars when counting 4 guest saves.
    let state = LobbyState::new(dir.clone(), DEFAULT_MAX_USERS, String::new());
    let user_dir = state.user_saves("guard");
    fs::write(user_dir.join("recovery.json"), b"{}").unwrap();
    fs::write(user_dir.join("character.json.recovery.json"), b"{}").unwrap();
    for extra in ["1111111111111111", "2222222222222222", "3333333333333333"] {
        let extra_dir = user_dir.join(extra);
        fs::create_dir_all(&extra_dir).unwrap();
        fs::copy(&manual_path, extra_dir.join("character.json")).unwrap();
        fs::copy(
            save_dir.join("survivor.json"),
            extra_dir.join("survivor.json"),
        )
        .unwrap();
        fs::write(extra_dir.join("character.json.recovery.json"), b"{}").unwrap();
    }
    assert_eq!(state.scan_user_saves("guard").len(), 4);

    shutdown.store(true, Ordering::Release);
    server.join().unwrap();
    let _ = fs::remove_dir_all(&dir);
}
