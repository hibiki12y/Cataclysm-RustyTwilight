//! Drive the installed command interface, including its behavior without a TTY.

use std::process::{Command, Output};

use serde_json::{json, Value};

const ROUTE: &str = "dd wwwww wwwww dddddd dddddd dddddd";
const PRISON: &str = "prison_1_b_9_hidden";

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_crt"))
        .args(args)
        .output()
        .expect("start crt")
}

fn success(args: &[&str]) -> String {
    let output = run(args);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn replay(keys: &str) -> Value {
    // The scenario only needs this subset. Keep repeated runs cheap in debug builds.
    let output = success(&[
        "--data-dir",
        "../../data/json/furniture_and_terrain",
        "--replay",
        keys,
    ]);
    serde_json::from_str(&output).unwrap()
}

fn survival_replay(keys: &str) -> Value {
    serde_json::from_str(&success(&["--survival", "--replay", keys])).unwrap()
}

fn armor_kit_replay(keys: &str) -> Value {
    serde_json::from_str(&success(&["--survival", "--armor-kit", "--replay", keys])).unwrap()
}

fn encounter_replay(map: &str, options: &[&str], keys: &str) -> Value {
    let args = [&["--encounter", map], options, &["--replay", keys]].concat();
    serde_json::from_str(&success(&args)).unwrap()
}

/// The default checkout should be discoverable even when Cargo starts us inside a crate.
#[test]
fn checks_game_data() {
    let stats = success(&["--check-data"]);
    assert!(
        stats.contains(
            "terrain=815 furniture=495 relay=24x14 palettes=207 row_maps=1281 regional_templates=19 item_groups=2828"
        ),
        "{stats}"
    );
    assert!(
        stats.split_whitespace().any(|s| s == "monsters=631"),
        "{stats}"
    );
    let survival = success(&["--check-data", "--survival"]);
    for stat in [
        "items=6170",
        "monsters=631",
        "stamina_max=10000",
        "stamina_regen=20",
        "walk_burn=15",
        "min_move_cost=20",
        "bat_damage=26",
        "bat_attack_cost=111",
        "bat_weight_mg=1133000",
        "cudgel_damage=8",
        "cudgel_attack_cost=80",
        "bat_reach=1",
        "cudgel_reach=1",
        "flail_damage=30",
        "flail_attack_cost=120",
        "flail_reach=2",
        "jacket_coverage=90",
        "kevlar_coverage=85",
        "jacket_protection=3",
        "kevlar_protection=6",
        "jacket_encumbrance=15",
        "kevlar_encumbrance=10",
    ] {
        assert!(survival.split_whitespace().any(|s| s == stat), "{survival}");
    }
}

/// Query a puppy that inherits its parent's faction and loot, extends its
/// flags and overrides its stats. Abstract templates must stay out of the list.
#[test]
fn monster_queries_expose_inheritance_and_initial_reactions() {
    let output = success(&["--list-monsters"]);
    let ids: Vec<_> = output.lines().collect();
    assert_eq!(ids.len(), 631);
    assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(ids.contains(&"mon_dog_pup") && !ids.contains(&"base_drone"));
    let info = |id| -> Value { serde_json::from_str(&success(&["--monster-info", id])).unwrap() };
    let pup = info("mon_dog_pup");
    assert_eq!(pup["id"], "mon_dog_pup");
    assert_eq!(pup["name"], "Labrador puppy");
    assert_eq!(pup["symbol"], "d");
    assert_eq!(pup["hp"], 8);
    assert_eq!(pup["speed"], 98);
    assert_eq!(pup["aggression"], -13);
    assert_eq!(pup["default_faction"], "dog");
    assert_eq!(pup["player_relation"], "by_mood");
    assert_eq!(pup["attitude"], "ignore");
    assert_eq!(pup["species"], json!(["MAMMAL"]));
    assert_eq!(pup["death_drops"], "mon_dog_death_drops");
    let flags = pup["flags"].as_array().unwrap();
    for flag in ["ANIMAL", "DOG_WHISTLE", "NO_BREED"] {
        assert!(flags.contains(&json!(flag)), "{flags:?}");
    }
    let rabbit = info("mon_rabbit");
    assert_eq!(rabbit["attitude"], "flee");
    assert_eq!(rabbit["melee_dice"], 0);
    assert_eq!(rabbit.get("death_drops"), Some(&Value::Null));
}

/// Play the README encounter with default settings, then with explicit
/// survival options. The kill and the following pickup are separate actions.
#[test]
fn prison_encounter_tracks_live_monsters_and_their_loot() {
    let start = encounter_replay(PRISON, &[], "");
    assert_eq!(start["encounter"], PRISON);
    assert_eq!(start["world_size"], json!([24, 24]));
    assert_eq!(start["seed"], 42);
    assert_eq!(start["survival"], true);
    assert_eq!(start["phase"], "exploring");
    assert_eq!(start["unplaced_monsters"], 0);
    assert_eq!(start["player"], json!([20, 11]));
    for field in ["battery", "relay", "remaining_moves", "zombies"] {
        assert!(start.get(field).is_none(), "{field}");
    }
    let prisoner =
        json!({"id":"mon_zombie_prisoner","position":[20,12],"hp":90,"attitude":"attack"});
    let cyborg = json!({"id":"mon_broken_cyborg","position":[20,20],"hp":60,"attitude":"attack"});
    assert_eq!(start["monsters"], json!([prisoner, cyborg]));
    let kill = encounter_replay(PRISON, &[], "sss");
    assert_eq!(kill["player"], start["player"]);
    assert_eq!(kill["monsters"], json!([cyborg]));
    assert_eq!(kill["kills"], 1);
    assert_eq!(kill["elapsed_moves"], 168);
    let pickup = encounter_replay(PRISON, &["--survival", "--seed", "42"], "ssss");
    assert_eq!(pickup["player"], json!([20, 12]));
    assert_eq!(pickup["elapsed_moves"], 268);
    assert_eq!(pickup["phase"], "exploring");
    for (id, kind) in [(25, "striped_shirt"), (26, "striped_pants")] {
        assert_eq!(pickup["inventory"][kind], 1);
        for (state, position) in [(&kill, json!([20, 12])), (&pickup, Value::Null)] {
            let items = state["item_instances"].as_array().unwrap();
            let item = items.iter().find(|it| it["instance"] == id).unwrap();
            assert_eq!(item["id"], kind);
            assert_eq!(item.get("position"), Some(&position));
        }
    }
}

/// The crowded cathedral has three markers but room for two monsters. Check
/// the omitted count separately from kills and apply survival options directly.
#[test]
fn encounter_reports_unplaced_monsters_and_accepts_survivor_options() {
    let state = encounter_replay(
        "cathedral_b_NW",
        &[
            "--manual-pickup",
            "--dangerous-pickups",
            "--weapon-wear",
            "off",
            "--strength",
            "12",
            "--stamina",
            "1250",
        ],
        "",
    );
    assert_eq!(state["monsters"].as_array().unwrap().len(), 2);
    assert_eq!(state["unplaced_monsters"], 1);
    assert_eq!(state["kills"], 0);
    assert_eq!(state["manual_pickup"], true);
    assert_eq!(state["dangerous_pickups"], true);
    assert_eq!(state["weapon_wear"], "off");
    assert_eq!(state["survivor"]["strength"], 12);
    assert_eq!(state["survivor"]["stamina"], 1250);
    assert!(state.get("battery").is_none());
}

/// The stadium preview has one zombie on seed 0 and six on the same
/// marker on seed 42. Starting play must give each actor its own square.
#[test]
fn encounter_honors_seed_zero_and_spreads_the_default_pack() {
    let lone = encounter_replay("stadium_1_2", &["--seed", "0"], "");
    assert_eq!(lone["seed"], 0);
    assert_eq!(lone["monsters"].as_array().unwrap().len(), 1);
    assert_eq!(lone["monsters"][0]["id"], "mon_zombie_tough");
    assert_eq!(lone["monsters"][0]["position"], json!([11, 12]));
    let pack = encounter_replay("stadium_1_2", &[], "");
    assert_eq!(pack["seed"], 42);
    let monsters = pack["monsters"].as_array().unwrap();
    assert_eq!(monsters.len(), 6);
    assert_eq!(monsters[0], lone["monsters"][0]);
    let mut occupied = vec![&pack["player"]];
    for monster in monsters {
        let pos = &monster["position"];
        assert!(!occupied.contains(&pos), "{pos} occupied twice");
        occupied.push(pos);
    }
}

/// Item discovery lists only spawnable ids. The detailed view distinguishes
/// inherited bashing weapons from supplies that can only be carried.
#[test]
fn item_queries_expose_playable_stats() {
    let output = success(&["--list-items"]);
    let ids: Vec<_> = output.lines().collect();
    assert_eq!(ids.len(), 6170);
    assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(ids.contains(&"bat_metal_bolted") && !ids.contains(&"rag_abstract"));
    let item = |id| -> Value { serde_json::from_str(&success(&["--item-info", id])).unwrap() };
    let weapon = item("bat_metal_bolted");
    assert_eq!(weapon["weapon"]["attack_cost"], 107);
    assert_eq!(weapon["weapon"]["bashing"], 33);
    assert_eq!(
        item("bat")["durability"],
        json!({"max_damage":4,"chip_resistance":10})
    );
    assert_eq!(item("digital_urbex_map")["weapon"], Value::Null);
    assert_eq!(item("water_clean")["liquid"], true);
    assert_eq!(
        item("light_battery_cell")["battery"],
        json!({"capacity":100, "initial":0, "rechargeable":true})
    );
    assert_eq!(
        item("bag_iv")["container"],
        json!({
            "capacity_ml":500, "rigid":false, "watertight":true, "seals":true
        })
    );
    assert_eq!(
        item("gloves_leather")["armor"],
        json!({"slot":"gloves", "covers":["hand_l","hand_r"], "coverage":95,
               "protection":1, "encumbrance":10})
    );
    assert_eq!(
        item("shield_wooden")["armor"],
        json!({"slot":"shield", "covers":["arm_either","hand_either"], "coverage":90,
               "protection":3, "encumbrance":15})
    );
    assert_eq!(
        item("shield_targe_wooden")["armor"]["covers"],
        json!(["arm_either"])
    );
}

/// Battery energy belongs to each cell. Emptying one disposable must not
/// remove it, recharge it on a failed attempt or advance the relay objective.
#[test]
fn battery_reports_keep_the_item_count_separate_from_charge() {
    let state: Value = serde_json::from_str(&success(&[
        "--survival",
        "--shelter-item",
        "light_disposable_cell",
        "--replay",
        "w;12u999.;12c.;12u.",
    ]))
    .unwrap();
    assert_eq!(state["phase"], "find_battery");
    assert_eq!(state["inventory"], json!({"light_disposable_cell":2}));
    assert_eq!(state["elapsed_moves"], 200);
    let items = state["item_instances"].as_array().unwrap();
    for (id, charges) in [(12, 0), (13, 300)] {
        let cell = items.iter().find(|it| it["instance"] == id).unwrap();
        assert_eq!(cell["count"], 1);
        assert_eq!(
            cell["battery"],
            json!({"capacity":300,"charges":charges,"rechargeable":false})
        );
    }
    for (keys, error) in [
        ("w;12u0.", "positive battery amount"),
        ("w;12u4294967296.", "battery amount too large"),
        ("a;2c.", "select a carried battery"),
    ] {
        let out = run(&[
            "--survival",
            "--shelter-item",
            "light_disposable_cell",
            "--replay",
            keys,
        ]);
        assert!(!out.status.success() && out.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(error),
            "{out:?}"
        );
    }
}

/// Ground transfers must update the contents later picked up automatically.
#[test]
fn water_kit_preserves_transfers_on_automatic_pickup() {
    let state: Value = serde_json::from_str(&success(&[
        "--survival",
        "--water-kit",
        "--replay",
        ",12f13.,12f13.w",
    ]))
    .unwrap();
    assert_eq!(state["inventory"], json!({"bag_iv":1,"bottle_plastic":1}));
    assert_eq!(state["elapsed_moves"], 300);
    assert_eq!(state["load"]["volume_ml"], 1050);
    assert_eq!(state["load"]["weight_mg"], 523_000);
}

/// Each kit replaces the same two bats. Check that the route names the kit
/// on stderr and that its stdout is playable in both pickup modes.
#[test]
fn shelter_kit_routes_reach_the_relay() {
    for (flag, key) in [("--water-kit", "water_kit"), ("--armor-kit", "armor_kit")] {
        for manual in [false, true] {
            let mut args = vec!["--survival", flag];
            if manual {
                args.push("--manual-pickup");
            }
            let route = run(&[&args[..], &["--route"]].concat());
            let info = String::from_utf8_lossy(&route.stderr);
            assert!(route.status.success(), "{args:?}: {info}");
            assert!(
                info.lines().any(|line| line == format!("{key}=true")),
                "{info}"
            );
            let keys = String::from_utf8(route.stdout).unwrap();
            args.extend(["--replay", keys.trim()]);
            let result: Value = serde_json::from_str(&success(&args)).unwrap();
            assert_eq!(result["phase"], "transmitted");
            assert_eq!(result[key], true);
            assert_eq!(result["elapsed_moves"], if manual { 19985 } else { 20285 });
        }
    }
}

/// Moving the shield frees one hand. Compare the battery preview and the
/// actual time to drop spare gloves (one hand) or a steel plate (two hands).
#[test]
fn armor_kit_reports_the_worn_side_and_handling_costs() {
    for (keys, side, elapsed, arms, hands, cost) in [
        ("w;14e;13e", "left", 300, [15, 0], [15, 4], 129),
        ("w;14e;13e;13]", "right", 550, [0, 15], [0, 19], 125),
    ] {
        let state = armor_kit_replay(keys);
        assert_eq!(state["armor_kit"], true);
        assert_eq!(state["elapsed_moves"], elapsed);
        let gear = &state["equipment"];
        assert_eq!(gear["gloves"], "gauntlet_fencing");
        assert_eq!(gear["shield"], "shield_wooden");
        assert_eq!(gear["shield_side"], side);
        assert_eq!(
            gear["encumbrance"],
            json!({"arm_l":arms[0], "arm_r":arms[1], "hand_l":hands[0], "hand_r":hands[1]})
        );
        let items = state["item_instances"].as_array().unwrap();
        let item = |id: u64| items.iter().find(|it| it["instance"] == id).unwrap();
        assert_eq!(item(12)["equipped"], false);
        assert_eq!(item(14)["equipped"], true);
        assert_eq!(item(14)["armor"]["covers"], json!(["hand_r"]));
        assert_eq!(item(13)["equipped"], true);
        let covered = if side == "left" {
            json!(["arm_l", "hand_l"])
        } else {
            json!(["arm_r", "hand_r"])
        };
        assert_eq!(item(13)["armor"]["covers"], covered);
        assert_eq!(item(1)["id"], "medium_battery_cell");
        assert_eq!(item(1)["two_handed"], false);
        assert_eq!(item(1)["handling_cost"], cost);
        assert_eq!(item(15)["id"], "steel_plate");
        assert_eq!(item(15)["two_handed"], true);
        assert_eq!(item(15)["handling_cost"], 269);

        let gloves_cost = if side == "left" { 116 } else { 112 };
        for (id, kind, moves) in [
            (12, "gloves_leather", gloves_cost),
            (15, "steel_plate", 269),
        ] {
            let dropped = armor_kit_replay(&format!("{keys};{id}."));
            assert_eq!(dropped["elapsed_moves"], elapsed + moves);
            assert!(dropped["inventory"].get(kind).is_none());
        }
    }
}

/// Try the shield and greatclub in both orders. The first stays equipped,
/// and neither a rejected change nor reselecting the current side costs time.
#[test]
fn armor_kit_rejects_incompatible_gear_without_spending_moves() {
    let shield = armor_kit_replay("w;13e;13];13[;13[;16e");
    assert_eq!(shield["elapsed_moves"], 700);
    assert_eq!(shield["equipment"]["shield"], "shield_wooden");
    assert_eq!(shield["equipment"]["shield_side"], "left");
    assert_eq!(shield["equipment"]["weapon"], Value::Null);
    let club = armor_kit_replay("w;16e;13e");
    assert_eq!(club["elapsed_moves"], 200);
    assert_eq!(club["equipment"]["weapon"], "greatclub_wood");
    assert_eq!(club["equipment"]["shield"], Value::Null);
    assert_eq!(club["equipment"]["shield_side"], Value::Null);
}

/// A script can read one supported id per line without duplicates or blank grid sections.
#[test]
fn map_list_is_sorted_and_unique() {
    let output = success(&["--list-maps"]);
    let ids: Vec<_> = output.lines().collect();
    assert_eq!(ids.len(), 2261);
    assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(ids
        .iter()
        .all(|id| !id.is_empty() && id.trim() == *id && *id != "null"));
    assert!(ids.contains(&"cabin_3") && ids.contains(&"dairy_farm_NE"));
    assert!(ids.contains(&"state_park_0_1") && ids.contains(&"stadium_1_2"));
}

/// Two known seeds change the yard while the cabin retains its walls and sofa.
#[test]
fn mapgen_prints_a_plain_seeded_preview() {
    let default = success(&["--mapgen", "cabin_3"]);
    let seeded = success(&["--seed", "42", "--mapgen", "cabin_3", "--lang", "en"]);
    let (ko, first) = default.split_once('\n').unwrap();
    let (en, second) = seeded.split_once('\n').unwrap();
    assert!(ko.starts_with("cabin_3") && ko.contains("24×24") && ko.ends_with("시드 0"));
    assert!(en.starts_with("cabin_3") && en.contains("24×24") && en.ends_with("Seed 42"));
    for map in [first, second] {
        let rows: Vec<_> = map.lines().collect();
        assert_eq!(rows.len(), 24);
        assert!(rows
            .iter()
            .all(|row| row.chars().count() == 24 && !row.chars().any(char::is_control)));
        assert!(rows[5].contains("┌─\"\"─+─\"\"─┐"));
        assert!(rows[6].contains("HHH"));
    }
    assert_ne!(first.lines().next(), second.lines().next());
}

/// The same stadium has one monster or several on a single square depending on the seed.
/// Check the visible marker and every listed placement in both display languages.
#[test]
fn mapgen_localizes_the_spawn_overlay_and_lists_overlaps() {
    let ko = success(&["--mapgen", "stadium_1_2", "--spawns", "map", "--seed", "42"]);
    let en = success(&["--spawns", "map", "--mapgen", "stadium_1_2", "--lang", "en"]);
    for (output, monster, legend, count) in [
        (ko, '&', "! 아이템  M 몬스터  & 겹침", 6),
        (en, 'M', "! Item  M Monster  & Overlap", 1),
    ] {
        let rows: Vec<_> = output.lines().collect();
        assert_eq!(rows[13].chars().nth(11), Some(monster));
        assert_eq!(rows[18].chars().nth(16), Some('!'));
        assert!(rows[25].starts_with(legend));
        let placements = &rows[26..];
        assert_eq!(placements.len(), count + 1);
        assert!(placements[..count]
            .iter()
            .all(|line| line.starts_with("(11, 12)  M  mon_zombie_") && line.ends_with(" × 1")));
        assert_eq!(placements[count], "(16, 17)  !  cleats × 1");
    }
}

/// A script should receive stable JSON with zero-based coordinates, even for an empty map.
#[test]
fn spawn_json_is_reproducible_and_language_independent() {
    let first = success(&["--mapgen", "stadium_1_2", "--spawns", "json"]);
    assert_eq!(
        first,
        success(&[
            "--lang",
            "en",
            "--seed",
            "0",
            "--spawns",
            "json",
            "--mapgen",
            "stadium_1_2"
        ])
    );
    assert_eq!(
        serde_json::from_str::<Value>(&first).unwrap(),
        json!({
            "id":"stadium_1_2", "seed":0, "size":[24,24],
            "spawns":[
                {"kind":"item","id":"cleats","position":[16,17],"count":1},
                {"kind":"monster","id":"mon_zombie_tough","position":[11,12],"count":1}
            ]
        })
    );
    let empty = success(&[
        "--seed",
        "42",
        "--mapgen",
        "radio_tower",
        "--spawns",
        "json",
    ]);
    assert_eq!(
        serde_json::from_str::<Value>(&empty).unwrap(),
        json!({
            "id":"radio_tower", "seed":42, "size":[24,24], "spawns":[]
        })
    );
}

/// At seed 42, group draws put roe and a razorclaw together. The overlay must list both
/// even when one marker covers them, and the cabin palette should now supply actual loot.
#[test]
fn preview_lists_group_loot_and_packs() {
    let wreck = success(&[
        "--mapgen",
        "shipwreck_river_3",
        "--seed",
        "42",
        "--spawns",
        "map",
    ]);
    let rows: Vec<_> = wreck.lines().collect();
    assert_eq!(rows[10].chars().nth(12), Some('&'));
    assert_eq!(
        &rows[26..28],
        [
            "(12, 9)  !  razorclaw_roe × 5",
            "(12, 9)  M  mon_razorclaw × 1"
        ]
    );
    assert_eq!(rows[26..].len(), 14);
    let cabin = success(&["--mapgen", "cabin_3", "--seed", "42", "--spawns", "json"]);
    let cabin: Value = serde_json::from_str(&cabin).unwrap();
    let spawns = cabin["spawns"].as_array().unwrap();
    assert_eq!(spawns.len(), 48);
    assert_eq!(
        spawns[0],
        json!({"kind":"item","id":"ceramic_plate","position":[11,6],"count":5})
    );
}

/// The public demo and a replay of the same keys should transmit with five turns left.
#[test]
fn winning_replay_is_deterministic() {
    assert_eq!(
        replay(ROUTE),
        json!({
            "elapsed_moves":3300, "remaining_moves":500, "phase":"transmitted", "player":[20,2]
        })
    );
    let frame = success(&["--demo", "--lang", "en"]);
    assert!(frame.contains("Signal sent!") && frame.contains("5.00 s"));
    assert!(!frame.contains('\x1b'));
}

/// The demo and the generated replay must collect the battery in all three
/// missions. Survival also needs to equip the starting gear without stepping on it.
#[test]
fn manual_pickup_routes_match_the_demo_clock() {
    for (mode, moves) in [
        (&[][..], 3400),
        (&["--seed", "42"], 19406),
        (&["--survival"], 19985),
    ] {
        let invoke = |args: &[&str]| success(&[mode, &["--manual-pickup"], args].concat());
        let keys = invoke(&["--route"]);
        assert!(keys.contains(",1."), "{mode:?}: {keys}");
        let result: Value = serde_json::from_str(&invoke(&["--replay", &keys])).unwrap();
        assert_eq!(result["manual_pickup"], true);
        assert_eq!(result["phase"], "transmitted");
        assert_eq!(result["elapsed_moves"], moves);
        if mode.contains(&"--survival") {
            assert_eq!(result["equipment"]["weapon"], "bat");
            assert_eq!(result["equipment"]["armor"], "jacket_leather");
            assert_eq!(result["inventory"], json!({"bat":1, "jacket_leather":1}));
        }
        let demo = invoke(&["--demo", "--lang", "en"]);
        assert!(demo.contains("Signal sent!"));
        assert!(demo.contains(&format!("{}.{:02} s", moves / 100, moves % 100)));
    }
}

/// Try to lift a 54 kg anvil, then take one step. A refused pickup is free.
/// Accepting the load slows the step and increases its stamina cost.
#[test]
fn manual_pickup_requires_opt_in_to_exceed_safe_weight() {
    let args = [
        "--survival",
        "--manual-pickup",
        "--shelter-item",
        "anvil",
        "--replay",
        ",12.d",
    ];
    let safe: Value = serde_json::from_str(&success(&args)).unwrap();
    assert_eq!(safe["dangerous_pickups"], false);
    assert_eq!(safe["elapsed_moves"], 100);
    assert_eq!(safe["load"]["weight_mg"], 0);
    assert!(safe["equipment"]["weapon"].is_null());

    let allowed = success(&[&args[..], &["--dangerous-pickups"]].concat());
    let heavy: Value = serde_json::from_str(&allowed).unwrap();
    assert_eq!(heavy["dangerous_pickups"], true);
    assert_eq!(heavy["player"], safe["player"]);
    assert_eq!(heavy["equipment"]["weapon"], "anvil");
    assert_eq!(heavy["load"]["weight_mg"], 54_000_000);
    assert_eq!(heavy["load"]["capacity_mg"], 45_000_000);
    assert_eq!(heavy["load"]["speed"], 95);
    assert_eq!(heavy["elapsed_moves"], 206);
    assert_eq!(heavy["survivor"]["stamina"], 9985);
}

/// The last move is inclusive. Waiting one more turn prevents the same route from winning.
#[test]
fn deadline_and_terminal_states() {
    let exact = replay(&format!(".....{ROUTE}"));
    assert_eq!(exact["phase"], "transmitted");
    assert_eq!(exact["remaining_moves"], 0);
    let late = replay(&format!("......{ROUTE}"));
    assert_eq!(late["phase"], "timed_out");
    assert_eq!(late["remaining_moves"], 0);
    assert_eq!(late, replay(&format!("......{ROUTE} dd..")));
}

/// Restarting must reset door state as well as the clock and the player's position.
#[test]
fn restart_clears_all_changes() {
    assert_eq!(replay(&format!("{ROUTE} r {ROUTE}")), replay(ROUTE));
    let picked_up = replay("66 88888 88888");
    assert_eq!(picked_up["phase"], "reach_relay");
    assert_eq!(picked_up["player"], json!([4, 2]));
    assert_eq!(picked_up["elapsed_moves"], 1200);
}

/// Invalid commands and data roots must fail with an actionable message, even when redirected.
#[test]
fn invalid_arguments_return_failure() {
    for (args, expected) in [
        (&["--data-dir", "missing-dir"][..], "missing-dir"),
        (&["--lang", "unknown"], "ko or en"),
        (&["--demo", "--check-data"], "choose one"),
        (&["--replay"], "requires keys"),
        (&["--seed"], "requires"),
        (&["--seed", "-1"], "unsigned"),
        (&["--seed", "18446744073709551616"], "unsigned"),
        (&["--seed", "42", "--seed", "43"], "only be used once"),
        (&["--overmap", "--route"], "choose one"),
        (&["--survival", "--survival"], "only be used once"),
        (&["--weapon-wear", "always"], "requires --survival"),
        (&["--survival", "--weapon-wear"], "normal, always or off"),
        (
            &["--survival", "--weapon-wear", "fast"],
            "normal, always or off",
        ),
        (
            &["--load", "unused", "--weapon-wear", "off"],
            "--load restores",
        ),
        (
            &[
                "--survival",
                "--weapon-wear",
                "normal",
                "--weapon-wear",
                "always",
            ],
            "only be used once",
        ),
        (&["--manual-pickup", "--manual-pickup"], "only be used once"),
        (
            &["--dangerous-pickups", "--dangerous-pickups"],
            "only be used once",
        ),
        (
            &["--manual-pickup", "--dangerous-pickups"],
            "requires --survival",
        ),
        (
            &["--survival", "--dangerous-pickups"],
            "and --manual-pickup",
        ),
        (
            &["--manual-pickup", "--item-info", "bat"],
            "requires a mission",
        ),
        (
            &["--mapgen", "cabin_3", "--manual-pickup"],
            "requires a mission",
        ),
        (&["--load", "unused", "--manual-pickup"], "--load restores"),
        (
            &["--load", "unused", "--dangerous-pickups"],
            "--load restores",
        ),
        (&["--strength", "8"], "require --survival"),
        (&["--seed", "42", "--stamina", "5"], "require --survival"),
        (&["--survival", "--strength", "0"], "strength must"),
        (&["--survival", "--dexterity", "21"], "dexterity must"),
        (&["--survival", "--melee", "11"], "melee must"),
        (&["--survival", "--stamina", "10001"], "stamina must"),
        (&["--survival", "--stamina", "-1"], "unsigned"),
        (&["--survival", "--melee", "1.5"], "unsigned"),
        (&["--survival", "--dexterity"], "requires"),
        (
            &["--melee", "2", "--survival", "--melee", "2"],
            "only be used once",
        ),
        (&["--survival", "--list-maps"], "only available"),
        (&["--mapgen", "cabin_3", "--survival"], "only available"),
        (&["--mapgen"], "requires a map id"),
        (&["--mapgen", "--seed", "42"], "requires a map id"),
        (&["--spawns"], "requires map or json"),
        (
            &["--mapgen", "cabin_3", "--spawns", "csv"],
            "requires map or json",
        ),
        (
            &["--spawns", "map", "--spawns", "json"],
            "only be used once",
        ),
        (&["--spawns", "map"], "requires --mapgen"),
        (&["--replay", ".", "--spawns", "json"], "requires --mapgen"),
        (&["--list-maps", "--spawns", "map"], "requires --mapgen"),
        (
            &["--mapgen", "cabin_3", "--spawns", "map", "--survival"],
            "only available",
        ),
        (
            &[
                "--mapgen", "cabin_3", "--spawns", "json", "--save", "unused",
            ],
            "only available",
        ),
        (&["--list-maps", "--seed", "42"], "--list-maps"),
        (&["--list-items", "--seed", "42"], "--list-items"),
        (&["--list-monsters", "--seed", "42"], "does not take a seed"),
        (
            &["--list-monsters", "--manual-pickup"],
            "requires a mission",
        ),
        (
            &["--list-monsters", "--monster-info", "mon_dog"],
            "choose one",
        ),
        (&["--monster-info", "--seed"], "requires an id"),
        (&["--monster-info", "base_drone"], "--list-monsters"),
        (
            &["--monster-info", "mon_dog", "--seed", "1"],
            "does not take a seed",
        ),
        (&["--encounter"], "requires an id"),
        (
            &["--encounter", PRISON, "--encounter", PRISON],
            "only be used once",
        ),
        (&["--encounter", "missing_map_id"], "missing_map_id"),
        (&["--encounter", "radio_tower"], "no monsters"),
        (
            &["--encounter", "necropolis_b_7"],
            "no room for any monsters",
        ),
        (
            &["--encounter", PRISON, "--load", "unused"],
            "--load restores",
        ),
        (&["--encounter", PRISON, "--route"], "play or --replay"),
        (&["--demo", "--encounter", PRISON], "play or --replay"),
        (&["--encounter", PRISON, "--overmap"], "play or --replay"),
        (
            &["--encounter", PRISON, "--mapgen", PRISON],
            "play or --replay",
        ),
        (&["--encounter", PRISON, "--water-kit"], "shelter supplies"),
        (&["--armor-kit", "--encounter", PRISON], "shelter supplies"),
        (
            &["--encounter", PRISON, "--shelter-item", "bat"],
            "shelter supplies",
        ),
        (
            &["--encounter", PRISON, "--dangerous-pickups"],
            "--manual-pickup",
        ),
        (&["--item-info", "bat", "--survival"], "only available"),
        (&["--item-info", "bat", "--seed", "42"], "--item-info"),
        (&["--item-info", "--list-items"], "requires a BN item id"),
        (&["--shelter-item", "bat"], "requires --survival"),
        (&["--water-kit"], "requires --survival"),
        (
            &["--survival", "--water-kit", "--shelter-item", "bat"],
            "choose either",
        ),
        (
            &["--survival", "--water-kit", "--water-kit"],
            "only be used once",
        ),
        (&["--load", "unused", "--water-kit"], "--load restores"),
        (&["--armor-kit"], "--armor-kit requires --survival"),
        (&["--load", "unused", "--armor-kit"], "--load restores"),
        (
            &["--survival", "--armor-kit", "--armor-kit"],
            "only be used once",
        ),
        (
            &["--survival", "--armor-kit", "--shelter-item", "bat"],
            "choose either",
        ),
        (
            &["--survival", "--armor-kit", "--water-kit"],
            "choose either",
        ),
        (
            &["--survival", "--water-kit", "--armor-kit"],
            "choose either",
        ),
        (
            &["--survival", "--armor-kit", "--replay", "w;13]"],
            "select the shield you are wearing",
        ),
        (
            &["--survival", "--shelter-item", "rag_abstract"],
            "unknown shelter item",
        ),
        (
            &["--survival", "--shelter-item", "medium_battery_cell"],
            "depot",
        ),
        (
            &["--shelter-item", "bat", "--shelter-item", "cudgel"],
            "only be used once",
        ),
        (
            &["--load", "unused", "--shelter-item", "bat"],
            "--load restores",
        ),
        (&["--mapgen", "cabin_3", "--demo"], "choose one"),
        (&["--list-maps", "--mapgen", "cabin_3"], "choose one"),
        (&["--mapgen", "missing_map_id"], "--list-maps"),
        (&["--unknown"], "--help"),
        (
            &[
                "--data-dir",
                "../../data/json/furniture_and_terrain",
                "--replay",
                "do",
            ],
            "direction",
        ),
        (
            &[
                "--data-dir",
                "../../data/json/furniture_and_terrain",
                "--replay",
                "w!",
            ],
            "character 2",
        ),
    ] {
        let output = run(args);
        let err = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && output.stdout.is_empty() && err.contains(expected),
            "{args:?}: {err}"
        );
    }
    let help = success(&["--data-dir", "missing-dir", "--help"]);
    assert!(help.contains("Cataclysm: Rusty Twilight"));
    assert!(help.contains("--weapon-wear normal|always|off") && help.contains("w;13esssssss"));
    assert!(help.contains("--list-items") && help.contains("--shelter-item ID"));
    assert!(help.contains("--list-monsters") && help.contains("--monster-info ID"));
    assert!(help.contains("--encounter MAP_ID") && help.contains(PRISON));
    assert!(help.contains("--manual-pickup") && help.contains("--dangerous-pickups"));
    assert!(help.contains("--water-kit") && help.contains(",12f13.") && help.contains(";12f13."));
    assert!(help.contains("--armor-kit") && help.contains("w;14e;13e;13]"));
    assert!(help.contains("[ for the left") && help.contains("] for the right"));
    assert!(help.contains(", for nearby items") && help.contains("; for carried items"));
    assert!(help.contains("--mapgen ID [--spawns map|json]"));
    assert!(help.contains("place_loot") && help.contains("& mixed supplies"));
    assert!(help.contains("wooden flail (z)") && help.contains("press / then a direction"));
    assert!(help.contains("leather jacket (v)") && help.contains("Kevlar vest (x)"));
    assert!(help.contains("Press !") && help.contains("over 10%"));
    for flag in ["--strength", "--dexterity", "--melee", "--stamina"] {
        assert!(help.contains(flag));
    }
}

