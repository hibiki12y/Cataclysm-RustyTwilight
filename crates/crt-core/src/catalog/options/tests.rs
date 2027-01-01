use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::json;

use super::*;
use crate::{mods::ModIndex, Action, Catalog, MapSpec, Point, Survivor, World};

/// A small data tree with one core and a few mods, removed after the test.
struct Pack(PathBuf);

impl Pack {
    /// Each entry holds a mod id and its rows. The first one is the core.
    fn new(mods: &[(&str, Value)]) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "crt-options-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        for (i, (id, rows)) in mods.iter().enumerate() {
            let root = dir.join(id);
            fs::create_dir_all(&root).unwrap();
            let mut all = vec![json!({"type":"MOD_INFO","id":id,"name":id,"core":i == 0,
                "dependencies": if i == 0 { json!([]) } else { json!([mods[0].0]) }})];
            if i == 0 {
                all.push(
                    json!({"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2}),
                );
            }
            all.extend(rows.as_array().unwrap().iter().cloned());
            fs::write(root.join("modinfo.json"), json!(all).to_string()).unwrap();
        }
        Self(dir)
    }

    fn load(&self, ids: &[&str]) -> Result<Catalog> {
        ModIndex::discover(&self.0)?
            .resolve(ids)?
            .load_for_mission()
    }
}

