//! Integration tests for live Lua handles (`gates::LUA_LIVE_API`) using real
//! `World` instances and real mod scripts loaded through `ModIndex`.

use super::{CLASSES, ELSEWHERE, UNSUPPORTED};
use crate::character::CharacterProfile;
use crate::mods::{ModIndex, Session};
use crate::world::{gates, Survivor, Wave, World};
use crate::{Calendar, Catalog, MapSpec, Point};
use serde_json::json;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

const BN_METHODS: &str = include_str!("bn_methods.txt");
const BN_CLASSES: [&str; 6] = ["Creature", "Character", "Avatar", "Npc", "Monster", "Item"];

fn temp_mod_root(label: &str) -> std::path::PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("crt_lua_api_{label}_{}_{n}", std::process::id()))
}

/// Build a tiny catalog with a mod that defines synthetic melee/power-armor
/// test items alongside the real `data/json` catalog? Using a standalone mod
/// keeps startup fast and deterministic across the whole test suite.
fn catalog_with_runtime(
    label: &str,
    wave: Wave,
    script: &str,
) -> (&'static Catalog, crate::mods::LuaRuntime, World<'static>) {
    let root = temp_mod_root(label);
    let _ = std::fs::remove_dir_all(&root);
    let base_dir = root.join("base");
    let mod_dir = root.join("api_test_mod");
    std::fs::create_dir_all(&base_dir).unwrap();
    std::fs::create_dir_all(&mod_dir).unwrap();
    std::fs::write(
        base_dir.join("modinfo.json"),
        serde_json::to_string(&json!([
            {"type": "MOD_INFO", "id": "base", "name": "base", "core": true},
            {"type": "terrain", "id": "t_floor", "name": "floor", "symbol": ".", "move_cost": 2},
            {"type": "furniture", "id": "f_lua_console", "name": "lua console", "symbol": "6", "move_cost_mod": 1, "examine_action": "lua:test_exam"},
            {"type": "material", "id": "steel", "name": "steel", "chip_resist": 20, "bash_resist": 6, "cut_resist": 6, "bullet_resist": 5, "acid_resist": 7, "fire_resist": 3, "elec_resist": 0},
            {"type": "material", "id": "cotton", "name": "cotton", "chip_resist": 6, "bash_resist": 1, "cut_resist": 1, "bullet_resist": 1, "acid_resist": 3, "fire_resist": 0, "elec_resist": 2},
            {"type": "skill", "id": "melee", "name": "melee", "description": "x"},
            {"type": "bionic", "id": "bio_power_storage", "name": "power storage", "description": "x", "capacity": "100 kJ"},
            {"type": "morale_type", "id": "morale_api_test", "text": "Felt great"},
            {"type": "effect_type", "id": "drunk", "name": ["Tipsy", "Drunk", "Trashed", "Wasted", "Dead Drunk"], "max_intensity": 5, "int_dur_factor": "100 m"},
            {"type": "vitamin", "id": "vitC", "name": "Vitamin C", "vit_type": "vitamin", "rate": "6 h", "min": -5600, "max": 96},
            {"type": "MONSTER", "id": "mon_api_zombie", "name": "api zombie", "species": ["ZOMBIE"], "hp": 40, "speed": 100, "symbol": "Z", "color": "green", "flags": ["WARM", "ELECTRIC"], "melee_dice": 1, "melee_dice_sides": 2, "diff": 3},
            {"type": "GENERIC", "id": "apple", "name": "apple", "symbol": "%", "weight": "100 g", "volume": "250 ml", "price": "1 USD"},
            {"type": "GENERIC", "id": "weak_stick", "name": "weak stick", "symbol": "/", "weight": "100 g", "volume": "250 ml", "bashing": 5, "cutting": 0},
            {"type": "GENERIC", "id": "heavy_club", "name": "heavy club", "symbol": "/", "weight": "500 g", "volume": "500 ml", "bashing": 6, "cutting": 0, "material": ["steel"], "flags": ["TEST_FLAG"], "use_action": ["TEST_USE"]},
            {"type": "ammunition_type", "id": "rock", "name": "rocks", "default": "pebble"},
            {"type": "AMMO", "id": "pebble", "name": "pebble", "symbol": ".", "weight": "10 g", "volume": "5 ml", "ammo_type": "rock", "count": 2},
            {"type": "ARMOR", "id": "compat_vest", "name": "compat vest", "symbol": "[", "weight": "500 g", "volume": "500 ml", "material": ["cotton"], "flags": ["POWERARMOR_COMPATIBLE"], "covers": ["torso"], "coverage": 80, "encumbrance": 5, "material_thickness": 2},
            {"type": "ARMOR", "id": "exo_suit", "name": "exo suit", "symbol": "[", "weight": "1000 g", "volume": "1000 ml", "material": ["steel"], "flags": ["POWERARMOR_EXO"], "covers": ["torso"], "coverage": 100, "encumbrance": 10, "material_thickness": 5},
            {"type": "mutation", "id": "TEST_TRAIT", "name": "Test Trait", "points": 1, "description": "test"},
            {"type": "mutation", "id": "QUICK", "name": "Quick", "points": 2, "description": "fast"}
        ]))
        .unwrap(),
    )
    .unwrap();
    std::fs::write(
        mod_dir.join("modinfo.json"),
        serde_json::to_string(&json!([
            {"type": "MOD_INFO", "id": "api_test_mod", "name": "API Test", "category": "content", "dependencies": ["base"], "lua_api_version": 2}
        ]))
        .unwrap(),
    )
    .unwrap();
    std::fs::write(mod_dir.join("main.lua"), script).unwrap();
    let data: &'static Catalog = Box::leak(Box::new(
        ModIndex::discover(&root)
            .unwrap()
            .resolve_existing(&["base", "api_test_mod"])
            .unwrap()
            .load_with_maps()
            .unwrap()
            .0,
    ));
    let runtime = data.start_lua(&["api_test_mod"]).unwrap();
    let _ = std::fs::remove_dir_all(&root);
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [".....", ".....", "...6.", ".....", "....."],
        "fill_ter": "t_floor",
        "furniture": {"6": "f_lua_console"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 2, y: 2 }).unwrap();
    w.enable_wave(wave).unwrap();
    let survivor = Survivor::new(data);
    w.set_survivor(survivor).unwrap();
    w.enable_training(&CharacterProfile::valley(survivor, 0))
        .unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w.enable_disease_progression().unwrap();
    w.enable_parasites().unwrap();
    w.enable_mutations(&[]).unwrap();
    w.enable_bionics(&["bio_power_storage"], 100_000).unwrap();
    w.enable_environment(Calendar::default(), 7).unwrap();
    w.enable_radiation(0).unwrap();
    w.enable_lua(&runtime).unwrap();
    (data, runtime, w)
}