/// Check web consent errors before game data is loaded. A path below a regular
/// file prevents a server from starting even if CLI validation regresses.
#[test]
fn web_cli_checks_remote_consent_before_loading_data() {
    let help = success(&["--help"]);
    assert!(help.contains("--web-allow-remote") && help.contains("127.0.0.1:8080"));

    let unavailable = "Cargo.toml/no-data";
    for (args, expected) in [
        (&["--web-allow-remote"][..], "requires --web"),
        (
            &["--web", "--web-allow-remote", "--web-allow-remote"],
            "only be used once",
        ),
        (&["--web", "0.0.0.0:0"], "--web-allow-remote"),
        (&["--web", "[::]:0", "--lang", "ko"], "인증과 TLS"),
        (&["--web", "127.0.0.1:0"], unavailable),
        (&["--web-allow-remote", "--web", "127.0.0.1:0"], unavailable),
        (
            &["--web", "[::1]:0", "--web-allow-remote", "--tutorial"],
            unavailable,
        ),
    ] {
        let args = [&["--lang", "en", "--data-dir", unavailable][..], args].concat();
        let output = run(&args);
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && output.stdout.is_empty(),
            "{args:?}"
        );
        assert!(
            error.contains(expected) && !error.contains("listening on"),
            "{args:?} {error}"
        );
    }
}

