//! The Lua state of a BN world: the saved values of each mod
//! (`lua_state.json`) and the character variables that mods set. The numbers
//! are those of the capture `rusty_twilight_lua_state`
//! (tests/rusty_twilight/lua_state_test.cpp): level 2 with 30 XP.
use super::*;

fn text(s: &str) -> Value {
    json!({"type": "string", "data": s})
}

fn int(n: i64) -> Value {
    json!({"type": "int", "data": n})
}

fn table(entries: Vec<Value>) -> Value {
    json!({"type": "lua_table", "data": {"entries": entries}})
}

/// The table of a mod, as `serialize_lua_table` writes it.
fn mod_table(entries: Vec<Value>) -> Value {
    json!({"entries": entries})
}

fn put_state(files: &Files, state: &Value) {
    fs::write(files.0.join("lua_state.json"), state.to_string()).unwrap();
}

/// What the RPG mod leaves on the character after 30 XP.
fn rpg_values() -> Value {
    json!({
        "rpg_level": "2", "rpg_exp": "30", "rpg_stat_points": "1",
        "rpg_max_traits": "1", "rpg_num_traits": "0", "rpg_level_scaling": "100",
        "rpg_assigned_str": "0", "rpg_assigned_dex": "0",
        "rpg_assigned_int": "0", "rpg_assigned_per": "0",
        "rpg_xp_to_next_level": "58.1", "npctalk_var_talk": "yes",
    })
}

fn with_values(files: &Files, values: Value) {
    edit_native(files, "test.sav", |save| {
        save["player"]["values"] = values;
    });
}

/// What: a save without Lua mods imports to the same bytes as before. Why:
/// released saves must not change. How: serialize and look for the member.
#[test]
fn a_world_without_lua_state_adds_nothing() {
    let files = native_column();
    let save = files.load().unwrap();
    let saved = serde_json::to_value(&save).unwrap();
    assert!(saved.get("lua_state").is_none());
    // Empty tables and dialogue variables are no state.
    put_state(&files, &json!({"bn": mod_table(vec![]), "dda": {}}));
    with_values(&files, json!({"npctalk_var_a": "b"}));
    let save = files.load().unwrap();
    let again = serde_json::to_value(&save).unwrap();
    assert!(again.get("lua_state").is_none());
    assert_eq!(again["warnings"], saved["warnings"]);
}

/// What: the values of a mod and the non-dialogue variables are kept, and
/// they survive the checkpoint form. Why: they are the whole saved state.
/// How: load a world with both, then round-trip the import through JSON.
#[test]
fn mod_values_and_variables_are_kept() {
    let files = native_column();
    put_state(
        &files,
        &json!({"my_mod": mod_table(vec![
            text("count"), int(4),
            text("nest"), table(vec![int(1), json!({"type": "bool", "data": true})]),
            text("spot"), json!({"type": "userdata", "kind": "PointCoord", "data": {}}),
        ])}),
    );
    with_values(&files, rpg_values());
    let save = files.load().unwrap();
    let saved = serde_json::to_value(&save).unwrap();
    let state = &saved["lua_state"];
    assert_eq!(state["variables"]["rpg_exp"], "30");
    assert!(state["variables"].get("npctalk_var_talk").is_none());
    assert_eq!(state["mods"]["my_mod"].as_array().unwrap().len(), 2);
    let again: BnSave = serde_json::from_value(saved.clone()).unwrap();
    assert_eq!(serde_json::to_value(&again).unwrap(), saved);
    // The coordinate is left out and said so, by mod.
    assert!(save
        .warnings()
        .iter()
        .any(|w| w.contains("userdata") && w.contains("my_mod")));
}

fn deep(levels: usize) -> Value {
    (0..levels).fold(table(vec![]), |inner, _| table(vec![int(1), inner]))
}