fn catalog_and_session(
    label: &str,
    wave: Wave,
    script: &str,
) -> (&'static Catalog, World<'static>) {
    let (data, _, w) = catalog_with_runtime(label, wave, script);
    (data, w)
}

fn attach_script(world: &mut World<'_>, script: &str) {
    let calls = world.lua_calls();
    world.lua_session = Session::for_test("api_inline", script, calls);
}

fn parse_method_set(text: &str) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    for line in text.lines() {
        if line.is_empty() {
            continue;
        }
        assert!(
            set.insert(line.to_owned()),
            "duplicate method entry: {line}"
        );
    }
    set
}

fn parse_bn_annotations(path: &Path) -> BTreeSet<String> {
    let text = std::fs::read_to_string(path).unwrap();
    let mut current: Option<&str> = None;
    let mut out = BTreeSet::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("---@class ") {
            let name = rest.split_whitespace().next().unwrap_or("");
            current = BN_CLASSES.into_iter().find(|&c| c == name);
            continue;
        }
        if let Some(class) = current {
            if let Some(rest) = line.strip_prefix("---@field ") {
                let mut parts = rest.split_whitespace();
                let field = parts.next().unwrap_or("");
                let ty = parts.next().unwrap_or("");
                if ty.starts_with("fun(") || ty.starts_with("(fun(") {
                    out.insert(format!("{class}.{field}"));
                }
            } else if !line.starts_with("function ")
                && !line.starts_with("---@")
                && !line.is_empty()
            {
                current = None;
            }
        }
    }
    out
}

/// What: verifies `bn_methods.txt` matches BN's `lua_annotations.lua` and every
/// method is listed in exactly one of `CLASSES`, `ELSEWHERE`, or `unsupported.txt`.
/// Why: prevents implemented methods from being shadowed as unsupported or BN
/// methods from silently falling through to `nil`.
/// How: compares all six classes against `CLASSES`, `ELSEWHERE`, and `UNSUPPORTED`.
#[test]
fn every_bn_method_is_accounted_for() {
    let bn_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lua_annotations.lua");
    if std::env::var_os("CRT_LUA_API_UPDATE").is_some() {
        let latest = parse_bn_annotations(&bn_path);
        let out = latest.into_iter().collect::<Vec<_>>().join("\n") + "\n";
        std::fs::write(Path::new(file!()).with_file_name("bn_methods.txt"), out).unwrap();
        return;
    }
    let bn = parse_method_set(BN_METHODS);
    assert!(!bn.is_empty(), "bn_methods.txt must not be empty");
    if bn_path.exists() {
        let live = parse_bn_annotations(&bn_path);
        assert_eq!(
            bn, live,
            "run with CRT_LUA_API_UPDATE=1 to refresh bn_methods.txt"
        );
    }

    let mut implemented = BTreeSet::new();
    for &(class, methods) in CLASSES {
        for m in methods {
            let key = format!("{class}.{}", m.name);
            assert!(
                implemented.insert(key.clone()),
                "duplicate implemented: {key}"
            );
            assert!(
                bn.contains(&key),
                "implemented method not in bn_methods.txt: {key}"
            );
        }
    }

    let mut elsewhere = BTreeSet::new();
    for &(class, methods) in ELSEWHERE {
        if !BN_CLASSES.contains(&class) {
            continue;
        }
        for &name in methods {
            let key = format!("{class}.{name}");
            assert!(elsewhere.insert(key.clone()), "duplicate elsewhere: {key}");
            assert!(
                bn.contains(&key),
                "elsewhere method not in bn_methods.txt: {key}"
            );
        }
    }

    let unsupported = parse_method_set(UNSUPPORTED);
    for key in &unsupported {
        assert!(
            bn.contains(key),
            "unsupported method not in bn_methods.txt: {key}"
        );
    }

    for key in &bn {
        let hits = u8::from(implemented.contains(key))
            + u8::from(elsewhere.contains(key))
            + u8::from(unsupported.contains(key));
        assert_eq!(
            hits, 1,
            "method {key} must appear in exactly one of CLASSES/ELSEWHERE/unsupported.txt (got {hits})"
        );
    }
}