/// Checks: `--lobby` enforces non-loopback `--web-allow-remote`, rejects
/// invalid `--max-users` (`0` or `33`), rejects combining with `--web` or
/// `--save`, and rejects lobby flags without `--lobby` before loading data.
#[test]
fn lobby_cli_checks_remote_consent_and_max_users() {
    let help = success(&["--help"]);
    assert!(help.contains("--lobby-guests"));
    assert!(help.contains("--lobby [HOST:PORT]") && help.contains("up to 32 users"));

    let unavailable = "Cargo.toml/no-data";
    for (args, expected) in [
        (&["--lobby", "0.0.0.0:0"][..], "--web-allow-remote"),
        (
            &["--lobby", "127.0.0.1:0", "--max-users", "0"][..],
            "1 and 32",
        ),
        (
            &["--lobby", "127.0.0.1:0", "--max-users", "33"][..],
            "1 and 32",
        ),
        (
            &["--lobby", "127.0.0.1:0", "--web", "127.0.0.1:0"][..],
            "either --web or --lobby",
        ),
        (
            &["--lobby", "127.0.0.1:0", "--save", "x.json"][..],
            "omit --load, --save and --autosave",
        ),
        (&["--max-users", "16"][..], "require --lobby"),
        (&["--lobby-guests"][..], "require --lobby"),
        (
            &["--lobby", "--lobby-guests", "--lobby-guests"][..],
            "only be used once",
        ),
        (
            &[
                "--lobby",
                "0.0.0.0:0",
                "--web-allow-remote",
                "--lobby-guests",
            ][..],
            "requires --lobby-secure-cookie",
        ),
        (
            &["--lobby", "127.0.0.1:0", "--lobby-guests"][..],
            unavailable,
        ),
        (
            &["--lobby", "127.0.0.1:0", "--max-users", "32"][..],
            unavailable,
        ),
    ] {
        let args = [&["--lang", "en", "--data-dir", unavailable][..], args].concat();
        let output = run(&args);
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && output.stdout.is_empty(),
            "{args:?}: {error}"
        );
        assert!(
            error.contains(expected) && !error.contains("listening on"),
            "{args:?}: {error}"
        );
    }
}