/// What: a value over a limit, or with a wrong shape, refuses the import.
/// Why: a hostile or broken file must not cost memory or run. How: each
/// bad file is loaded and must name what is wrong.
#[test]
fn oversized_overdeep_and_malformed_state_is_refused() {
    let broken = |state: Value| {
        let files = native_column();
        put_state(&files, &state);
        files.load().unwrap_err().to_string()
    };
    let error = |state: Value| {
        format!("{:#}", {
            let files = native_column();
            put_state(&files, &state);
            files.load().unwrap_err()
        })
    };
    assert!(error(json!({"m": mod_table(vec![int(1), deep(20)])})).contains("too deep"));
    let many: Vec<Value> = (0..70_000).map(int).collect();
    assert!(error(json!({"m": mod_table(many)})).contains("too many"));
    assert!(error(json!({"m": mod_table(vec![int(1)])})).contains("no value"));
    assert!(
        error(json!({"m": mod_table(vec![int(1), json!({"type": "mystery", "data": 1})])}))
            .contains("unknown Lua value type")
    );
    assert!(
        error(json!({"m": mod_table(vec![int(1), json!({"type": "int", "data": "x"})])}))
            .contains("invalid Lua int")
    );
    let long = "x".repeat(70_000);
    assert!(error(json!({"m": mod_table(vec![int(1), text(&long)])})).contains("oversize"));
    assert!(broken(json!([1])).contains("object"));
    assert!(broken(json!({"": mod_table(vec![])})).contains("mod name"));
    let files = native_column();
    with_values(&files, json!({"rpg_level": 2}));
    assert!(files
        .load()
        .unwrap_err()
        .to_string()
        .contains("character variable"));
    let files = native_column();
    let flood: serde_json::Map<String, Value> =
        (0..1025).map(|n| (format!("v{n}"), json!("1"))).collect();
    with_values(&files, Value::Object(flood));
    assert!(files.load().unwrap_err().to_string().contains("too many"));
}

/// What: an import of a world that has Lua state succeeds without the Lua
/// runtime and names every mod that did not run. Why: the default build has
/// no `lua` feature, and the player must learn what was left out. How:
/// import into a fresh world and read the notices.
#[test]
fn saved_values_of_a_mod_that_does_not_run_are_named() {
    let files = native_column();
    put_state(
        &files,
        &json!({"zeta": mod_table(vec![int(1), int(2)]), "alpha": mod_table(vec![int(1), int(2)])}),
    );
    with_values(&files, rpg_values());
    let save = files.load().unwrap();
    let mut w = save.build_nearby(data()).unwrap();
    assert!(w.lua_import_notices().is_empty());
    w.import_bn_save(&save).unwrap();
    let notices = w.lua_import_notices();
    assert_eq!(notices.len(), 2);
    assert!(notices[0].contains("alpha") && notices[0].contains("not run"));
    assert!(notices[1].contains("zeta"));
}

/// What: an old rule wave reads none of it. Why: a save that an earlier
/// release imported keeps its bytes. How: rewind the import before the gate.
#[test]
fn an_older_wave_ignores_the_state() {
    let files = native_column();
    put_state(&files, &json!({"m": mod_table(vec![int(1), int(2)])}));
    with_values(&files, rpg_values());
    let save = files.load().unwrap();
    let mut old = serde_json::to_value(&save).unwrap();
    old.as_object_mut().unwrap().remove("lua_state");
    let old: BnSave = serde_json::from_value(old).unwrap();
    let mut w = old.build_nearby(data()).unwrap();
    w.import_bn_save(&old).unwrap();
    assert!(w.lua_import_notices().is_empty());
}

#[cfg(feature = "lua")]
mod run {
    use super::*;
    use crt_core::mods::ModIndex;

    const RPG: &str = "rpg_system";