/// What: exercises live `Creature` and `Character` reads/writes on the real
/// survivor, including `vitamin_get`, `hurtall`, `healall`, effects, morale,
/// needs, stamina, radiation, skills, mutations, and item creation/removal.
/// Why: proves live handle calls mutate the actual `World` via game rules.
/// How: triggers `on_character_wake_up` and asserts every observed value and
/// post-hook world state.
#[test]
fn creature_and_avatar_live_methods_read_and_write_real_world() {
    let script = r#"
game.add_hook("on_character_wake_up", function(p)
    local av = p.char
    assert(av:is_avatar() and not av:is_npc() and not av:is_monster() and not av:is_dead())
    assert(av:get_name() == "you")
    assert(av:disp_name(true, true) == "Your")
    local pos = av:get_pos_ms()
    assert(pos.x == 2 and pos.y == 2 and pos.z == 0)
    assert(av:get_speed_base() == 100 and av:get_speed() > 0)
    assert(#av:get_all_body_parts() == 6)

    av:set_pain(10)
    av:mod_pain(5)
    assert(av:get_pain() == 15)
    av:hurtall(4)
    assert(av:get_pain() == 19)
    av:healall(4)

    local torso = BodyPartTypeId.new("torso")
    local tmax = av:get_part_hp_max(torso)
    av:mod_part_hp_cur(torso, -7)
    assert(av:get_part_hp_cur(torso) == tmax - 7)
    av:set_part_hp_cur(torso, tmax)
    assert(av:hp_percentage() == 100)

    local eff = EffectTypeId.new("drunk")
    av:add_effect(eff, TimeDuration.from_seconds(7200), nil, 2)
    assert(av:has_effect(eff) and av:get_effect_int(eff) == 2)
    assert(av:get_effect_dur(eff):to_seconds() > 0)
    assert(av:remove_effect(eff))
    assert(not av:has_effect(eff))

    av:set_skill_level(SkillId.new("melee"), 3)
    av:mod_skill_level(SkillId.new("melee"), 1)
    assert(av:get_skill_level(SkillId.new("melee")) == 4)

    local tr = MutationBranchId.new("TEST_TRAIT")
    av:set_mutation(tr)
    assert(av:has_trait(tr))
    assert(#av:get_mutations() == 1)
    av:unset_mutation(tr)
    assert(not av:has_trait(tr))

    av:mod_power_level(Energy.from_joule(-1000))
    assert(av:get_power_level():to_joule() == av:get_max_power_level():to_joule() - 1000)

    local m = MoraleTypeDataId.new("morale_api_test")
    av:add_morale(m, 12, 20, TimeDuration.from_minutes(10), TimeDuration.from_minutes(5), false)
    assert(av:has_morale(m) and av:get_morale(m) == 12)
    av:rem_morale(m)
    assert(not av:has_morale(m))

    av:set_thirst(35)
    av:mod_thirst(5)
    assert(av:get_thirst() == 40)
    av:set_fatigue(20)
    av:mod_fatigue(10)
    assert(av:get_fatigue() == 30)
    av:set_stored_kcal(10000)
    av:mod_stored_kcal(-500)
    assert(av:get_stored_kcal() == 9500)
    av:set_stamina(1000)
    av:mod_stamina(250)
    assert(av:get_stamina() == 1250 and av:get_stamina_max() >= 1250)
    av:mod_rad(12)
    assert(av:get_rad() == 12)
    assert(av:vitamin_get(VitaminId.new("vitC")) == 0)
    assert(not av:is_blind() and not av:is_deaf() and not av:is_mounted() and not av:is_armed())

    local apple = av:add_item_with_id(ItypeId.new("apple"), 1)
    assert(av:has_item_with_id(ItypeId.new("apple")))
    assert(#av:all_items() == 1)
    av:remove_item(apple)
    assert(not av:has_item_with_id(ItypeId.new("apple")))

    av:set_value("k", "v")
    assert(av:get_value("k") == "v")
    assert(av:values_table()["k"] == "v")
    av:remove_value("k")
    assert(av:get_value("k") == "")
    gdebug.log_info("ok_avatar")
end)
"#;
    let (_, mut w) = catalog_and_session("avatar", Wave::CURRENT, script);
    w.elapsed_moves = 100;
    w.lua_on_wake_up();
    assert_eq!(
        w.lua_messages().collect::<Vec<_>>(),
        vec!["api_test_mod: ok_avatar"]
    );
    assert_eq!(w.skill("melee"), 4);
    assert_eq!(w.needs().unwrap().thirst, 40);
    assert_eq!(w.needs().unwrap().fatigue, 30);
    assert_eq!(w.environment.as_ref().unwrap().exposure.radiation, 12);
}

/// What: checks live `Item` handles via `on_character_wield`, including item
/// variables, damage edits, BN `is_melee()` threshold (`> 5`), and BN
/// `is_power_armor()` flags (`POWERARMOR_EXO`, not `POWERARMOR_COMPATIBLE`).
/// Why: verifies physical item identity binding and catches BN predicate bugs.
/// How: creates synthetic items in the catalog, triggers `on_character_wield`,
/// and checks messages and persisted item vars.
#[test]
fn item_live_methods_and_bn_predicates() {
    let script = r#"
game.add_hook("on_character_wield", function(p)
    local it = p.item
    assert(not it:is_null())
    local id = it:get_type():str()
    if id == "weak_stick" then
        assert(not it:is_melee())
    elseif id == "heavy_club" then
        assert(it:is_melee())
        assert(it:has_flag(JsonFlagId.new("TEST_FLAG")))
        assert(it:is_made_of(MaterialTypeId.new("steel")))
        assert(#it:made_of() == 1)
        it:set_var_str("tag", "alpha")
        it:set_var_num("n", 7.5)
        it:set_var_tri("p", Tripoint.new(1, 2, 0))
        assert(it:has_var("tag") and it:get_var_str("tag") == "alpha")
        assert(it:get_var_num("n") == 7.5)
        local tp = it:get_var_tri("p")
        assert(tp.x == 1 and tp.y == 2 and tp.z == 0)
        assert(it:vars_table()["tag"] == "alpha")
        it:erase_var("n")
        assert(not it:has_var("n"))
        assert(it:get_max_damage() > 0)
        it:set_damage(1)
        assert(not it:mod_damage(1))
        assert(it:get_damage() == 2)
    elseif id == "compat_vest" then
        assert(not it:is_power_armor())
    elseif id == "exo_suit" then
        assert(it:is_power_armor())
    end
    gdebug.log_info("wielded:" .. id)
end)
"#;
    let (data, mut w) = catalog_and_session("item", Wave::CURRENT, script);
    let mut club_id = 0;
    for name in ["weak_stick", "heavy_club", "compat_vest", "exo_suit"] {
        let kind = data.item_kind(name).unwrap();
        let id = w.insert_items(kind, 1, None).unwrap();
        if name == "heavy_club" {
            club_id = id;
        }
        w.lua_on_wield(id);
    }
    let msgs: Vec<_> = w.lua_messages().collect();
    assert_eq!(
        msgs,
        vec![
            "api_test_mod: wielded:weak_stick",
            "api_test_mod: wielded:heavy_club",
            "api_test_mod: wielded:compat_vest",
            "api_test_mod: wielded:exo_suit",
        ]
    );
    assert_eq!(w.item_damage(club_id), 2);
    assert_eq!(
        w.item_state(club_id)
            .unwrap()
            .vars
            .get("tag")
            .map(String::as_str),
        Some("alpha")
    );
}

/// What: verifies that a Lua runtime error after mutating pain, thirst, avatar
/// values, and inventory rolls back every world and storage change atomically.
/// Why: partial script mutations must never leak into the campaign on failure.
/// How: runs a hook that performs four writes and throws `error("boom")`.
#[test]
fn script_error_rolls_back_world_and_storage_atomically() {
    let script = r#"
game.add_hook("on_character_wake_up", function(p)
    p.char:mod_pain(25)
    p.char:mod_thirst(40)
    p.char:set_value("leaked", "yes")
    p.char:add_item_with_id(ItypeId.new("apple"), 1)
    error("boom")
end)
"#;
    let (_, mut w) = catalog_and_session("rollback", Wave::CURRENT, script);
    let pain_before = w.injuries().unwrap().pain();
    let thirst_before = w.needs().unwrap().thirst;
    let count_before = w.instances().count();
    w.lua_on_wake_up();
    assert_eq!(w.injuries().unwrap().pain(), pain_before);
    assert_eq!(w.needs().unwrap().thirst, thirst_before);
    assert_eq!(w.instances().count(), count_before);
    assert!(w.lua_messages().any(|m| m.contains("boom")));
    attach_script(
        &mut w,
        r#"
game.add_hook("on_character_wake_up", function(p)
    gdebug.log_info("leaked=" .. p.char:get_value("leaked"))
end)
"#,
    );
    w.lua_on_wake_up();
    assert_eq!(
        w.lua_messages().collect::<Vec<_>>(),
        vec!["api_inline: leaked="]
    );
}

/// What: verifies that hooks do not nest when a script adds an effect, that
/// unsupported BN methods fail with a descriptive error, and that
/// `assign_lua_activity` still reaches `Handle::card` inside live callbacks.
/// Why: prevents recursive hook reentry and confirms `unsupported.txt` routing.
/// How: triggers `on_monster_do_turn` that calls `add_effect` on the avatar while
/// `on_character_effect_added` is registered, calls `cough()`, and runs
/// `examine_functions.test_exam`.
#[test]
fn hooks_do_not_nest_and_unsupported_method_errors() {
    let script = r#"
game.add_hook("on_monster_do_turn", function(p)
    gdebug.log_info("turn:" .. p.monster:get_type():str())
    gapi.get_avatar():add_effect(EffectTypeId.new("drunk"), TimeDuration.from_seconds(20), nil, 1)
end)
game.add_hook("on_character_effect_added", function()
    gdebug.log_info("nested_effect")
end)
game.add_hook("on_character_wake_up", function(p)
    p.char:cough()
end)
game.examine_functions.test_exam = function(p)
    p.user:assign_lua_activity({
        type = ActivityTypeId.new("ACT_TEST"),
        duration = TimeDuration.from_turns(1),
        on_finish = "done_exam",
    })
end
game.activity_functions.done_exam = function(p)
    gdebug.log_info("exam_done:" .. tostring(p.user:is_avatar()))
end
"#;
    let (_, mut w) = catalog_and_session("nest", Wave::CURRENT, script);
    w.spawn_monster(Point { x: 2, y: 1 }, "mon_api_zombie")
        .unwrap();
    let slot = w.zombies[0].spawn_index;
    w.lua_monster_turn(slot, "mon_api_zombie");
    let msgs: Vec<_> = w.lua_messages().collect();
    assert_eq!(msgs, vec!["api_test_mod: turn:mon_api_zombie"]);

    w.lua_on_wake_up();
    assert!(
        w.lua_messages()
            .any(|m| m.contains("CRT does not support the Lua method Character:cough")),
        "{:?}",
        w.lua_messages().collect::<Vec<_>>()
    );

    let exam_pos = Point { x: 3, y: 2 };
    w.lua_examine_at(exam_pos).unwrap();
    assert!(w
        .lua_messages()
        .any(|m| m == "api_test_mod: exam_done:true"));
}

/// What: verifies old saves with `gates::LUA_LIVE_API` closed keep card-only
/// handles (`get_pain` is `nil`, `is_avatar` and `set_value` still work).
/// Why: closed-gate old saves must replay unchanged.
/// How: creates a campaign at release `0.209.0`, checks `lua_run` passes
/// `None` as `LiveWorld`, and fires `on_game_save`.
#[test]
fn closed_gate_old_save_keeps_card_handles() {
    let script = r#"
game.add_hook("on_game_save", function()
    local av = gapi.get_avatar()
    assert(av:is_avatar())
    assert(av.get_pain == nil)
    assert(av:get_name() == "")
    gdebug.log_info("old:ok")
end)
"#;
    let (_, mut w) = catalog_and_session("closed", Wave::of_release("0.209.0").unwrap(), script);
    assert!(!w.in_wave(gates::LUA_LIVE_API));
    w.lua_run(super::Subject::default(), |s, live| {
        assert!(live.is_none());
        s.emit_live(crate::mods::Event::Save(0), live).unwrap();
    })
    .unwrap();
    assert_eq!(
        w.lua_messages().collect::<Vec<_>>(),
        vec!["api_test_mod: old:ok"]
    );
}

/// What: persists monster and NPC `script_values` plus monster `script_owes`
/// across snapshot save and reload, and verifies empty/default fields are
/// omitted from serialized JSON.
/// Why: live script state on actors must survive save/resume without bloating
/// snapshots for campaigns that never use it.
/// How: mutates monster/NPC state through live hooks, checks JSON omission on
/// a clean world, saves/restores the dirty world, and reads state back in Lua.
#[test]
fn save_and_resume_preserves_script_values_and_move_debt() {
    let script = r#"
game.add_hook("on_monster_do_turn", function(p)
    if p.monster:get_value("seen") == "" then
        p.monster:set_value("seen", "yes")
        p.monster:mod_moves(-250)
    else
        gdebug.log_info("mon:" .. p.monster:get_value("seen") .. ":" .. p.monster:get_moves())
    end
end)
game.add_hook("on_npc_do_turn", function(p)
    if p.npc:get_value("note") == "" then
        p.npc:set_value("note", "guard")
    else
        gdebug.log_info("npc:" .. p.npc:get_value("note"))
    end
end)
"#;
    let (_, clean) = catalog_and_session("clean_json", Wave::CURRENT, script);
    let clean_json = serde_json::to_string(&clean.snapshot().unwrap()).unwrap();
    assert!(!clean_json.contains("script_values"));
    assert!(!clean_json.contains("script_owes"));

    let (data, runtime, mut w) = catalog_with_runtime("persist", Wave::CURRENT, script);
    let community = crate::world::community::CommunityCatalog::from_json(
        &serde_json::to_string(&json!([
            {"type": "faction", "id": "api_faction", "name": "API Faction", "likes_u": 9, "respects_u": 5, "wealth": 1000},
            {"type": "npc_class", "id": "api_class", "name": "Guard", "job_description": "guard"},
            {"type": "npc", "id": "api_guard", "name_suffix": "Guard", "class": "api_class", "faction": "api_faction"}
        ]))
        .unwrap(),
    )
    .unwrap();
    w.enable_community(&community).unwrap();
    w.spawn_monster(Point { x: 2, y: 1 }, "mon_api_zombie")
        .unwrap();
    let npc_id = w.spawn_npc("api_guard", Point { x: 1, y: 2 }).unwrap();
    let slot = w.zombies[0].spawn_index;
    let npc_name = w.npc(npc_id).unwrap().name.clone();
    w.lua_monster_turn(slot, "mon_api_zombie");
    w.lua_npc_turn(npc_id, &npc_name);
    assert!(w.zombies[0].timers.script_owes);

    let snap = w.snapshot().unwrap();
    let saved_json = serde_json::to_string(&snap).unwrap();
    assert!(saved_json.contains("script_values"));
    assert!(saved_json.contains("script_owes"));
    let round_trip: crate::WorldSnapshot = serde_json::from_str(&saved_json).unwrap();

    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [".....", ".....", "...6.", ".....", "....."],
        "fill_ter": "t_floor",
        "furniture": {"6": "f_lua_console"}
    }))
    .unwrap();
    let mut restored = World::new(spec.build(data).unwrap(), Point { x: 2, y: 2 }).unwrap();
    restored.enable_wave(Wave::CURRENT).unwrap();
    let survivor = Survivor::new(data);
    restored.set_survivor(survivor).unwrap();
    restored
        .enable_training(&CharacterProfile::valley(survivor, 0))
        .unwrap();
    restored.enable_injuries().unwrap();
    restored.enable_combat().unwrap();
    restored.enable_needs().unwrap();
    restored.enable_disease_progression().unwrap();
    restored.enable_parasites().unwrap();
    restored.enable_mutations(&[]).unwrap();
    restored
        .enable_bionics(&["bio_power_storage"], 100_000)
        .unwrap();
    restored.enable_environment(Calendar::default(), 7).unwrap();
    restored.enable_radiation(0).unwrap();
    restored.enable_lua(&runtime).unwrap();
    restored.enable_community(&community).unwrap();
    restored
        .spawn_monster(Point { x: 2, y: 1 }, "mon_api_zombie")
        .unwrap();
    restored
        .restore_snapshot(&round_trip, |_| unreachable!("single zone"))
        .unwrap();
    let r_slot = restored.zombies[0].spawn_index;
    let r_npc_id = restored.npcs().next().unwrap().id;
    let r_npc_name = restored.npc(r_npc_id).unwrap().name.clone();
    restored.lua_monster_turn(r_slot, "mon_api_zombie");
    restored.lua_npc_turn(r_npc_id, &r_npc_name);
    let msgs: Vec<_> = restored.lua_messages().collect();
    assert_eq!(
        msgs,
        vec!["api_test_mod: mon:yes:-250", "api_test_mod: npc:guard"]
    );
}

/// What: verifies `game.mutation_functions[id].on_loss` runs with a live
/// character handle when a trait is lost after baseline initialization.
/// Why: covers the untested `on_loss` callback noted in `todo.md`.
/// How: grants `TEST_TRAIT`, initializes the baseline, revokes it via
/// `marloss_mutation`, calls `lua_sync_mutations`, and checks the log.
#[test]
fn mutation_on_loss_runs_with_live_handle() {
    let script = r#"
game.mutation_functions.TEST_TRAIT = {
    on_loss = function(p)
        gdebug.log_info("lost:" .. p.trait_id:str() .. ":" .. tostring(p.user:is_avatar()))
    end,
}
"#;
    let (_, mut w) = catalog_and_session("on_loss", Wave::CURRENT, script);
    w.marloss_mutation(crate::world::mutations::MarlossOp::Grant(
        "TEST_TRAIT".into(),
    ));
    w.lua_trait_baseline();
    w.marloss_mutation(crate::world::mutations::MarlossOp::Revoke(
        "TEST_TRAIT".into(),
    ));
    w.lua_sync_mutations();
    assert_eq!(
        w.lua_messages().collect::<Vec<_>>(),
        vec!["api_test_mod: lost:TEST_TRAIT:true"]
    );
}

fn fresh_world(
    data: &'static Catalog,
    wave: Wave,
    runtime: &crate::mods::LuaRuntime,
) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [".....", ".....", "...6.", ".....", "....."],
        "fill_ter": "t_floor",
        "furniture": {"6": "f_lua_console"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 2, y: 2 }).unwrap();
    w.enable_wave(wave).unwrap();
    let survivor = Survivor::new(data);
    w.set_survivor(survivor).unwrap();
    w.enable_training(&CharacterProfile::valley(survivor, 0))
        .unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w.enable_disease_progression().unwrap();
    w.enable_parasites().unwrap();
    w.enable_mutations(&[]).unwrap();
    w.enable_bionics(&["bio_power_storage"], 100_000).unwrap();
    w.enable_environment(Calendar::default(), 7).unwrap();
    w.enable_radiation(0).unwrap();
    w.enable_lua(runtime).unwrap();
    w
}