/// Redirecting the default command should yield one Korean frame without control sequences.
#[test]
fn non_interactive_start_is_a_snapshot() {
    let frame = success(&["--data-dir", "../../data/json/furniture_and_terrain"]);
    assert!(frame.contains("황혼 중계소") && frame.contains("38.00 s"));
    assert!(frame.contains("배터리를 찾아") && !frame.contains('\x1b'));
}

/// Guard the seed-42 replay format and route across releases, including a mid-run restart.
#[test]
fn seeded_route_round_trips_through_the_cli() {
    let keys = success(&["--seed", "42", "--route"]);
    assert!(keys
        .trim()
        .chars()
        .all(|key| matches!(key,'1'..='4'|'6'..='9')));
    let replay = success(&["--seed", "42", "--replay", &format!("mmg{keys}r{keys}")]);
    let result: Value = serde_json::from_str(&replay).unwrap();
    assert_eq!(
        result,
        json!({
            "seed":42, "world_size":[120,120], "phase":"transmitted",
            "player":[114,29], "battery":[42,77], "relay":[114,29],
            "elapsed_moves":19306, "remaining_moves":7794
        })
    );
}

fn overmap_seed(snapshot: &str) -> &str {
    let title = snapshot.lines().next().unwrap();
    let (_, seed_and_hint) = title.split_once("Seed ").unwrap();
    let (seed, hint) = seed_and_hint.split_once("   ").unwrap();
    assert_eq!(hint, "F1 Menu");
    assert!(seed.parse::<u64>().is_ok());
    seed
}