    fn mod_catalog() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            ModIndex::discover(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods"))
                .unwrap()
                .resolve_existing(&[RPG])
                .unwrap()
                .load_with_maps()
                .unwrap()
                .0
        })
    }

    fn files(values: Value, state: Value) -> Files {
        let files = native_column();
        edit_native(&files, "test.sav", |save| {
            save["player"]["inv"] = json!([{"typeid": "system_interface"}]);
            save["player"]["worn"] = json!([{"typeid": "backpack"}]);
            save["active_monsters"] = json!([]);
        });
        with_values(&files, values);
        put_state(&files, &state);
        files
    }

    /// Import with the mod catalog and start the RPG mod, as the client does.
    fn start(files: &Files, enabled: &[&str]) -> World<'static> {
        CATALOG.with(|c| c.set(Some(mod_catalog())));
        let save = files.load().unwrap();
        let mut w = save.build_nearby(mod_catalog()).unwrap();
        w.import_bn_save(&save).unwrap();
        w.enable_settlement(save.calendar()).unwrap();
        w.enable_lua(&mod_catalog().start_lua(enabled).unwrap())
            .unwrap();
        CATALOG.with(|c| c.set(None));
        w
    }

    /// What: the RPG mod starts at the level and XP that BN saved, and keeps
    /// them across a checkpoint. Why: the progress is the visible part of the
    /// state. How: import 30 XP, read the progress, resume from a snapshot.
    #[test]
    fn rpg_level_and_xp_match_bn() {
        let files = files(rpg_values(), json!({}));
        let w = start(&files, &[RPG]);
        let r = w.lua_rpg().unwrap();
        assert_eq!((r.level, r.xp, r.points, r.slots), (2, 30, 1, 1));
        assert!(!r.half_xp && r.kills == 0);
        assert!(w.lua_import_notices().is_empty());
        // The progress and its imported base survive a checkpoint.
        let mut next = start(&files, &[RPG]);
        next.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(next.lua_rpg(), w.lua_rpg());
        assert_eq!(
            serde_json::to_value(next.snapshot().unwrap()).unwrap(),
            serde_json::to_value(w.snapshot().unwrap()).unwrap()
        );
    }

    /// What: half an XP and a state that cannot be true. Why: BN's allies earn
    /// half XP, and an edited level must not become power. How: import both.
    #[test]
    fn half_xp_is_exact_and_inconsistent_progress_is_refused() {
        let mut values = rpg_values();
        values["rpg_exp"] = json!("30.5");
        let w = start(&files(values, json!({})), &[RPG]);
        let r = w.lua_rpg().unwrap();
        assert_eq!((r.xp, r.half_xp), (30, true));
        for (key, bad) in [
            ("rpg_level", "9"),
            ("rpg_exp", "30.25"),
            ("rpg_stat_points", "7"),
        ] {
            let mut values = rpg_values();
            values[key] = json!(bad);
            let files = files(values, json!({}));
            CATALOG.with(|c| c.set(Some(mod_catalog())));
            let save = files.load().unwrap();
            let mut w = save.build_nearby(mod_catalog()).unwrap();
            w.import_bn_save(&save).unwrap();
            w.enable_settlement(save.calendar()).unwrap();
            let run = w.enable_lua(&mod_catalog().start_lua(&[RPG]).unwrap());
            CATALOG.with(|c| c.set(None));
            assert!(run.is_err(), "{key}");
        }
    }

    /// What: a mod that was not enabled keeps its values unrun and named.
    /// Why: its script must never execute because a save mentions it. How:
    /// start only the RPG mod with state for two other mods.
    #[test]
    fn a_disabled_mod_is_named_and_not_executed() {
        let state = json!({
            "rpg_system": mod_table(vec![text("x"), int(1)]),
            "not_enabled": mod_table(vec![text("x"), int(1)]),
        });
        let w = start(&files(rpg_values(), state), &[RPG]);
        let notices = w.lua_import_notices();
        assert!(notices
            .iter()
            .any(|n| n.contains("not_enabled") && n.contains("not run")));
        // The RPG mod took its values.
        assert!(!notices.iter().any(|n| n.contains("rpg_system")));
        assert_eq!(notices.len(), 1);
        assert!(w.lua_messages().any(|m| m.contains("not_enabled")));
    }
}