/// What: verifies `set_mutation("QUICK")` and `unset_mutation("QUICK")`
/// survive snapshot save/resume when `gates::LUA_LIVE_API` is open, while
/// closed-gate (`0.209.0`) snapshots reject non-Marloss mutation entries.
/// Why: catches non-Marloss mutations written through `marloss_mutation` being
/// rejected by `valid_marloss` on reload.
/// How: grants `QUICK` via Lua, saves/restores, revokes `QUICK`, saves/restores,
/// and injects `QUICK` into a `0.209.0` snapshot.
#[test]
fn set_mutation_and_unset_mutation_round_trip_and_gate() {
    let script = r#"
game.add_hook("on_character_wake_up", function(p)
    local q = MutationBranchId.new("QUICK")
    if p.char:has_trait(q) then
        p.char:unset_mutation(q)
    else
        p.char:set_mutation(q)
    end
end)
"#;
    let (data, runtime, mut w) = catalog_with_runtime("mut_rt", Wave::CURRENT, script);
    w.lua_on_wake_up();
    assert!(w.has_mutation("QUICK"));
    let snap1: crate::WorldSnapshot =
        serde_json::from_str(&serde_json::to_string(&w.snapshot().unwrap()).unwrap()).unwrap();
    let mut r1 = fresh_world(data, Wave::CURRENT, &runtime);
    r1.restore_snapshot(&snap1, |_| unreachable!("single zone"))
        .unwrap();
    assert!(r1.has_mutation("QUICK"));

    r1.lua_on_wake_up();
    assert!(!r1.has_mutation("QUICK"));
    let snap2: crate::WorldSnapshot =
        serde_json::from_str(&serde_json::to_string(&r1.snapshot().unwrap()).unwrap()).unwrap();
    let mut r2 = fresh_world(data, Wave::CURRENT, &runtime);
    r2.restore_snapshot(&snap2, |_| unreachable!("single zone"))
        .unwrap();
    assert!(!r2.has_mutation("QUICK"));

    let (old_data, old_rt, old_w) =
        catalog_with_runtime("mut_old", Wave::of_release("0.209.0").unwrap(), script);
    let mut old_json = serde_json::to_value(old_w.snapshot().unwrap()).unwrap();
    old_json["mutations"]["marloss"] = json!([{"at": 0, "op": {"grant": "QUICK"}}]);
    let old_snap: crate::WorldSnapshot = serde_json::from_value(old_json).unwrap();
    let mut old_restored = fresh_world(old_data, Wave::of_release("0.209.0").unwrap(), &old_rt);
    assert!(old_restored
        .restore_snapshot(&old_snap, |_| unreachable!("single zone"))
        .is_err());
}