/// A randomly selected seed is printed and can be reused verbatim to regenerate the same map.
#[test]
fn random_overmap_reports_a_reusable_seed() {
    let snapshot = success(&["--seed", "random", "--overmap", "--lang", "en"]);
    let seed = overmap_seed(&snapshot);
    assert!(snapshot.contains("DUSK VALLEY") && snapshot.contains("OVERMAP"));
    assert_eq!(
        snapshot,
        success(&["--overmap", "--lang", "en", "--seed", seed])
    );
}

/// With no explicit seed, the overmap should match the mode the player is about to start.
#[test]
fn overmap_defaults_follow_the_selected_mode() {
    let preview = success(&["--overmap", "--lang", "en"]);
    assert_eq!(overmap_seed(&preview), "0");
    assert!(!preview.contains("HP "));
    let survival = success(&["--overmap", "--survival", "--lang", "en"]);
    assert_eq!(overmap_seed(&survival), "42");
    assert!(survival.contains("HP 100/100") && survival.contains("284.00 s"));
    let explicit = success(&["--survival", "--seed", "0", "--overmap", "--lang", "en"]);
    assert_eq!(overmap_seed(&explicit), "0");
    assert!(explicit.contains("HP 100/100"));
}

/// The default survival valley has eight guards. Striking twice kills the guard without moving.
#[test]
fn survival_opening_and_death() {
    let wounded = survival_replay("ssssss");
    assert_eq!(wounded["seed"], 42);
    assert_eq!(wounded["survival"], true);
    assert_eq!(wounded["player"], json!([101, 81]));
    assert_eq!(wounded["hp"], 95);
    assert_eq!(wounded["elapsed_moves"], 556);
    assert_eq!(
        wounded["survivor"],
        json!({"strength":8, "dexterity":8, "melee":0, "stamina":9950, "stamina_max":10000})
    );
    let enemies = wounded["zombies"].as_array().unwrap();
    assert_eq!(enemies.len(), 8);
    assert!(enemies.contains(&json!({"id":"mon_zombie", "position":[101,82], "hp":40})));

    assert!(enemies.contains(&json!({"id":"mon_zombie_tough", "position":[114,34], "hp":100})));
    assert!(enemies.contains(&json!({"id":"mon_zombie_rot", "position":[36,60], "hp":55})));
    assert_eq!(
        wounded["equipment"],
        json!({
            "weapon":null, "armor":null, "attack_damage":40, "attack_cost":56, "stamina_cost":50,
            "reach":1, "protection":0, "coverage":0, "covers":[]
        })
    );
    let kill = survival_replay("sssssss");
    // Together the two 56-move swings cross just one regeneration boundary.
    assert_eq!(kill["elapsed_moves"], 612);
    assert_eq!(kill["survivor"]["stamina"], 9920);
    assert_eq!(kill["kills"], 1);
    assert_eq!(kill["player"], wounded["player"]);
    assert_eq!(kill["zombies"].as_array().unwrap().len(), 7);
    let dead = survival_replay(&format!("ssss{}sssssss", ".".repeat(40)));
    assert_eq!(dead["phase"], "dead");
    assert_eq!(dead["hp"], 0);
    assert_eq!(dead["elapsed_moves"], 2900);
    assert_eq!(dead["kills"], 0);
}