impl Drop for Pack {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn row(name: &str, stype: &str, value: Value) -> Value {
    json!({"type":"EXTERNAL_OPTION","name":name,"stype":stype,"value":value})
}

fn names(data: &Catalog, scripts: &[&str]) -> Vec<String> {
    let scripts = scripts
        .iter()
        .map(|id| (*id).to_owned())
        .collect::<Vec<_>>();
    data.options()
        .without_effect(&scripts)
        .map(|(name, _)| name.to_owned())
        .collect()
}

fn small(rows: &[Value]) -> Result<Catalog> {
    let mut all =
        vec![json!({"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2})];
    all.extend(rows.iter().cloned());
    Catalog::from_json(&json!(all).to_string())
}

/// The sidebar follows the last mod's boolean. Start without a declaration,
/// then override it both ways so neither mod order produces a false warning.
#[test]
fn always_show_mana_follows_the_last_boolean_override() {
    let name = "ALWAYS_SHOW_MANA";
    let pack = Pack::new(&[
        ("core", json!([])),
        ("on", json!([row(name, "bool", json!(true))])),
        ("off", json!([row(name, "bool", json!(false))])),
    ]);
    for (ids, expected) in [
        (&["core"][..], None),
        (&["on"], Some(true)),
        (&["on", "off"], Some(false)),
        (&["off", "on"], Some(true)),
    ] {
        let data = pack.load(ids).unwrap();
        assert_eq!(data.options().bool(name), expected);
        assert!(names(&data, &[]).is_empty(), "{ids:?}");
    }
}

/// All four types are found by name. A lookup with the wrong type finds
/// nothing. A row whose value contradicts its stype is left out and named,
/// and the fraction of a whole number is cut toward zero as in BN.
#[test]
fn each_type_is_found_by_name() {
    let data = small(&[
        row("A", "bool", json!(true)),
        row("B", "int", json!(-7)),
        row("C", "float", json!(1.5)),
        row("D", "string", json!("text")),
        row("D", "string", json!("last")),
    ])
    .unwrap();
    let options = data.options();
    assert_eq!(options.bool("A"), Some(true));
    assert_eq!(
        (options.int("B"), options.number("B")),
        (Some(-7), Some(-7.0))
    );
    assert_eq!((options.int("C"), options.number("C")), (None, Some(1.5)));
    assert_eq!(options.text("D"), Some("last"));
    assert!(options.bool("B").is_none() && options.get("E").is_none());
    for (stype, value) in [
        ("bool", json!(1)),
        ("int", json!("1")),
        ("float", json!("1")),
        ("string", json!(null)),
        ("int_map", json!(1)),
    ] {
        let data = small(&[row("WRONG", stype, value)]).unwrap();
        assert!(data.options().get("WRONG").is_none(), "{stype}");
        assert!(data.options().ignored().eq(["WRONG"]), "{stype}");
    }
    let data = small(&[
        row("UP", "int", json!(200.5)),
        row("DOWN", "int", json!(-1.9)),
    ])
    .unwrap();
    assert_eq!(data.options().int("UP"), Some(200));
    assert_eq!(data.options().int("DOWN"), Some(-1));
    assert_eq!(data.options().ignored().count(), 0);
}

/// Load two mods in both orders. The later one must win for stamina, needs,
/// healing, guns and magic, although the first three readers used to refuse a
/// second row. Then save while the survivor recovers and resume with both
/// orders: only the same order may continue.
#[test]
fn the_last_mod_wins_and_a_save_keeps_its_order() {
    let rows = |n: u32| {
        json!([
            row("PLAYER_MAX_STAMINA", "int", json!(1000 * n)),
            row("PLAYER_BASE_STAMINA_REGEN_RATE", "float", json!(n)),
            row("PLAYER_THIRST_RATE", "float", json!(n)),
            row("PLAYER_HEALING_RATE", "float", json!(n)),
            row("DISPERSION_PER_GUN_DAMAGE", "int", json!(n)),
            row("GUN_DISPERSION_DIVIDER", "float", json!(n)),
            row("MANA_REGEN_FLAT", "int", json!(n)),
        ])
    };
    let pack = Pack::new(&[("core", rows(9)), ("a", rows(3)), ("b", rows(5))]);
    let ab = pack.load(&["a", "b"]).unwrap();
    let ba = pack.load(&["b", "a"]).unwrap();
    for (data, n) in [(&ab, 5), (&ba, 3), (&pack.load(&["core"]).unwrap(), 9)] {
        assert_eq!(data.stamina_rules().maximum, 1000 * n);
        assert_eq!(data.stamina_rules().regen, n);
        assert_eq!(data.needs_rates().thirst, n as f32);
        assert_eq!(data.healing_rate, n as f32);
        assert_eq!(data.options().int("MANA_REGEN_FLAT"), Some(i64::from(n)));
    }
    assert_ne!(
        ab.magic_hash(|_| false).unwrap(),
        ba.magic_hash(|_| false).unwrap()
    );

    fn world(data: &Catalog) -> World<'_> {
        let map: MapSpec =
            serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
        let mut world = World::new(map.build(data).unwrap(), Point { x: 1, y: 0 }).unwrap();
        world
            .set_survivor(Survivor {
                stamina: 0,
                ..Survivor::new(data)
            })
            .unwrap();
        world
    }
    let stamina = |w: &World| w.survivor().unwrap().stamina;
    let mut game = world(&ab);
    game.apply(Action::Wait);
    assert_eq!(stamina(&game), 5);
    let saved = game.snapshot().unwrap();
    let mut resumed = world(&ab);
    resumed
        .restore_snapshot(&saved, |_| unreachable!())
        .unwrap();
    for w in [&mut game, &mut resumed] {
        w.apply(Action::Wait);
        assert_eq!(stamina(w), 10);
    }
    let error = world(&ba)
        .restore_snapshot(&saved, |_| unreachable!())
        .unwrap_err();
    assert!(error.to_string().contains("changed BN mod"), "{error:#}");

    // Wave 14+: same mods in the same order survive a changed content hash
    // without scripts, while a reversed mod order is still rejected.
    fn wave_world(data: &Catalog, wave: crate::Wave) -> World<'_> {
        let mut w = world(data);
        w.enable_wave(wave).unwrap();
        w
    }
    let mut wave14 = wave_world(&ab, crate::Wave::CURRENT);
    wave14.apply(Action::Wait);
    let snap14 = wave14.snapshot().unwrap();
    let mut edited = serde_json::to_value(&snap14).unwrap();
    edited["mods"] = json!(ab.mod_hash().unwrap() ^ 1);
    let edited: crate::WorldSnapshot = serde_json::from_value(edited).unwrap();
    wave_world(&ab, crate::Wave::CURRENT)
        .restore_snapshot(&edited, |_| unreachable!())
        .unwrap();
    let order_err = wave_world(&ba, crate::Wave::CURRENT)
        .restore_snapshot(&edited, |_| unreachable!())
        .unwrap_err();
    assert!(
        order_err.to_string().contains("changed BN mod"),
        "{order_err:#}"
    );
    let mut wave13 = wave_world(&ab, crate::Wave::of_release("0.220.0").unwrap());
    wave13.apply(Action::Wait);
    let snap13 = wave13.snapshot().unwrap();
    let json13 = serde_json::to_value(&snap13).unwrap();
    assert!(json13.get("mod_order").is_none(), "{json13}");
}

/// The type that the reader of an option in `ONCE` expects.
fn declared(name: &str) -> &'static str {
    match name {
        "GUN_DISPERSION_DIVIDER"
        | "PLAYER_BASE_STAMINA_REGEN_RATE"
        | "PLAYER_FATIGUE_RATE"
        | "PLAYER_HUNGER_RATE"
        | "PLAYER_THIRST_RATE" => "float",
        _ => "int",
    }
}

/// Two rows in one mod stay an error for the options that always refused them.
#[test]
fn ambiguous_rows_in_one_mod_are_refused() {
    for name in ONCE {
        let stype = declared(name);
        let valid = row(name, stype, json!(3));
        small(std::slice::from_ref(&valid)).unwrap();
        let pack = Pack::new(&[("core", json!([])), ("a", json!([valid, valid]))]);
        let error = format!("{:#}", pack.load(&["a"]).unwrap_err());
        assert!(
            error.contains(&format!("duplicate EXTERNAL_OPTION {name}")),
            "{error}"
        );
        assert!(error.contains("mod a: "), "{error}");
        assert!(error.contains("modinfo.json: entry 3: "), "{error}");
    }
}

/// Earlier releases ignored options without a reader and took the healing
/// rate, the magic options and the training speed by their value alone. Rows
/// that BN would refuse must therefore load and keep that meaning, so that a
/// campaign with such a mod can resume.
#[test]
fn loosely_typed_rows_keep_their_earlier_meaning() {
    let untyped =
        |name: &str, value: Value| json!({"type":"EXTERNAL_OPTION","name":name,"value":value});
    let pack = Pack::new(&[
        (
            "core",
            json!([
                row("MAX_HARVEST_COUNT", "int", json!(12)),
                row("NO_FAULTS", "bool", json!(false)),
                row("PLAYER_HEALING_RATE", "float", json!(0.0002)),
                row("MANA_REGEN_FLAT", "int", json!(100)),
            ]),
        ),
        (
            "a",
            json!([
                row("MAX_HARVEST_COUNT", "float", json!(20.0)),
                row("VEHICLE_LOCKS", "int", json!(0)),
                untyped("NO_FAULTS", json!(true)),
                {"type":"EXTERNAL_OPTION","stype":"bool","value":true},
                row("PLAYER_HEALING_RATE", "int", json!(0.5)),
                row("MANA_REGEN_FLAT", "float", json!(50)),
                untyped("MANA_REGEN_IS_FLAT", json!(true)),
                row("SKILL_TRAINING_SPEED", "int", json!(0)),
            ]),
        ),
        (
            "b",
            json!([row("SKILL_TRAINING_SPEED", "float", json!("0"))]),
        ),
    ]);
    let data = pack.load(&["a"]).unwrap();
    let options = data.options();
    assert!(options
        .ignored()
        .eq(["MAX_HARVEST_COUNT", "NO_FAULTS", "VEHICLE_LOCKS"]));
    assert_eq!(options.int("MAX_HARVEST_COUNT"), Some(12));
    assert_eq!(options.bool("NO_FAULTS"), Some(false));
    assert_eq!(data.healing_rate, 0.5);
    assert_eq!(options.number("PLAYER_HEALING_RATE"), Some(0.5));
    assert_eq!(options.int("MANA_REGEN_FLAT"), Some(50));
    let typed = small(&[
        row("MANA_REGEN_FLAT", "int", json!(50)),
        row("MANA_REGEN_IS_FLAT", "bool", json!(true)),
    ])
    .unwrap();
    assert_eq!(
        data.magic_hash(|_| true).unwrap(),
        typed.magic_hash(|_| true).unwrap()
    );
    assert_eq!(options.number("SKILL_TRAINING_SPEED"), Some(0.0));
    #[cfg(feature = "lua")]
    assert!(data.no_practice);
    // An unreadable speed in a later mod switches training on again.
    let data = pack.load(&["a", "b"]).unwrap();
    assert!(data.options().get("SKILL_TRAINING_SPEED").is_none());
    #[cfg(feature = "lua")]
    assert!(!data.no_practice);
}

/// A number that a rule cannot use stops the load. The message must lead a
/// player with several mods to the mod, the file and the entry.
#[test]
fn a_refused_value_names_its_mod_and_entry() {
    for (name, stype, value) in [
        ("PLAYER_HEALING_RATE", "float", json!(-1)),
        ("PLAYER_MAX_STAMINA", "int", json!(0)),
        ("MIN_MOVE_COST", "int", json!(65536)),
        ("PLAYER_THIRST_RATE", "float", json!(-1)),
        ("GUN_DISPERSION_DIVIDER", "float", json!(0)),
        ("MANA_REGEN_HOURS_RATE", "int", json!(0)),
    ] {
        let bad = json!([
            row("NO_FAULTS", "bool", json!(true)),
            row(name, stype, value)
        ]);
        let pack = Pack::new(&[("core", json!([])), ("good", json!([])), ("bad", bad)]);
        let error = pack.load(&["good", "bad"]).unwrap_err();
        // A client reads the same facts without the text.
        let misfit = error.downcast_ref::<OptionMisfit>().unwrap();
        assert_eq!((&*misfit.name, misfit.entry), (name, 3));
        assert_eq!(misfit.mod_id.as_deref(), Some("bad"));
        assert!(matches!(misfit.fault, OptionFault::Value(_)), "{name}");
        let error = format!("{error:#}");
        assert!(error.contains("mod bad: "), "{name}: {error}");
        assert!(error.contains("modinfo.json: entry 3: "), "{name}: {error}");
    }
}

/// Stamina, needs and guns check the declared type of their options. A row
/// with another type or with text in place of a number stops the load. The
/// message must name the option and say what is wrong with it: `duplicate`
/// would send the player to look for a second row that does not exist.
#[test]
fn a_wrong_type_of_a_rule_is_named_as_such() {
    for name in ONCE {
        let stype = declared(name);
        for (row, reason) in [
            (
                row(name, "string", json!("fast")),
                format!("{name} expected stype {stype}"),
            ),
            (row(name, stype, json!("fast")), format!("{name} expected ")),
        ] {
            let pack = Pack::new(&[("core", json!([])), ("a", json!([row]))]);
            let error = format!("{:#}", pack.load(&["a"]).unwrap_err());
            assert!(error.contains(&reason), "{error}");
            assert!(!error.contains("duplicate"), "{error}");
        }
    }
    // Earlier releases ignored these, so a wrong row must not stop them.
    let lenient = [
        "ALWAYS_SHOW_MANA",
        "BALANCED_MUTATIONS",
        "CBM_SLOTS_ENABLED",
        "DISABLE_ROBOT_RESPONSE",
        "FUNGUS_ADVANCED_CREATURES_THRESHOLD",
        "FUNGUS_SPORE_CHANCE",
        "FUNGUS_SPORE_CREATURES_THRESHOLD",
        "FUNGUS_SPREAD_ON_FLAT_TILES_ALLOWED",
        "MANUAL_BIONIC_INSTALLATION",
        "MON_FUNGALOID_YOUNG_ALLOWED",
        "MON_FUNGALOID_YOUNG_SPAWN_BASE_RATE",
        "MON_FUNGALOID_YOUNG_SPAWN_BUBBLE_CREATURES_DIVIDER",
        "NO_NPC_FOOD",
        "NO_VITAMINS",
        "NPC_HEALING_RATE",
        "PATHFINDING_ALPHA_DEFAULT",
        "PATHFINDING_DEFAULT_IS_OVERRIDE",
        "PATHFINDING_H_COEFF_DEFAULT",
        "PATHFINDING_MAX_F_COEFF_DEFAULT",
        "PATHFINDING_MAX_F_LIMIT_BASED_ON_MAX_DIST",
        "PATHFINDING_MOB_PRESENCE_PENALTY_DEFAULT",
        "PATHFINDING_RANGE_MULT",
        "RESTOCK_DELAY_MULT",
        "STATS_THROUGH_KILLS",
        "UNDERGROUND_TEMPERATURE_INFLUENCED_BY_SURFACE",
    ];
    for name in APPLIED.iter().filter(|name| !ONCE.contains(name)) {
        let loaded = small(&[row(name, "string", json!("fast"))]);
        if lenient.contains(name) {
            let options = loaded.unwrap();
            assert_eq!(options.options().bool(name), None);
            assert_eq!(options.options().number(name), None);
            continue;
        }
        let error = loaded.unwrap_err();
        assert!(format!("{error:#}").contains(name), "{error:#}");
    }
}

/// The core data has no row for the settings that BN declares in C++. A mod
/// that repeats their default changes nothing, so the notice must skip it.
#[test]
fn a_mod_that_repeats_a_built_in_default_is_not_reported() {
    let rows = |locks: bool, recoil: f64| {
        json!([
            row("VEHICLE_LOCKS", "bool", json!(locks)),
            row("VEHICLE_GUN_RECOIL_FACTOR", "float", json!(recoil)),
            row("SKILL_TRAINING_SPEED", "float", json!(1)),
        ])
    };
    let pack = Pack::new(&[
        ("core", json!([])),
        ("same", rows(true, 1.0)),
        ("other", rows(false, 100.0)),
    ]);
    assert!(names(&pack.load(&["same"]).unwrap(), &[]).is_empty());
    // CRT follows the locks, so only the recoil is without effect.
    let changed = ["VEHICLE_GUN_RECOIL_FACTOR"];
    let other = pack.load(&["same", "other"]).unwrap();
    assert_eq!(names(&other, &[]), changed);
}

/// Start-only settings take effect at character creation. Verify both
/// the installed options and the remaining unsupported city-size changes.
#[test]
fn creation_rules_are_only_reported_if_they_do_not_apply() {
    let pack = Pack::new(&[
        ("core", json!([])),
        (
            "starting",
            json!([
                row("BLACK_ROAD", "bool", json!(true)),
                row("STATIC_NPC", "bool", json!(false)),
                row("STARTING_NPC", "string", json!("never")),
                row("CITY_SIZE", "int", json!(0)),
                row("CITY_SPACING", "int", json!(6)),
                row("SPECIALS_SPACING", "int", json!(-1)),
                row("SPECIALS_DENSITY", "float", json!(0.75)),
                row("DISTANCE_INITIAL_VISIBILITY", "int", json!(20)),
                row("CIRCLEDIST", "bool", json!(false)),
                row("CHARACTER_POINT_POOLS", "string", json!("multi_pool")),
                row("ENFORCE_PROFESSION_AGE_RANGE", "bool", json!(false)),
                row("INITIAL_STAT_POINTS", "int", json!(4)),
                row("INITIAL_TRAIT_POINTS", "int", json!(2)),
                row("INITIAL_SKILL_POINTS", "int", json!(3)),
                row("MAX_TRAIT_POINTS", "int", json!(5)),
            ]),
        ),
        (
            "changed",
            json!([
                row("CITY_SIZE", "int", json!(3)),
                row("DISTANCE_INITIAL_VISIBILITY", "int", json!(2)),
                row("MAX_TRAIT_POINTS", "int", json!(-1)),
                row("STARTING_NPC", "string", json!("sometimes")),
                row("CHARACTER_POINT_POOLS", "string", json!("unknown")),
            ]),
        ),
    ]);
    let data = pack.load(&["starting"]).unwrap();
    assert!(names(&data, &[]).is_empty());
    assert_eq!(data.options().initial_visibility(), 20);
    let rules = crate::character::CreationRules::from_catalog(&data);
    assert!(!rules.enforce_profession_age && !rules.single_pool && !rules.freeform);
    assert_eq!(
        [
            rules.initial.stats,
            rules.initial.traits,
            rules.initial.skills,
            rules.trait_limit
        ],
        [4, 2, 3, 5]
    );
    let changed = pack.load(&["starting", "changed"]).unwrap();
    assert_eq!(changed.options().initial_visibility(), 3);
    assert_eq!(
        names(&changed, &[]),
        ["DISTANCE_INITIAL_VISIBILITY", "MAX_TRAIT_POINTS"]
    );
    assert_eq!(
        crate::character::CreationRules::from_catalog(&changed).trait_limit,
        12
    );
    assert_eq!(changed.options().text("STARTING_NPC"), Some("never"));
    assert_eq!(
        changed.options().text("CHARACTER_POINT_POOLS"),
        Some("multi_pool")
    );
    assert!(changed.options().ignored().next().is_none());
}

/// The notice lists a changed option once, although two mods set it. It
/// leaves out core rows, unchanged values, options with a rule in CRT and
/// options that BN never reads.
#[test]
fn only_changed_options_without_a_rule_are_reported() {
    let pack = Pack::new(&[
        (
            "core",
            json!([
                row("NO_FAULTS", "bool", json!(false)),
                row("MAX_HARVEST_COUNT", "int", json!(12)),
                row("CRAZY", "bool", json!(false)),
            ]),
        ),
        (
            "a",
            json!([
                row("NO_FAULTS", "bool", json!(true)),
                row("VEHICLE_GUN_RECOIL_FACTOR", "float", json!(2)),
                row("CRAZY", "bool", json!(true)),
                row("PLAYER_HUNGER_RATE", "float", json!(2)),
            ]),
        ),
        (
            "b",
            json!([
                row("NO_FAULTS", "bool", json!(true)),
                row("MAX_HARVEST_COUNT", "int", json!(12)),
            ]),
        ),
        ("c", json!([row("NO_FAULTS", "bool", json!(false))])),
    ]);
    assert!(names(&pack.load(&["core"]).unwrap(), &[]).is_empty());
    let data = pack.load(&["a", "b"]).unwrap();
    assert_eq!(
        names(&data, &[]),
        ["NO_FAULTS", "VEHICLE_GUN_RECOIL_FACTOR"]
    );
    let option = data.options().get("NO_FAULTS").unwrap();
    assert_eq!(option.mod_id.as_deref(), Some("b"));
    assert_eq!(option.default, Some(OptionValue::Bool(false)));
    // The last mod restores the core value, so nothing is left to report.
    assert_eq!(
        names(&pack.load(&["a", "c"]).unwrap(), &[]),
        ["VEHICLE_GUN_RECOIL_FACTOR"]
    );
}

/// Training can only be switched off, and only by a mod whose scripts run.
/// Any other speed or a data-only mod needs the notice.
#[test]
fn training_speed_counts_only_with_its_script() {
    let speed = |n: f64| json!([row("SKILL_TRAINING_SPEED", "float", json!(n))]);
    let pack = Pack::new(&[
        ("core", json!([])),
        ("off", speed(0.0)),
        ("half", speed(0.5)),
    ]);
    let off = pack.load(&["off"]).unwrap();
    assert_eq!(names(&off, &[]), ["SKILL_TRAINING_SPEED"]);
    assert_eq!(names(&off, &["off"]).is_empty(), cfg!(feature = "lua"));
    let half = pack.load(&["half"]).unwrap();
    assert_eq!(names(&half, &["half"]), ["SKILL_TRAINING_SPEED"]);
}

/// Settings of a BN world arrive as text and join a copy of the same list.
/// A row in the data keeps its rank, and the notice compares a setting with
/// its default.
#[test]
fn world_settings_rank_below_the_data() {
    let data = small(&[row("VEHICLE_LOCKS", "bool", json!(false))]).unwrap();
    let mut options = data.options().clone();
    let mut set = |name: &str, text: &str, default: OptionValue| {
        let value = default.parse(text).unwrap();
        options.set_world(name, value, default)
    };
    assert!(!set("VEHICLE_LOCKS", "true", OptionValue::Bool(true)));
    assert!(set("ETERNAL_SEASON", "true", OptionValue::Bool(false)));
    assert!(set("ROT_RATE", "100", OptionValue::Int(100)));
    assert!(set("ROT_RATE", "50%", OptionValue::Int(100)));
    assert!(set("ITEM_SPAWNRATE", "1.00", OptionValue::Float(1.0)));
    assert!(set("WORLD_END", "keep", OptionValue::Text("reset".into())));
    assert_eq!(options.bool("VEHICLE_LOCKS"), Some(false));
    assert_eq!(options.bool("ETERNAL_SEASON"), Some(true));
    assert_eq!(options.int("ROT_RATE"), Some(50));
    assert_eq!(options.text("WORLD_END"), Some("keep"));
    let changed = options.without_effect(&[]).map(|(name, _)| name);
    assert!(changed.eq(["ETERNAL_SEASON", "ROT_RATE", "WORLD_END"]));
    assert!(data.options().get("ROT_RATE").is_none());
    for (kind, text) in [
        (OptionValue::Int(1), "many"),
        (OptionValue::Int(1), "50%%"),
        (OptionValue::Float(1.0), "NaN"),
    ] {
        assert!(kind.parse(text).is_err());
    }
}

/// The shipped data must keep the numbers that campaigns of 0.207.0 play by,
/// with and without a mod that touches other options. Real mods must be
/// reported by name.
#[test]
fn shipped_data_keeps_its_rules_and_real_mods_are_reported() {
    let index =
        ModIndex::discover(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods")).unwrap();
    let load = |ids: &[&str]| {
        index
            .resolve_existing(ids)
            .unwrap()
            .load_for_mission()
            .unwrap()
    };
    let core = load(&["bn"]);
    let modded = load(&["pathfinding_stockfish", "gunchair", "novitamins"]);
    for data in [&core, &modded] {
        let rules = data.stamina_rules();
        assert_eq!(
            [
                rules.maximum,
                rules.regen,
                rules.walk_burn,
                rules.min_move_cost
            ],
            [10_000, 20, 15, 20]
        );
        let needs = data.needs_rates();
        assert_eq!([needs.hunger, needs.thirst, needs.fatigue], [1.0; 3]);
        assert_eq!(data.healing_rate, 0.0002);
        assert_eq!(data.options().number("GUN_DISPERSION_DIVIDER"), Some(18.0));
    }
    assert_eq!(
        core.magic_hash(|_| true).unwrap(),
        modded.magic_hash(|_| true).unwrap()
    );
    assert!(names(&core, &[]).is_empty());
    assert_eq!(names(&modded, &[]), ["VEHICLE_GUN_RECOIL_FACTOR"]);
}

/// The amounts of map items read the global rate and one rate for each item
/// category, also for a category that a mod adds. A changed rate must not be
/// reported as an option without effect.
#[test]
fn item_spawn_rates_take_effect() {
    let data = small(&[
        row("ITEM_SPAWNRATE", "float", json!(0.5)),
        row("SPAWN_RATE_food", "float", json!(2.0)),
        row("SPAWN_RATE_arcane_components", "float", json!(3.0)),
        row("MONSTER_SPEED", "string_input", json!("90%")),
    ])
    .unwrap();
    let left = names(&data, &[]);
    assert!(left.iter().all(|name| !name.contains("SPAWN")), "{left:?}");
}

/// Checks: loading `stats_through_kills` does not report `STATS_THROUGH_KILLS`
/// as an option without effect. Why: new campaigns read this option to enable
/// BN stat growth on kills. How: load the shipped mod and inspect `without_effect`.
#[test]
fn stats_through_kills_mod_option_is_reported_as_applied() {
    let index =
        ModIndex::discover(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods")).unwrap();
    let data = index
        .resolve_existing(&["stats_through_kills"])
        .unwrap()
        .load_for_mission()
        .unwrap();
    assert_eq!(data.options().bool("STATS_THROUGH_KILLS"), Some(true));
    assert!(names(&data, &[]).is_empty(), "{:?}", names(&data, &[]));
}