/// What: verifies restore rejects tampered `script_values` (size, empty/control/
/// oversized keys, oversized values), tampered `script_owes` (`move_debt == 0` or
/// `u64::MAX`), and any `script_values`/`script_owes` on closed-gate saves.
/// Why: matches `set_value` bounds on reload and prevents old-save leaks.
/// How: patches serialized monster, carrier-contained, and NPC JSON fields and
/// asserts `restore_snapshot` returns `Err`.
#[test]
fn tampered_and_closed_gate_script_state_is_rejected() {
    let script = r#"
game.add_hook("on_monster_do_turn", function(p)
    p.monster:set_value("seen", "yes")
    p.monster:mod_moves(-250)
end)
game.add_hook("on_npc_do_turn", function(p)
    p.npc:set_value("note", "guard")
end)
"#;
    let community = crate::world::community::CommunityCatalog::from_json(
        &serde_json::to_string(&json!([
            {"type": "faction", "id": "api_faction", "name": "API Faction", "likes_u": 9, "respects_u": 5, "wealth": 1000},
            {"type": "npc_class", "id": "api_class", "name": "Guard", "job_description": "guard"},
            {"type": "npc", "id": "api_guard", "name_suffix": "Guard", "class": "api_class", "faction": "api_faction"}
        ]))
        .unwrap(),
    )
    .unwrap();
    let (data, runtime, mut w) = catalog_with_runtime("tamper_src", Wave::CURRENT, script);
    w.enable_community(&community).unwrap();
    w.spawn_monster(Point { x: 2, y: 1 }, "mon_api_zombie")
        .unwrap();
    let npc_id = w.spawn_npc("api_guard", Point { x: 1, y: 2 }).unwrap();
    let slot = w.zombies[0].spawn_index;
    let npc_name = w.npc(npc_id).unwrap().name.clone();
    w.lua_monster_turn(slot, "mon_api_zombie");
    w.lua_npc_turn(npc_id, &npc_name);
    let base = serde_json::to_value(w.snapshot().unwrap()).unwrap();

    let try_load = |val: serde_json::Value| {
        let snap: crate::WorldSnapshot = serde_json::from_value(val).unwrap();
        let mut r = fresh_world(data, Wave::CURRENT, &runtime);
        r.enable_community(&community).unwrap();
        r.spawn_monster(Point { x: 2, y: 1 }, "mon_api_zombie")
            .unwrap();
        r.restore_snapshot(&snap, |_| unreachable!("single zone"))
    };

    let many: serde_json::Map<String, serde_json::Value> =
        (0..65).map(|i| (format!("k{i}"), json!("v"))).collect();
    for bad_values in [
        serde_json::Value::Object(many.clone()),
        json!({"": "v"}),
        json!({"bad\nkey": "v"}),
        json!({ "a".repeat(129): "v" }),
        json!({"k": "v".repeat(2049)}),
    ] {
        let mut v = base.clone();
        v["zones"][0]["monsters"][0]["timers"]["script_values"] = bad_values.clone();
        assert!(
            try_load(v).is_err(),
            "accepted bad monster values: {bad_values}"
        );

        let mut nv = base.clone();
        nv["community"]["npcs"][0]["script_values"] = bad_values.clone();
        assert!(
            try_load(nv).is_err(),
            "accepted bad NPC values: {bad_values}"
        );
    }

    let mut zero_debt = base.clone();
    zero_debt["zones"][0]["monsters"][0]["timers"]["pet_push_debt"] = json!(0);
    assert!(
        try_load(zero_debt).is_err(),
        "accepted script_owes with zero debt"
    );

    let mut huge_debt = base.clone();
    huge_debt["zones"][0]["monsters"][0]["timers"]["pet_push_debt"] = json!(u64::MAX);
    assert!(
        try_load(huge_debt).is_err(),
        "accepted script_owes with u64::MAX"
    );

    let (old_data, old_rt, mut old_w) =
        catalog_with_runtime("tamper_old", Wave::of_release("0.209.0").unwrap(), script);
    old_w.enable_community(&community).unwrap();
    old_w
        .spawn_monster(Point { x: 2, y: 1 }, "mon_api_zombie")
        .unwrap();
    old_w.spawn_npc("api_guard", Point { x: 1, y: 2 }).unwrap();
    let old_base = serde_json::to_value(old_w.snapshot().unwrap()).unwrap();
    let try_old = |val: serde_json::Value| {
        let snap: crate::WorldSnapshot = serde_json::from_value(val).unwrap();
        let mut r = fresh_world(old_data, Wave::of_release("0.209.0").unwrap(), &old_rt);
        r.enable_community(&community).unwrap();
        r.spawn_monster(Point { x: 2, y: 1 }, "mon_api_zombie")
            .unwrap();
        r.restore_snapshot(&snap, |_| unreachable!("single zone"))
    };
    let default_timers = |extra: &[(&str, serde_json::Value)]| {
        let mut t = serde_json::to_value(crate::world::tactics::Timers::default()).unwrap();
        for (k, v) in extra {
            t[*k] = v.clone();
        }
        t
    };
    let mut om = old_base.clone();
    om["zones"][0]["monsters"][0]["timers"] =
        default_timers(&[("script_values", json!({"a": "b"}))]);
    assert!(try_old(om).is_err());
    let mut oo = old_base.clone();
    oo["zones"][0]["monsters"][0]["timers"] =
        default_timers(&[("script_owes", json!(true)), ("pet_push_debt", json!(100))]);
    assert!(try_old(oo).is_err());
    let mut on = old_base.clone();
    on["community"]["npcs"][0]["script_values"] = json!({"a": "b"});
    assert!(try_old(on).is_err());

    let mut contained = old_base;
    let mut actor = contained["zones"][0]["monsters"][0].clone();
    actor["slot"] = json!(99);
    actor["timers"] = default_timers(&[("script_values", json!({"a": "b"}))]);
    contained["zones"][0]["contained"] = json!([{"carrier": 1, "caught_at": 0, "actor": actor}]);
    assert!(try_old(contained).is_err());
}