/// Empty swings and UI input are free. Both wait keys recover stamina up to the threshold.
#[test]
fn tired_survivors_recover_only_as_time_passes() {
    let replay = |stamina: &str, keys: &str| -> Value {
        serde_json::from_str(&success(&[
            "--stamina",
            stamina,
            "--survival",
            "--replay",
            keys,
        ]))
        .unwrap()
    };
    let tired = replay("1250", "");
    assert_eq!(tired["equipment"]["attack_cost"], 72);
    assert_eq!(replay("1250", "ii mm gg /s e f"), tired);
    let rested = replay("2460", ".5");
    assert_eq!(rested["elapsed_moves"], 200);
    assert_eq!(rested["survivor"]["stamina"], 2500);
    assert_eq!(rested["equipment"], replay("10000", "")["equipment"]);
    assert_eq!(replay("0", "")["equipment"]["attack_cost"], 88);
}

/// A single floor step shows the cost of each pace. A door still takes a full
/// turn to open, and a stationary gear change receives ordinary turn recovery.
#[test]
fn replay_distinguishes_running_from_non_movement_actions() {
    let start = survival_replay("!");
    assert_eq!(start["elapsed_moves"], 0);
    assert_eq!(start["survivor"]["stamina"], 10000);
    assert_eq!(
        start["movement"],
        json!({"mode":"run", "can_run":true, "auto_stopped":false})
    );
    let sprint = survival_replay("!a");
    let walk = survival_replay("a");
    assert_eq!(sprint["player"], walk["player"]);
    assert_eq!(sprint["inventory"], walk["inventory"]);
    assert_eq!(sprint["elapsed_moves"], 50);
    assert_eq!(walk["elapsed_moves"], 100);
    assert_eq!(sprint["survivor"]["stamina"], 9895);
    assert_eq!(walk["survivor"]["stamina"], 10000);
    let wield = survival_replay("!ae");
    assert_eq!(wield["elapsed_moves"], 150);
    assert_eq!(wield["survivor"]["stamina"], 9915);
    assert_eq!(wield["movement"], sprint["movement"]);
    let door = survival_replay("!ssss");
    assert_eq!(door["player"], survival_replay("ssss")["player"]);
    assert_eq!(door["elapsed_moves"], 250);
    assert_eq!(door["movement"]["mode"], "run");
    assert_eq!(survival_replay("b")["elapsed_moves"], 141);
    assert_eq!(survival_replay("!b")["elapsed_moves"], 70);
}

/// At exactly 10% starting a run is denied. Waiting restores eligibility, and
/// switching back to a walk on the next step does not charge for two actions.
#[test]
fn running_has_a_strict_threshold_and_does_not_resume_after_rest() {
    let replay = |keys| -> Value {
        serde_json::from_str(&success(&[
            "--survival",
            "--stamina",
            "1000",
            "--replay",
            keys,
        ]))
        .unwrap()
    };
    let denied = replay("!");
    assert_eq!(denied, replay(""));
    assert_eq!(denied["movement"]["can_run"], false);
    let ready = replay("!.");
    assert_eq!(ready["movement"]["mode"], "walk");
    assert_eq!(ready["movement"]["can_run"], true);
    let stopped = replay("!.!a");
    assert_eq!(stopped["elapsed_moves"], 150);
    assert_eq!(stopped["movement"]["auto_stopped"], true);
    assert_eq!(stopped["movement"]["mode"], "walk");
    let recovered = replay("!.!a 55");
    assert_eq!(recovered["movement"], ready["movement"]);
}

/// Generate and play a route with changing swing times, including the slowest opening profile.
#[test]
fn survival_route_uses_the_requested_stats_and_initial_stamina() {
    let args = [
        "--strength",
        "1",
        "--dexterity",
        "1",
        "--survival",
        "--stamina",
        "0",
    ];
    let output = run(&[&args[..], &["--route"]].concat());
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap().trim(),
        "seed=42 survival=true strength=1 dexterity=1 melee=0 stamina=0"
    );
    let keys = String::from_utf8(output.stdout).unwrap();
    let result: Value =
        serde_json::from_str(&success(&[&args[..], &["--replay", &keys]].concat())).unwrap();
    assert_eq!(result["phase"], "transmitted");
    assert_eq!(result["elapsed_moves"], 20570);
    assert_eq!(result["remaining_moves"], 8230);
    assert_eq!(result["survivor"]["stamina"], 1782);
}

/// Collect the same gear before either fight so the clock differs only by the swing cost.
#[test]
fn weapons_set_the_cost_and_damage_of_the_first_strike() {
    for (keys, cost, enemy_hp) in [("EV", 103, 14), ("TX", 82, 32)] {
        let state = survival_replay(&format!("aa dddd aa {keys} ssssss"));
        assert_eq!(state["elapsed_moves"], 1500 + cost);
        assert_eq!(state["equipment"]["attack_cost"], cost);
        assert_eq!(state["equipment"]["attack_damage"], 80 - enemy_hp);
        assert_eq!(state["player"], json!([101, 81]));
        assert!(state["zombies"].as_array().unwrap().contains(&json!({
            "id":"mon_zombie", "position":[101,82], "hp":enemy_hp
        })));
    }
}

/// Vary only the armor and replay the same two incoming blows. Neither protects the leg,
/// but the jacket intercepts the following arm hit. A later torso hit can reach the vest.
#[test]
fn replay_reports_the_last_contact_and_its_actual_protection() {
    let leg = survival_replay("aa dddd aa ev sssss");
    assert_eq!(leg["last_hit"], json!({"part":"leg_r", "blocked":0}));
    assert_eq!(leg["hp"], 95);
    for (keys, blocked, hp) in [("ev", 3, 94), ("ex", 0, 91)] {
        let hit = survival_replay(&format!("aa dddd aa {keys} ssssss"));
        assert_eq!(hit["last_hit"], json!({"part":"arm_l", "blocked":blocked}));
        assert_eq!(hit["hp"], hp);
    }
    let torso = survival_replay("aa dddd aa ex sssss ....");
    assert_eq!(torso["last_hit"], json!({"part":"torso", "blocked":6}));
}

/// The same solution wins after a fatal encounter and restart. Replay output stays valid JSON.
#[test]
fn survival_restart_restores_combat_and_replay() {
    let output = run(&["--seed", "42", "--survival", "--route"]);
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap().trim(),
        "seed=42 survival=true"
    );
    let keys = String::from_utf8(output.stdout).unwrap();
    let replay = |inputs| -> Value {
        serde_json::from_str(&success(&[
            "--survival",
            "--seed",
            "42",
            "--replay",
            inputs,
        ]))
        .unwrap()
    };
    assert!(keys.starts_with("4e66v4"));
    let won = replay(&keys);
    let restarted = replay(&format!("ssss{}rmmg{keys}", ".".repeat(40)));
    assert_eq!(won, restarted);
    assert_eq!(
        won["equipment"],
        json!({
            "weapon":"bat", "armor":"jacket_leather", "attack_damage":66, "attack_cost":103, "stamina_cost":180,
            "reach":1, "protection":3, "coverage":90, "covers":["torso","arm_l","arm_r"]
        })
    );
    assert_eq!(
        won["inventory"],
        json!({"bat":1, "jacket_leather":1, "bandages":3})
    );
    assert_eq!(won["phase"], "transmitted");
    assert_eq!(won["player"], json!([114, 29]));
    assert_eq!(won["elapsed_moves"], 20285);
    assert_eq!(won["remaining_moves"], 8115);
    assert_eq!(won["hp"], 59);
    assert_eq!(won["kills"], 2);
    assert_eq!(won["zombies"].as_array().unwrap().len(), 6);
}

/// On seed 54, picking up both 150 kg batteries made the relay route lethal.
/// Replay the suggested route, then walk north deliberately and time each transfer.
#[test]
fn relay_route_avoids_heavy_shelter_cells_but_direct_pickup_still_works() {
    let args = [
        "--survival",
        "--seed",
        "54",
        "--shelter-item",
        "large_storage_battery",
    ];
    let replay = |keys: &str| -> Value {
        serde_json::from_str(&success(&[&args[..], &["--replay", keys]].concat())).unwrap()
    };
    let route = success(&[&args[..], &["--route"]].concat());
    let won = replay(route.trim());
    assert_eq!(won["phase"], "transmitted");
    let ground: Vec<_> = won["item_instances"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["id"] == "large_storage_battery")
        .collect();
    assert_eq!(ground.len(), 2);

    // The first step costs 100 moves. At speed 25 each later action costs 400.
    for (keys, elapsed, level) in [("w;12c.", 500, 100_000), ("w;12c.;12u40.", 900, 99_960)] {
        let carried = replay(keys);
        // On this seed the same square also holds three 70 g bandages.
        assert_eq!(
            carried["inventory"],
            json!({"large_storage_battery":2, "bandages":3})
        );
        assert_eq!(carried["load"]["weight_mg"], 300_000_000 + 3 * 70_000);
        assert_eq!(carried["load"]["speed"], 25);
        assert_eq!(carried["elapsed_moves"], elapsed);
        let items = carried["item_instances"].as_array().unwrap();
        for (id, charges) in [(12, level), (13, 0)] {
            let original = ground.iter().find(|it| it["instance"] == id).unwrap();
            assert_eq!(original["position"], carried["player"]);
            let cell = items.iter().find(|it| it["instance"] == id).unwrap();
            assert_eq!(cell["position"], Value::Null);
            assert_eq!(cell["battery"]["charges"], charges);
        }
    }
}

/// Force wear with the manual water loadout. The generated path must
/// predict the extra unarmed blow and finish with no bat left in the bag.
#[test]
fn generated_path_obeys_wear_with_water_kit_and_manual_pickup() {
    let base = [
        "--survival",
        "--seed",
        "1434",
        "--water-kit",
        "--manual-pickup",
    ];
    for mode in ["normal", "always", "off"] {
        let opts = [&base[..], &["--weapon-wear", mode]].concat();
        let route = success(&[&opts[..], &["--route"]].concat());
        let final_state: Value =
            serde_json::from_str(&success(&[&opts[..], &["--replay", route.trim()]].concat()))
                .unwrap();
        assert_eq!(final_state["phase"], "transmitted");
        assert_eq!(final_state["weapon_wear"], mode);
        assert_eq!(final_state["water_kit"], true);
        assert_eq!(final_state["manual_pickup"], true);
        let bat = final_state["item_instances"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["instance"] == 2);
        match mode {
            "always" => {
                assert!(bat.is_none());
                assert_eq!(final_state["equipment"]["attack_damage"], 40);
            }
            "normal" => assert_eq!(bat.unwrap()["weapon_condition"]["damage"], 1),
            _ => assert_eq!(bat.unwrap()["weapon_condition"]["damage"], 0),
        }
    }
}

/// Check all six HP pools and the eyes-to-head mapping in a populated
/// sector. Only vital damage can directly reduce the overall health gauge.
#[test]
fn injured_survivors_have_six_strength_dependent_health_pools() {
    for (strength, expected) in [("1", 63), ("8", 84), ("20", 120)] {
        let info = encounter_replay(
            PRISON,
            &["--strength", strength, "--wound", "eyes:bash:10"],
            "",
        );
        let parts = info["injuries"]["parts"].as_object().unwrap();
        assert_eq!(parts.len(), 6);
        for (part, state) in parts {
            assert_eq!(state["max_hp"], expected);
            assert_eq!(
                state["hp"],
                if part == "head" {
                    expected - 10
                } else {
                    expected
                }
            );
            assert_eq!(state["bleeding"], 0);
        }
        assert!(info["hp"].as_u64().unwrap() < 100);
    }
    let broken = encounter_replay(PRISON, &["--wound", "leg_r:bash:84"], "");
    assert_eq!(broken["injuries"]["parts"]["leg_r"]["fractured"], true);
    assert_eq!(broken["movement"]["can_run"], false);
    assert_eq!(broken["hp"], 100);
    let bite = encounter_replay(PRISON, &["--wound", "arm_l:bite:4"], "");
    assert_eq!(bite["injuries"]["parts"]["arm_l"]["bitten"], true);
    assert_eq!(bite["injuries"]["parts"]["arm_l"]["infected"], false);
}

/// Wrong part names, impossible vital injuries and non-survival modes are
/// errors. Reject invalid treatment keys without moving to a different tile.
#[test]
fn wound_arguments_and_treatment_selection_are_checked() {
    for wound in [
        "",
        "head",
        "torso:cut",
        "leg_l:cut:1:1",
        "arm:bash:1",
        "arm_r:fire:1",
        "torso:cut:0",
        "eyes:bash:84",
        "head:stab:65536",
        "leg_l:bite:-1",
    ] {
        let out = run(&["--survival", "--wound", wound, "--replay", ""]);
        assert!(
            !out.status.success() && out.stdout.is_empty(),
            "{wound}: {out:?}"
        );
    }
    for args in [
        &["--seed", "42", "--injuries"][..],
        &["--wound", "arm_l:cut:10"],
        &["--survival", "--injuries", "--injuries"],
        &[
            "--survival",
            "--wound",
            "torso:bash:5",
            "--wound",
            "head:bash:1",
        ],
        &["--survival", "--injuries", "--replay", "f7"],
        &["--survival", "--injuries", "--replay", "fw"],
    ] {
        let out = run(args);
        assert!(
            !out.status.success() && out.stdout.is_empty(),
            "{args:?}: {out:?}"
        );
    }
}

/// A bleeding survivor must actually dress the injury before the long walk.
/// Replaying the printed route verifies selection, timing and the deadline.
#[test]
fn wounded_valley_route_collects_dressings_and_treats_the_correct_leg() {
    for pickup in [&[][..], &["--manual-pickup"]] {
        let args = [&["--survival", "--wound", "leg_l:cut:18"][..], pickup].concat();
        let route = run(&[args.as_slice(), &["--route"]].concat());
        let labels = String::from_utf8(route.stderr).unwrap();
        assert!(
            route.status.success() && labels.contains("wound=leg_l:cut:18"),
            "{labels}"
        );
        let keys = String::from_utf8(route.stdout).unwrap();
        assert!(keys.contains("f5"), "{keys}");
        let state: Value = serde_json::from_str(&success(
            &[args.as_slice(), &["--replay", keys.trim()]].concat(),
        ))
        .unwrap();
        assert_eq!(state["phase"], "transmitted");
        assert_eq!(state["injuries"]["parts"]["leg_l"]["bandaged"], true);
        assert_eq!(state["injuries"]["parts"]["leg_l"]["bleeding"], 0);
        let moves = state["elapsed_moves"].as_u64().unwrap();
        let left = state["remaining_moves"].as_u64().unwrap();
        assert_eq!(moves + left, (moves * 7).div_ceil(500) * 100);
    }
}

/// The combat query and the equipped campaign item use the same shield
/// stats. A weapon with WBLOCK still cannot intercept a bullet.
#[test]
fn inspect_a_campaign_shield_and_a_parrying_weapon() {
    let inspect =
        |id| -> Value { serde_json::from_str(&success(&["--item-info", id, "--combat"])).unwrap() };
    let riot = inspect("shield_riot");
    assert_eq!(
        riot["armor"]["covers"],
        json!(["arm_either", "hand_either"])
    );
    assert_eq!(riot["armor"]["resistance"]["bullet"], 8);
    assert_eq!(
        riot["campaign_block"],
        json!({"bonus":8,"worn":true,"projectile_torso":90,"projectile_leg":75})
    );
    let targe = inspect("shield_targe_wooden");
    assert_eq!(targe["armor"]["coverage"], 55);
    assert_eq!(
        targe["campaign_block"],
        json!({"bonus":6,"worn":true,"projectile_torso":44,"projectile_leg":27})
    );
    let pair = inspect("2byarm_guard");
    assert_eq!(pair["armor"]["covers"], json!(["arm_l", "arm_r"]));
    assert_eq!(
        pair["campaign_block"],
        json!({"bonus":4,"worn":true,"projectile_torso":52,"projectile_leg":18})
    );
    let bat = inspect("bat");
    assert_eq!(
        bat["campaign_block"],
        json!({"bonus":4,"worn":false,"projectile_torso":0,"projectile_leg":0})
    );
    let plain: Value = serde_json::from_str(&success(&["--item-info", "shield_riot"])).unwrap();
    assert!(plain.get("campaign_block").is_none());
    assert!(plain.get("armor").is_none());
}

/// Inspect an actual blade, a layered vest and a monster. Compare with
/// the game's resolved values before running the route in the same mode.
#[test]
fn detailed_combat_queries_and_both_valley_routes_agree() {
    let info = |args: &[&str]| -> Value { serde_json::from_str(&success(args)).unwrap() };
    let old = info(&["--item-info", "scalpel"]);
    assert!(old["weapon"].is_null());
    let blade = info(&["--combat", "--item-info", "scalpel"]);
    assert_eq!(blade["weapon"]["edge"], "stab");
    assert_eq!(blade["weapon"]["edge_damage"], 7);
    let vest = info(&["--combat", "--item-info", "kevlar"]);
    assert_eq!(vest["armor"]["resistance"]["bullet"], 36);
    assert_eq!(vest["armor"]["resistance"]["cut"], 24);
    let zed = info(&["--monster-info", "mon_zombie_prisoner", "--combat"]);
    assert_eq!(zed["combat"]["melee_skill"], 4);
    let data = success(&["--survival", "--combat", "--check-data"]);
    assert!(
        data.contains("combat_weapons=743 combat_armor=436 injuries=true"),
        "{data}"
    );
    for pickup in [&[][..], &["--manual-pickup"]] {
        let start = [&["--survival", "--combat"][..], pickup].concat();
        let keys = success(&[start.as_slice(), &["--route"]].concat());
        let done = info(&[start.as_slice(), &["--replay", keys.trim()]].concat());
        assert_eq!(done["phase"], "transmitted");
        assert_eq!(done["combat"], true);
        assert_eq!(done["equipment"]["worn"], json!([5, 6]));
        assert!(done["kills"].as_u64().unwrap() > 0);
    }
}