/// What: verifies BN parity fixes for `Item:has_use(id)`, `Creature:apply_damage`
/// with `bp_null` on monsters, `Character:vomit()` clearing drugs, `in_species`/
/// `get_speed_base` fallback when `definition` is `None`, and `Item:convert`
/// safety guards plus save/resume.
/// Why: matches BN C++ semantics and prevents `Item:convert` save corruption.
/// How: fires live hooks on real items, monsters, and the survivor, asserting
/// exact values, refused conversions, and round-trip snapshot reload.
#[test]
fn bn_parity_has_use_apply_damage_vomit_species_speed_and_convert() {
    let script = r#"
game.add_hook("on_character_wield", function(p)
    local it = p.item
    local id = it:get_type():str()
    if id == "heavy_club" then
        assert(it:has_use("TEST_USE"))
        assert(not it:has_use("OTHER_USE"))
        gdebug.log_info("use_ok")
    elseif id == "weak_stick" then
        if it:has_var("convert_ok") then
            it:convert(ItypeId.new("heavy_club"))
            assert(it:get_type():str() == "heavy_club")
            gdebug.log_info("converted")
        else
            it:convert(ItypeId.new("heavy_club"))
            gdebug.log_info("unexpected_convert_fuse")
        end
    elseif id == "pebble" then
        it:convert(ItypeId.new("weak_stick"))
        gdebug.log_info("unexpected_convert_stack")
    end
end)
game.add_hook("on_monster_do_turn", function(p)
    assert(p.monster:in_species(SpeciesTypeId.new("ZOMBIE")))
    assert(p.monster:get_speed_base() == 100)
    local before = p.monster:get_hp()
    p.monster:apply_damage(gapi.get_avatar(), BodyPartTypeId.new("bp_null"), 5)
    assert(p.monster:get_hp() == before - 5)
    gdebug.log_info("mon_ok")
end)
game.add_hook("on_character_wake_up", function(p)
    local before = p.char:get_effect_dur(EffectTypeId.new("drunk")):to_seconds()
    p.char:vomit()
    local after = p.char:get_effect_dur(EffectTypeId.new("drunk")):to_seconds()
    assert(after < before)
    gdebug.log_info("vomit_ok")
end)
"#;
    let (data, runtime, mut w) = catalog_with_runtime("parity", Wave::CURRENT, script);
    let club = w
        .insert_items(data.item_kind("heavy_club").unwrap(), 1, None)
        .unwrap();
    w.lua_on_wield(club);

    let stick = w
        .insert_items(data.item_kind("weak_stick").unwrap(), 1, None)
        .unwrap();
    w.update_item_state(stick, |s| {
        s.vars.insert("convert_ok".into(), "1".into());
    })
    .unwrap();
    w.lua_on_wield(stick);
    assert_eq!(w.item_id(w.instance(stick).unwrap().kind), "heavy_club");

    let fused = w
        .insert_items(data.item_kind("weak_stick").unwrap(), 1, None)
        .unwrap();
    w.update_item_state(fused, |s| {
        s.fuse = Some(10);
    })
    .unwrap();
    w.lua_on_wield(fused);
    w.dismiss_item(fused);

    let pebble = w
        .insert_items(data.item_kind("pebble").unwrap(), 1, None)
        .unwrap();
    w.lua_on_wield(pebble);

    let snap: crate::WorldSnapshot =
        serde_json::from_str(&serde_json::to_string(&w.snapshot().unwrap()).unwrap()).unwrap();
    let mut restored = fresh_world(data, Wave::CURRENT, &runtime);
    restored
        .restore_snapshot(&snap, |_| unreachable!("single zone"))
        .unwrap();
    assert_eq!(
        restored.item_id(restored.instance(stick).unwrap().kind),
        "heavy_club"
    );

    w.spawn_monster(Point { x: 2, y: 1 }, "mon_api_zombie")
        .unwrap();
    w.zombies[0].definition = None;
    let slot = w.zombies[0].spawn_index;
    w.lua_monster_turn(slot, "mon_api_zombie");

    w.take_dose(crate::Dose {
        id: "drunk",
        seconds: 3600,
        part: None,
        intensity: 1,
    })
    .unwrap();
    w.lua_on_wake_up();

    let msgs: Vec<_> = w.lua_messages().collect();
    assert_eq!(msgs[0], "api_test_mod: use_ok");
    assert_eq!(msgs[1], "api_test_mod: converted");
    assert!(
        msgs[2].contains("cannot convert an item with a fuse"),
        "{msgs:?}"
    );
    assert!(
        msgs[3].contains("cannot convert between stackable and non-stackable items"),
        "{msgs:?}"
    );
    assert_eq!(msgs[4], "api_test_mod: mon_ok");
    assert_eq!(msgs[5], "api_test_mod: vomit_ok");
    assert_eq!(msgs.len(), 6);
}