/// Combat and its history key are opt-in. Keep old saves, catalog commands
/// and the non-survival relay from silently selecting the new rules.
#[test]
fn reject_incompatible_combat_options_and_modes() {
    for args in [
        &["--combat", "--replay", ""][..],
        &["--combat", "--seed", "42", "--demo"],
        &["--combat", "--list-items"],
        &["--survival", "--combat", "--combat"],
        &["--survival", "--replay", "?"],
        &["--survival", "--combat", "--replay", "?s"],
        &["--load", "nowhere", "--combat"],
    ] {
        let out = run(args);
        assert!(!out.status.success() && out.stdout.is_empty(), "{args:?}");
    }
}

/// Ranged rules are opt-in. Query real BN records and check the flag
/// combinations that would otherwise invent a survivor or silently ignore a kit.
#[test]
fn ranged_cli_describes_real_equipment_and_rejects_invalid_modes() {
    let info = |id: &str| {
        serde_json::from_str::<Value>(&success(&["--item-info", id, "--ranged"])).unwrap()
    };
    let gun = info("glock_19");
    assert_eq!(gun["gun"]["skill"], "pistol");
    assert_eq!(info("9mm")["ammo"]["ammo_type"], "9mm");
    assert_eq!(info("glockmag")["magazine"]["capacity"], 15);
    assert_eq!(info("grenade")["explosion"]["fuse"], 5);
    let audit = success(&["--survival", "--ranged", "--check-data"]);
    assert!(audit.contains("ranged=true guns=331 ammunition=350 magazines=204 explosives=69"));
    for args in [
        &["--ranged"][..],
        &["--ranged-kit", "glock_19"],
        &["--survival", "--ranged-kit", "rock"],
        &["--survival", "--ranged-kit", "__missing__"],
        &["--survival", "--ranged", "--ranged"],
        &[
            "--survival",
            "--ranged-kit",
            "ar15",
            "--ranged-kit",
            "shortbow",
        ],
        &["--survival", "--ranged-kit"],
    ] {
        assert!(!run(args).status.success(), "{args:?}");
    }
}

/// A bow can draw in the same action as a shot. An encounter uses the
/// selected map and must not add a relay deadline when the kit is issued.
#[test]
fn an_encounter_can_draw_and_fire_a_carried_arrow() {
    let shot = encounter_replay(PRISON, &["--ranged-kit", "shortbow"], "*.");
    assert_eq!(shot["ranged"], true);
    assert_eq!(shot["combat"], true);
    assert_eq!(shot["ranged_report"]["projectile"], "arrow_wood");
    assert_eq!(shot["equipment"]["ranged"]["rounds"], 0);
    assert_eq!(shot["elapsed_moves"], 282);
    assert_eq!(
        shot["item_instances"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == "arrow_wood" && i["position"].is_null())
            .unwrap()["rounds"],
        9
    );
}

/// A language without screen text prints the English screen. A short name
/// that two languages share is refused with the ids to choose from.
#[test]
fn any_of_the_13_languages_can_be_named() {
    let data = "../../data/json/furniture_and_terrain";
    let frame = |lang| success(&["--data-dir", data, "--lang", lang]);
    assert_eq!(frame("fr_FR"), frame("en"));
    assert_eq!(frame("ko_KR"), frame("ko"));
    let output = run(&["--lang", "es"]);
    let error = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(!output.status.success());
    assert!(
        error.contains("es_AR") && error.contains("es_ES"),
        "{error}"
    );
}

/// Checks: `--tutorial` launches cleanly in CLI/non-TTY mode with its own
/// fixed seed and refuses incompatible flags.
/// Why: players must be able to start the tutorial from the CLI without
/// mixing it with campaign or world-generation flags.
/// How: run `--tutorial --lang en`, assert the tutorial screen renders, run
/// `--tutorial --replay ""`, verify seed 1, and assert incompatible flag
/// combinations fail.
#[test]
fn tutorial_cli_launches_and_rejects_incompatible_flags() {
    let screen = success(&["--tutorial", "--lang", "en"]);
    assert!(screen.contains("Tutorial"), "{screen}");
    let replay: Value = serde_json::from_str(&success(&["--tutorial", "--replay", ""])).unwrap();
    assert_eq!(replay["seed"], 1);
    for args in [
        &["--tutorial", "--seed", "5"][..],
        &["--tutorial", "--campaign"],
        &["--tutorial", "--survival"],
        &["--tutorial", "--tutorial"],
    ] {
        assert!(!run(args).status.success(), "{args:?}");
    }
}

/// Non-TTY `Command::Play` prints one frame without overwriting existing
/// `--save` or `--autosave` files.
#[test]
fn non_tty_play_does_not_overwrite_save_or_autosave() {
    let dir = std::env::temp_dir().join(format!("crt-cli-nontty-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let save = dir.join("save.json");
    let auto = dir.join("auto.json");
    let save_arg = save.to_str().unwrap();
    let auto_arg = auto.to_str().unwrap();
    let _ = success(&[
        "--seed",
        "42",
        "--replay",
        "d",
        "--save",
        save_arg,
        "--autosave",
        auto_arg,
    ]);
    let save_bytes = std::fs::read(&save).unwrap();
    let auto_bytes = std::fs::read(&auto).unwrap();

    let out = success(&["--seed", "99", "--save", save_arg, "--autosave", auto_arg]);
    assert!(!out.is_empty());
    assert_eq!(std::fs::read(&save).unwrap(), save_bytes);
    assert_eq!(std::fs::read(&auto).unwrap(), auto_bytes);
    let _ = std::fs::remove_dir_all(&dir);
}

/// What: launching `--tutorial` with an existing campaign save via `--save`
/// fails cleanly in EN and KO without modifying the campaign or its backup,
/// while resuming an existing tutorial save still succeeds.
/// Why: issue `#299` let `--tutorial --save campaign.json` resume and advance
/// the campaign silently.
/// How: create a campaign save with a backup and a tutorial save via the real
/// binary, invoke `--tutorial` against both, and compare file bytes verbatim.
#[test]
fn tutorial_rejects_campaign_save_and_resumes_tutorial_save() {
    let dir = std::env::temp_dir().join(format!("crt-cli-tutorial-kind-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let campaign = dir.join("campaign.json");
    let campaign_bak = dir.join("campaign.json.bak");
    let lesson = dir.join("lesson.json");
    let campaign_arg = campaign.to_str().unwrap();
    let lesson_arg = lesson.to_str().unwrap();

    // Create campaign save and a distinct backup.
    let _ = success(&[
        "--campaign",
        "--seed",
        "42",
        "--replay",
        ".",
        "--save",
        campaign_arg,
    ]);
    let _ = success(&[
        "--load",
        campaign_arg,
        "--replay",
        ".",
        "--save",
        campaign_arg,
    ]);
    let camp_bytes = std::fs::read(&campaign).unwrap();
    let bak_bytes = std::fs::read(&campaign_bak).unwrap();
    assert_ne!(camp_bytes, bak_bytes);

    for (args, expected) in [
        (
            vec!["--tutorial", "--lang", "en", "--save", campaign_arg],
            "holds a game that is not the tutorial",
        ),
        (
            vec!["--tutorial", "--lang", "ko", "--save", campaign_arg],
            "튜토리얼이 아닌 저장 게임",
        ),
        (
            vec![
                "--tutorial",
                "--lang",
                "en",
                "--save",
                campaign_arg,
                "--replay",
                "",
            ],
            "holds a game that is not the tutorial",
        ),
    ] {
        let out = run(&args);
        assert!(!out.status.success(), "{args:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(expected), "{args:?}: {stderr}");
        assert_eq!(std::fs::read(&campaign).unwrap(), camp_bytes);
        assert_eq!(std::fs::read(&campaign_bak).unwrap(), bak_bytes);
    }

    // Control: valid tutorial save still resumes cleanly without modifying it.
    let _ = success(&["--tutorial", "--replay", "", "--save", lesson_arg]);
    let lesson_bytes = std::fs::read(&lesson).unwrap();
    let screen = success(&["--tutorial", "--lang", "en", "--save", lesson_arg]);
    assert!(screen.contains("Tutorial"), "{screen}");
    assert_eq!(std::fs::read(&lesson).unwrap(), lesson_bytes);
    let _ = std::fs::remove_dir_all(&dir);
}