/// What: verifies that a dispatch error occurring *after* `Live::call` returns
/// `Ok` (e.g., `storage.capture` failing on a non-string key) still rolls back
/// all prior `World` writes.
/// Why: catches partial mutations leaking when post-call persistence fails.
/// How: mutates pain in `on_character_wake_up` and writes an integer key to
/// `game.mod_storage.api_test_mod`, then asserts pain stayed unchanged.
#[test]
fn post_call_storage_failure_rolls_back_world() {
    let script = r#"
game.add_hook("on_character_wake_up", function(p)
    p.char:mod_pain(25)
    game.mod_storage.api_test_mod[1] = "bad"
end)
"#;
    let (_, mut w) = catalog_and_session("post_fail", Wave::CURRENT, script);
    let pain_before = w.injuries().unwrap().pain();
    w.lua_on_wake_up();
    assert_eq!(w.injuries().unwrap().pain(), pain_before);
    assert!(
        w.lua_messages()
            .any(|m| m.contains("Lua storage requires string keys")),
        "{:?}",
        w.lua_messages().collect::<Vec<_>>()
    );
}

/// What: verifies calling `monster:mod_moves(-1000000)` repeatedly clamps
/// cumulative `move_debt` to `MAX_SCRIPT_MOVE_DEBT` so snapshots stay loadable.
/// Why: per-call clamping alone lets 11+ calls exceed the restore ceiling.
/// How: fires `on_monster_do_turn` calling `mod_moves(-1000000)` 12 times, checks
/// the clamped debt, and round-trips through snapshot save/restore.
#[test]
fn repeated_mod_moves_clamps_to_max_debt_and_resumes() {
    let script = r#"
game.add_hook("on_monster_do_turn", function(p)
    for _ = 1, 12 do
        p.monster:mod_moves(-1000000)
    end
end)
"#;
    let (data, runtime, mut w) = catalog_with_runtime("debt_clamp", Wave::CURRENT, script);
    w.spawn_monster(Point { x: 2, y: 1 }, "mon_api_zombie")
        .unwrap();
    let slot = w.zombies[0].spawn_index;
    w.lua_monster_turn(slot, "mon_api_zombie");
    assert_eq!(
        w.zombies[0].move_debt_hundredths(),
        crate::world::tactics::MAX_SCRIPT_MOVE_DEBT
    );
    let snap: crate::WorldSnapshot =
        serde_json::from_str(&serde_json::to_string(&w.snapshot().unwrap()).unwrap()).unwrap();
    let mut restored = fresh_world(data, Wave::CURRENT, &runtime);
    restored
        .spawn_monster(Point { x: 2, y: 1 }, "mon_api_zombie")
        .unwrap();
    restored
        .restore_snapshot(&snap, |_| unreachable!("single zone"))
        .unwrap();
    assert_eq!(
        restored.zombies[0].move_debt_hundredths(),
        crate::world::tactics::MAX_SCRIPT_MOVE_DEBT
    );
}

/// What: verifies hallucination NPCs report `is_hallucination() == true` and
/// reject `set_value` writes instead of mutating saved `script_values`.
/// Why: `save.rs` forbids `script_values` on hallucination NPCs; writing them
/// through Lua would corrupt saves.
/// How: spawns a hallucination NPC in a `Wave::CURRENT` world, invokes
/// `on_npc_do_turn` to assert the flag and reject `set_value`, then confirms
/// snapshot save succeeds with empty `script_values`.
#[test]
fn hallucination_npc_reports_flag_and_blocks_script_values() {
    let script = r#"
game.add_hook("on_npc_do_turn", function(p)
    assert(p.npc:is_hallucination())
    gdebug.log_info("hallu:true")
    p.npc:set_value("k", "v")
end)
"#;
    let community = crate::world::community::CommunityCatalog::from_json(
        &serde_json::to_string(&json!([
            {"type": "faction", "id": "api_faction", "name": "API Faction", "likes_u": 9, "respects_u": 5, "wealth": 1000},
            {"type": "npc_class", "id": "api_class", "name": "Guard", "job_description": "guard"},
            {"type": "npc_class", "id": "NC_HALLU", "name": "Hallucination", "job_description": "hallucination"},
            {"type": "npc", "id": "api_guard", "name_suffix": "Guard", "class": "api_class", "faction": "api_faction"}
        ]))
        .unwrap(),
    )
    .unwrap();
    let (_, _, mut w) = catalog_with_runtime("hallu_npc", Wave::CURRENT, script);
    w.enable_community(&community).unwrap();
    let id = w.spawn_hallucination_npc(Point { x: 1, y: 2 }).unwrap();
    let name = w.npc(id).unwrap().name.clone();
    w.lua_npc_turn(id, &name);
    assert!(w.npc(id).unwrap().script_values.is_empty());
    assert!(
        w.lua_messages()
            .any(|m| m.contains("CRT does not support the Lua method Npc:set_value")),
        "{:?}",
        w.lua_messages().collect::<Vec<_>>()
    );
    assert!(w.snapshot().is_ok());
}

/// What: verifies monster `add_effect("stunned"|"downed", ...)` fails when
/// `advanced_tactics_enabled()` is false, and clamps durations above 255 s to
/// `elapsed_moves + 255 * MOVES_PER_TURN` when enabled.
/// Why: `world/tactics.rs` rejects stunned/downed timers without advanced
/// tactics or above the 255-second cap during snapshot restore.
/// How: invokes `on_monster_do_turn` once without advanced tactics (checking
/// error and zero timers), then enables tactics + advanced tactics, calls
/// `add_effect` with 999 s, checks exact clamping, and round-trips a snapshot.
#[test]
fn monster_add_effect_stun_and_down_require_advanced_tactics_and_clamp() {
    let script = r#"
game.add_hook("on_monster_do_turn", function(p)
    local dur = tonumber(p.monster:get_value("dur")) or 999
    p.monster:add_effect(EffectTypeId.new("stunned"), TimeDuration.from_seconds(dur))
    p.monster:add_effect(EffectTypeId.new("downed"), TimeDuration.from_seconds(dur))
end)
"#;
    let (data, runtime, mut w) = catalog_with_runtime("mon_stun_clamp", Wave::CURRENT, script);
    w.spawn_monster(Point { x: 2, y: 1 }, "mon_api_zombie")
        .unwrap();
    let slot = w.zombies[0].spawn_index;
    w.lua_monster_turn(slot, "mon_api_zombie");
    assert_eq!(w.zombies[0].timers.stunned_until, 0);
    assert_eq!(w.zombies[0].timers.down_until, 0);
    assert!(
        w.lua_messages()
            .any(|m| m.contains("CRT does not support the Lua method Monster:add_effect")),
        "{:?}",
        w.lua_messages().collect::<Vec<_>>()
    );

    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.elapsed_moves = 500;
    w.zombies[0]
        .timers
        .script_values
        .insert("dur".into(), "0".into());
    w.lua_monster_turn(slot, "mon_api_zombie");
    assert_eq!(w.zombies[0].timers.stunned_until, 0);
    assert_eq!(w.zombies[0].timers.down_until, 0);

    w.zombies[0].timers.script_values.clear();
    w.lua_monster_turn(slot, "mon_api_zombie");
    let expected = w.elapsed_moves + 255 * crate::MOVES_PER_TURN as u64;
    assert_eq!(w.zombies[0].timers.stunned_until, expected);
    assert_eq!(w.zombies[0].timers.down_until, expected);

    let snap: crate::WorldSnapshot =
        serde_json::from_str(&serde_json::to_string(&w.snapshot().unwrap()).unwrap()).unwrap();
    let mut restored = fresh_world(data, Wave::CURRENT, &runtime);
    restored.enable_monster_tactics().unwrap();
    restored.enable_advanced_tactics().unwrap();
    restored
        .spawn_monster(Point { x: 2, y: 1 }, "mon_api_zombie")
        .unwrap();
    restored
        .restore_snapshot(&snap, |_| unreachable!("single zone"))
        .unwrap();
    assert_eq!(restored.zombies[0].timers.stunned_until, expected);
    assert_eq!(restored.zombies[0].timers.down_until, expected);
}
