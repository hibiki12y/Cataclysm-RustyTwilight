//! Real residents, stock, quest items and faction relations across separate processes.
use super::*;

const JOB: &str = "MISSION_LEARN_ABOUT_CATTAIL_JELLY";

/// The inspection commands and the camp's live offer must come from
/// the same BN definitions. Unknown ids should produce no partial output.
#[test]
fn resident_reference_matches_the_offer() {
    let crt = Sandbox::pinned("");
    for (mode, count) in [
        ("--list-npcs", 111),
        ("--list-missions", 177),
        ("--list-factions", 17),
    ] {
        assert_eq!(crt.success(&[mode]).lines().count(), count);
    }
    let template = crt.replay(&["--npc-info", "NPC_evac_shelter_survivor"]);
    let mission = crt.replay(&["--mission-info", JOB]);
    let camp = crt.replay(&["--campaign", "--replay", "\"m"]);
    assert_eq!(template["mission"], JOB);
    assert_eq!(template["id"], camp["npcs"][0]["template"]);
    assert_eq!(mission["objective_supported"], true);
    assert_eq!(mission["goal"], camp["community"]["mission"]["goal"]);
    assert_eq!(mission["recipes"], json!(["cattail_jelly"]));
    assert_eq!(mission["offer"], camp["community"]["conversation"]["offer"]);
    let bandits = crt.replay(&["--faction-info", "hells_raiders"]);
    assert_eq!(bandits["hostile"], true);
    for flag in ["--npc-info", "--mission-info", "--faction-info"] {
        crt.reject(&[flag, "missing"]);
        crt.reject(&[flag]);
    }
}

/// Offer a particular bat and take the battery in one deal, save the unfinished
/// deal and confirm it in a separate process. A stranger keeps no credit, so
/// the first confirmation only asks. Keys that are refused must be atomic.
#[test]
fn trade_preserves_credit_and_row_identity() {
    let crt = Sandbox::pinned("");
    let sell = crt.replay(&["--campaign", "--replay", "ws\"s1", "--save", SAVE]);
    assert_eq!(sell["community"]["goods"][0]["physical"], 12);
    assert_eq!(sell["community"]["goods"][0]["price"], 2625);
    assert_eq!(sell["community"]["deal"]["chosen"]["give"], json!([12]));
    let before = fs::read(crt.dir.join(SAVE)).unwrap();
    for keys in ["h.", "hblh."] {
        crt.reject(&["--load", SAVE, "--replay", keys, "--save", SAVE]);
    }
    assert_eq!(before, fs::read(crt.dir.join(SAVE)).unwrap());
    let buy = crt.replay(&["--load", SAVE, "--replay", "bjj1", "--save", SAVE]);
    assert_eq!(buy["npcs"][0]["credit"], 0);
    assert_eq!(buy["community"]["index"], 2);
    assert_eq!(
        buy["community"]["goods"][2]["name"],
        "light_disposable_cell"
    );
    assert_eq!(buy["community"]["deal"]["chosen"]["give"], json!([12]));
    assert_eq!(
        buy,
        crt.replay(&["--load", SAVE, "--replay", "", "--save", SAVE])
    );
    let asked = crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    assert_eq!(asked["community"]["deal"]["chosen"]["warned"], true);
    assert_eq!(asked["elapsed_moves"], buy["elapsed_moves"]);
    assert_eq!(asked["npcs"], buy["npcs"]);
    let done = crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    assert_eq!(done["npcs"][0]["credit"], 0);
    assert!(done["npcs"][0]["stock"]
        .get("light_disposable_cell")
        .is_none());
    assert_eq!(done["elapsed_moves"], 300);
    let items = done["item_instances"].as_array().unwrap();
    assert!(items.iter().all(|it| it["instance"] != 12));
    assert_eq!(instance(&done, 13)["id"], "bat_metal_bolted");
    assert!(items.iter().any(|it| it["id"] == "light_disposable_cell"
        && it["position"] == done["player"]
        && it["battery"]["charges"].as_u64().unwrap() > 0));
    assert_eq!(
        done,
        crt.replay(&["--campaign", "--replay", "ws\"s1bjj1.."])
    );
}

/// Run the whole errand with a save on the shore. The reward contains
/// seven real portions and a second turn-in cannot mint another reward.
#[test]
fn wetland_errand_consumes_twenty_stalks_and_teaches_a_recipe() {
    let crt = Sandbox::pinned("");
    let args = ["--campaign", "--skill", "survival:2", "--replay"];
    let bank = "\"a.222223666988888888777887788";
    let home = "2233333333333333333333333333333332233322222222144478888\"c.";
    let gathered = crt.replay(&[&args[..], &[bank, "--save", SAVE]].concat());
    assert_eq!(gathered["inventory"]["cattail_stalk"], 20);
    assert_eq!(gathered["npcs"][0]["quest"]["status"], "active");
    let paid = crt.replay(&["--load", SAVE, "--replay", home, "--save", SAVE]);
    assert_eq!(paid["community_report"]["completed"], JOB);
    assert_eq!(paid["community_recipes"], json!(["cattail_jelly"]));
    // mission_success gives even a zero-value job one point of standing.
    assert_eq!(
        paid["reputation"]["no_faction"],
        json!({"likes":1, "respect":1, "power":2})
    );
    assert_eq!(paid["npcs"][0]["credit"], 0);
    assert_eq!(paid["npcs"][0]["quest"]["status"], "completed");
    let items = paid["item_instances"].as_array().unwrap();
    assert!(items
        .iter()
        .all(|it| it["id"] != "duffelbag" && it["id"] != "cattail_stalk"));
    let reward = items
        .iter()
        .find(|it| it["id"] == "bag_zipper_small")
        .unwrap();
    assert_eq!(reward["contents"]["id"], "cattail_jelly");
    assert_eq!(reward["contents"]["charges"], 7);
    crt.reject(&["--load", SAVE, "--replay", "\"c.", "--save", SAVE]);
    assert_eq!(paid, crt.replay(&["--load", SAVE, "--replay", ""]));
    assert_eq!(
        paid,
        crt.replay(&[&args[..], &[&format!("{bank}{home}")]].concat())
    );
}

/// A paused world keeps the same residents and order. Return up the
/// shelter stairs and give one canteen serving to that follower's camp.
#[test]
fn the_same_follower_crosses_floors_and_stocks_the_camp() {
    let crt = Sandbox::pinned("");
    let cellar = crt.replay(&["--campaign", "--replay", "ws\"f.y[\"", "--save", SAVE]);
    assert_eq!(cellar["community"]["nearby"], json!([1]));
    assert_eq!(cellar["npcs"][0]["zone"], "level/0/0/-1");
    assert_eq!(cellar["npcs"][0]["duty"], "follow");
    let donation = crt.replay(&["--load", SAVE, "--replay", "\"]\"t.\"d1", "--save", SAVE]);
    assert_eq!(donation["npcs"][0]["zone"], "valley");
    assert_eq!(donation["community"]["goods"][0]["quantity"], 6);
    let camp = crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    assert_eq!(instance(&camp, 14)["contents"]["charges"], 5);
    assert_eq!(camp["camps"][0]["water"], 50);
    assert_eq!(camp["npcs"][0]["duty"], "settled");
    assert_eq!(
        camp,
        crt.replay(&["--campaign", "--replay", "ws\"f.y[]\"t.\"d1."])
    );
    let reset = crt.replay(&["--load", SAVE, "--replay", "r\"a.\"x.", "--save", SAVE]);
    assert_eq!(reset["npcs"][0]["quest"]["status"], "failed");
    assert_eq!(reset["camps"], json!([]));
    assert_eq!(reset["reputation"]["no_faction"]["likes"], -3);
    crt.reject(&["--load", SAVE, "--replay", "\"f."]);
}

/// A v0.28 cellar has no NPC roster. Resaving and returning to the
/// valley must preserve that rule and the original light and clock.
#[test]
fn a_prior_cellar_never_gains_a_resident() {
    let crt = Sandbox::new("");
    fs::write(
        crt.dir.join(SAVE),
        include_bytes!("fixtures/cellar-028.json"),
    )
    .unwrap();
    let down = crt.replay(&["--load", SAVE, "--replay", "", "--save", SAVE]);
    assert_eq!(down["region"]["z"], -1);
    assert_eq!(down["senses"]["light_on"], true);
    assert!(down.get("npcs").is_none());
    let back = crt.replay(&["--load", SAVE, "--replay", "m]", "--save", SAVE]);
    assert_eq!(back["region"]["z"], 0);
    assert!(back.get("npcs").is_none());
    crt.reject(&["--load", SAVE, "--replay", "\"", "--save", SAVE]);
    assert_eq!(back, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Carlos asks for a real anvil. Resume the acceptance menu, deliver
/// the heavy item from the nearby shelf and keep exactly one follow-up.
#[test]
fn selected_quest_giver_pays_once_and_remembers_the_next_offer() {
    let crt = Sandbox::pinned("");
    let start = [
        "--campaign",
        "--quest-giver",
        "isherwood_carlos",
        "--shelter-item",
        "anvil",
    ];
    let replay = |keys: &str| crt.replay(&[&start[..], &["--replay", keys]].concat());
    let offered = crt.replay(&[&start[..], &["--replay", "\"a", "--save", SAVE]].concat());
    assert_eq!(offered["npcs"][0]["template"], "isherwood_carlos");
    assert_eq!(offered["quest_site"]["map"], "cabin_isherwood");
    let info = crt.replay(&["--mission-info", "MISSION_ISHERWOOD_CARLOS_1"]);
    assert_eq!(info["goal"], offered["community"]["mission"]["goal"]);
    assert_eq!(
        info["goal"]["ItemGroup"]["choices"],
        json!(["anvil", "anvil_bronze"])
    );
    let active = crt.replay(&["--load", SAVE, "--replay", ".\"c", "--save", SAVE]);
    assert_eq!(active["npcs"][0]["quest"]["status"], "active");
    let done = crt.replay(&["--load", SAVE, "--replay", ".\"m", "--save", SAVE]);
    assert_eq!(done["npcs"][0]["credit"], 0);
    assert_eq!(done["community"]["mission"]["trade_credit"], 0);
    assert_eq!(done["mission_opinions"]["1"]["fear"], -1);
    assert_eq!(done["mission_opinions"]["1"]["anger"], -2);
    assert!(done.get("volunteer_opinions").is_none());
    assert_eq!(done["community_report"]["received"], 1);
    assert_eq!(done["npcs"][0]["quest"]["id"], "MISSION_ISHERWOOD_CARLOS_2");
    assert_eq!(
        done["community"]["mission"]["goal"]["Person"]["template"],
        "isherwood_chris"
    );
    assert_eq!(done, replay("\"a.\"c.\"m"));
    crt.reject(&["--load", SAVE, "--replay", "c.", "--save", SAVE]);
    assert_eq!(done, crt.replay(&["--load", SAVE, "--replay", ""]));
    for id in ["missing", "bandit", "survivor_camper"] {
        crt.reject(&["--campaign", "--quest-giver", id, "--replay", ""]);
    }
    crt.reject(&[
        "--survival",
        "--quest-giver",
        "isherwood_carlos",
        "--replay",
        "",
    ]);
    crt.reject(&[
        "--load",
        SAVE,
        "--quest-giver",
        "isherwood_carlos",
        "--replay",
        "",
    ]);
}

/// Starting at a named assignment must preserve its original giver and
/// its physical supplies when a different process accepts the saved offer.
#[test]
fn field_assignment_resumes_before_accepting_and_after_receiving_the_drive() {
    let crt = Sandbox::pinned("");
    let mission = "MISSION_GET_SOFTWARE";
    let start = crt.replay(&[
        "--campaign",
        "--quest-id",
        mission,
        "--replay",
        "\"a",
        "--save",
        SAVE,
    ]);
    assert_eq!(start["quest_id"], mission);
    assert_eq!(start["quest_site"]["map"], "house_01");
    assert_eq!(start["npcs"][0]["quest"]["status"], "offered");
    let active = crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    assert_eq!(active["npcs"][0]["quest"]["status"], "active");
    assert_eq!(active["community_report"]["received"], 1);
    assert_eq!(
        active["item_instances"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|it| it["id"] == "usb_drive" && it["position"] == active["player"])
            .count(),
        1
    );
    assert_eq!(active, crt.replay(&["--load", SAVE, "--replay", ""]));
    for invalid in [
        &["--quest-id", mission, "--replay", ""][..],
        &["--campaign", "--quest-id", "MISSION_NULL", "--replay", ""],
        &[
            "--campaign",
            "--quest-id",
            mission,
            "--site",
            "hospital",
            "--replay",
            "",
        ],
    ] {
        crt.reject(invalid);
    }
}

/// The accepted inhaler job and the cured resident must survive between
/// processes. A second report cannot consume another item or pay again.
#[test]
fn mission_rewards_cure_the_opener_once_and_resume_the_paid_report() {
    let crt = Sandbox::pinned("");
    let mission = "MISSION_GET_INHALER";
    let start = crt.replay(&[
        "--campaign",
        "--quest-id",
        mission,
        "--shelter-item",
        "inhaler",
        "--replay",
        "\"a.",
        "--save",
        SAVE,
    ]);
    let patient = &start["mission_rewards"]["residents"]["1"];
    assert_eq!(patient["traits"][0], "ASTHMA");
    assert_eq!(patient["investigate_noises"], false);
    let report = crt.replay(&["--load", SAVE, "--replay", "\"c.", "--save", SAVE]);
    assert_eq!(report["community_report"]["completed"], mission);
    assert_eq!(
        report["mission_rewards"]["residents"]["1"]["investigate_noises"],
        true
    );
    assert_eq!(report["npcs"][0]["credit"], 150000);
    assert_eq!(report, crt.replay(&["--load", SAVE, "--replay", ""]));
    let paid_slot = fs::read(crt.dir.join(SAVE)).unwrap();
    crt.reject(&["--load", SAVE, "--replay", "\"c.", "--save", SAVE]);
    assert_eq!(fs::read(crt.dir.join(SAVE)).unwrap(), paid_slot);
    assert_eq!(report, crt.replay(&["--load", SAVE, "--replay", ""]));
    crt.reject(&[
        "--campaign",
        "--quest-id",
        mission,
        "--quest-giver",
        "isherwood_carlos",
        "--replay",
        "",
    ]);
}

/// Scenario starts have no giver, keep the shelter resident's own job,
/// and preserve the exact selected destination through checkpoint loading.
#[test]
fn mission_sites_checkpoint_distinguishes_a_scenario_from_a_resident_job() {
    let crt = Sandbox::pinned("");
    let id = "MISSION_HEIST_DRIVER";
    let start = crt.replay(&[
        "--campaign",
        "--quest-id",
        id,
        "--replay",
        ".",
        "--save",
        SAVE,
    ]);
    assert!(start.get("quest_giver").is_none());
    assert_eq!(start["scenario_mission"]["id"], id);
    assert!(start["scenario_mission"]["completed_at"].is_null());
    assert_eq!(start["quest_route"], json!([{"map":"bank","region":[1,0]}]));
    assert_eq!(start["npcs"][0]["quest"]["id"], JOB);
    assert_eq!(start, crt.replay(&["--load", SAVE, "--replay", ""]));
    crt.reject(&[
        "--campaign",
        "--quest-id",
        id,
        "--quest-giver",
        "NPC_evac_shelter_survivor",
        "--replay",
        "",
    ]);
}

/// The non-player jobs keep their chain owner and do not award credit for
/// the skipped opener. The eastward route is rebuilt in the original order.
#[test]
fn mission_sites_checkpoint_preserves_the_escort_and_two_stops() {
    let crt = Sandbox::pinned("");
    let start = crt.replay(&[
        "--campaign",
        "--quest-id",
        "MISSION_REACH_FEMA_CAMP",
        "--replay",
        "\"a.",
        "--save",
        SAVE,
    ]);
    assert_eq!(start["quest_giver"], "NPC_evac_shelter_survivor");
    assert_eq!(start["npcs"][0]["duty"], "follow");
    assert_eq!(start["npcs"][0]["completed"], json!([]));
    assert_eq!(start["npcs"][0]["credit"], 0);
    assert_eq!(
        start["quest_route"],
        json!([
            {"map":"FEMA_entrance","region":[1,0]},
            {"map":"farm_2","region":[2,0]}
        ])
    );
    assert_eq!(start, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// The actual issuer and ordered destinations must survive a fresh process.
/// A failed report on the unvisited prototype field preserves the checkpoint.
#[test]
fn mission_encounters_checkpoint_keeps_the_issuer_and_accepted_site() {
    let crt = Sandbox::pinned("");
    for (id, owner, itinerary) in [
        (
            "MISSION_ROBOFAC_INTERCOM_1",
            "robofac_intercom",
            json!([{"map":"field","region":[1,0]},{"map":"road_ew","region":[2,0]},{"map":"hub_01","region":[3,0]},{"map":"office_tower_collapsed","region":[4,0]},{"map":"physics_microlab","region":[5,0]}]),
        ),
        (
            "MISSION_INVESTIGATE_CULT",
            "NPC_evac_shelter_survivor",
            json!([{"map":"Strange Cabin","region":[1,0]},{"map":"prison_1_4","region":[2,0]}]),
        ),
        (
            "MISSION_INVESTIGATE_PRISON_VISIONARY",
            "NPC_evac_shelter_survivor",
            json!([{"map":"prison_1_4","region":[1,0]}]),
        ),
    ] {
        let start = crt.replay(&[
            "--campaign",
            "--quest-id",
            id,
            "--replay",
            "\"a.",
            "--save",
            SAVE,
        ]);
        assert_eq!(start["quest_giver"], owner);
        assert_eq!(start["npcs"][0]["quest"]["status"], "active");
        assert_eq!(start["quest_route"], itinerary);
        assert_eq!(start["quest_site"], itinerary[0]);
        assert_eq!(start, crt.replay(&["--load", SAVE, "--replay", ""]));
        let bytes = fs::read(crt.dir.join(SAVE)).unwrap();
        crt.reject(&["--load", SAVE, "--replay", "\"c.", "--save", SAVE]);
        assert_eq!(bytes, fs::read(crt.dir.join(SAVE)).unwrap());
    }
}

/// The transcript offer issues one physical recorder. Reloading the active
/// job must preserve its identity, route and unpaid state across processes.
#[test]
fn mission_terminals_checkpoint_preserves_the_lab_and_issued_box() {
    let crt = Sandbox::pinned("");
    let id = "MISSION_GET_BLACK_BOX_TRANSCRIPT";
    let start = crt.replay(&[
        "--campaign",
        "--quest-id",
        id,
        "--replay",
        "\"a.",
        "--save",
        SAVE,
    ]);
    assert_eq!(
        start["quest_route"],
        json!([{"map":"lab","region":[1,0]},{"map":"haz_sar_b_1","region":[2,0]}])
    );
    assert_eq!(start["community_report"]["received"], 1);
    assert_eq!(start["npcs"][0]["quest"]["status"], "active");
    assert_eq!(
        start["item_instances"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|it| it["id"] == "black_box" && it["position"] == start["player"])
            .count(),
        1
    );
    assert_eq!(start, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// A separate process must retain the merchant's newly accepted task and
/// future garage without granting a prospectus before meeting its foreman.
#[test]
fn ranch_prospectus_checkpoint_reserves_the_garage() {
    let crt = Sandbox::pinned("");
    let start = crt.replay(&[
        "--campaign",
        "--quest-id",
        "MISSION_FREE_MERCHANTS_EVAC_3",
        "--replay",
        "\"a.",
        "--save",
        SAVE,
    ]);
    assert_eq!(
        start["quest_route"],
        json!([{"map":"ranch_camp","region":[1,0]},{"map":"evac_center_8","region":[2,0]}])
    );
    assert_eq!(start["community_report"]["received"], 0);
    assert_eq!(start["npcs"][0]["quest"]["status"], "active");
    assert!(start.get("ranch_prospectus").is_none());
    assert_eq!(start, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Confirm that reserving the supply field includes both laboratory
/// assignments without giving the survivor a scavenger's tool on startup.
#[test]
fn supply_drop_checkpoint_keeps_the_doctor_and_laboratories() {
    let crt = Sandbox::pinned("");
    let start = crt.replay(&[
        "--campaign",
        "--quest-id",
        "MISSION_SCIENCE_REP_1",
        "--replay",
        "\"a.",
        "--save",
        SAVE,
    ]);
    assert_eq!(
        start["quest_route"]
            .as_array()
            .unwrap()
            .iter()
            .take(3)
            .map(|v| v["map"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["field", "lab", "ice_lab"]
    );
    assert_eq!(start["community_report"]["received"], 0);
    assert!(start.get("supply_drop").is_none());
    assert_eq!(start, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// A direct cleanup job gives three identity cards once. A second process
/// must retain the same issuer and reject attempts to collect them again.
#[test]
fn lab_routes_checkpoint_preserves_the_scientist_and_three_cards() {
    let crt = Sandbox::pinned("");
    let start = crt.replay(&[
        "--campaign",
        "--quest-id",
        "MISSION_TCL_CLEANUP_1",
        "--replay",
        "\"a.",
        "--save",
        SAVE,
    ]);
    assert_eq!(start["quest_giver"], "NPC_scientistquestgiver_docmission");
    assert_eq!(
        start["quest_route"],
        json!([{"map":"lab_mutagen_6_level","region":[1,0]}])
    );
    assert_eq!(start["community_report"]["received"], 3);
    assert_eq!(
        start["item_instances"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|it| it["id"] == "id_science" && it["position"] == start["player"])
            .count(),
        3
    );
    assert_eq!(start, crt.replay(&["--load", SAVE, "--replay", ""]));
    let bytes = fs::read(crt.dir.join(SAVE)).unwrap();
    crt.reject(&["--load", SAVE, "--replay", "\"a.", "--save", SAVE]);
    assert_eq!(bytes, fs::read(crt.dir.join(SAVE)).unwrap());
}

/// Use a separate process to check the accepted hospital assignment,
/// including the two issued items and the still-unvisited destination.
#[test]
fn hospital_blood_checkpoint_preserves_the_issued_items_and_route() {
    let crt = Sandbox::pinned("");
    let start = crt.replay(&[
        "--campaign",
        "--quest-id",
        "MISSION_GET_ZOMBIE_BLOOD_ANAL",
        "--replay",
        "\"a.",
        "--save",
        SAVE,
    ]);
    assert_eq!(
        start["quest_route"],
        json!([{"map":"hospital","region":[1,0]}])
    );
    assert_eq!(start["community_report"]["received"], 2);
    assert_eq!(start["npcs"][0]["quest"]["status"], "active");
    assert!(start.get("hospital_analysis").is_none());
    assert_eq!(start, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Reopen the received kit with a fresh executable. Reject an early
/// payment or duplicate acceptance without overwriting the original slot.
#[test]
fn convoy_checkpoint_keeps_the_kit_and_card_until_the_report() {
    let crt = Sandbox::pinned("");
    let start = crt.replay(&[
        "--campaign",
        "--seed",
        "42",
        "--quest-id",
        "MISSION_ROBOFAC_INTERCOM_2",
        "--replay",
        "\"a.",
        "--save",
        SAVE,
    ]);
    assert_eq!(start["quest_giver"], "robofac_intercom");
    assert_eq!(
        start["quest_route"][0],
        json!({"map":"road_ew","region":[1,0]})
    );
    assert_eq!(
        start["quest_route"][1],
        json!({"map":"hub_01","region":[2,0]})
    );
    assert_eq!(start["community_report"]["received"], 2);
    let log = &start["mission_convoy"];
    assert_eq!(log["active"], true);
    assert_eq!(log["ready"], false);
    assert_eq!(log["on_site"], false);
    assert!(log["download"].is_null() && start.get("factory_camp").is_none());
    for (field, id) in [("kit", "mind_splicer"), ("issued_card", "data_card")] {
        let item = instance(&start, log[field].as_u64().unwrap());
        assert_eq!(item["id"], id);
        assert_eq!(item["position"], start["player"]);
    }
    let bytes = fs::read(crt.dir.join(SAVE)).unwrap();
    assert_eq!(start, crt.replay(&["--load", SAVE, "--replay", ""]));
    for keys in ["\"a.", "\"c."] {
        crt.reject(&["--load", SAVE, "--replay", keys, "--save", SAVE]);
        assert_eq!(bytes, fs::read(crt.dir.join(SAVE)).unwrap());
    }
}

/// A direct intercom offer reserves its eastern tower. Reloading the
/// accepted job cannot grant an earlier reward or a free template.
#[test]
fn photonics_checkpoint_preserves_the_unvisited_tower() {
    let crt = Sandbox::pinned("");
    let start = crt.replay(&[
        "--campaign",
        "--quest-id",
        "MISSION_ROBOFAC_INTERCOM_3",
        "--replay",
        "\"a.",
        "--save",
        SAVE,
    ]);
    assert_eq!(start["quest_giver"], "robofac_intercom");
    assert_eq!(
        start["quest_route"][0],
        json!({"map":"office_tower_collapsed","region":[1,0]})
    );
    assert_eq!(start["npcs"][0]["quest"]["status"], "active");
    assert_eq!(start["community_report"]["received"], 0);
    assert!(start["item_instances"]
        .as_array()
        .unwrap()
        .iter()
        .all(|i| i["id"] != "template_photonics" && i["id"] != "RobofacCoin"));
    assert_eq!(start, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// A process restart keeps the unfulfilled intercom request, without
/// generating either the lab document or its payment at the shelter.
#[test]
fn anomaly_checkpoint_requires_recovery_at_the_physics_lab() {
    let crt = Sandbox::pinned("");
    let start = crt.replay(&[
        "--campaign",
        "--quest-id",
        "MISSION_ROBOFAC_INTERCOM_4",
        "--replay",
        "\"a.",
        "--save",
        SAVE,
    ]);
    assert_eq!(start["quest_giver"], "robofac_intercom");
    assert_eq!(
        start["quest_route"],
        json!([{"map":"physics_microlab","region":[1,0]}])
    );
    assert!(start["item_instances"]
        .as_array()
        .unwrap()
        .iter()
        .all(|it| it["id"] != "physics_anomaly_epsilon" && it["id"] != "RobofacCoin"));
    assert_eq!(start, crt.replay(&["--load", SAVE, "--replay", ""]));
    let bytes = fs::read(crt.dir.join(SAVE)).unwrap();
    crt.reject(&["--load", SAVE, "--replay", "\"c.", "--save", SAVE]);
    assert_eq!(bytes, fs::read(crt.dir.join(SAVE)).unwrap());
}

/// Ask the real client to accept an intercom job and compare the audit
/// with the playable route. A field offer must still require a visit.
#[test]
fn mission_audit_distinguishes_acceptance_from_a_field_visit() {
    let crt = Sandbox::pinned("");
    let id = "MISSION_ROBOFAC_INTERCOM_4";
    let audit = crt.replay(&["--audit-mission", id]);
    assert_eq!(audit["seed"], 42);
    for key in [
        "checked",
        "started",
        "shelter_accepted",
        "active",
        "resumed",
    ] {
        assert_eq!(audit[key], 1, "{key}: {audit}");
    }
    let record = &audit["missions"][id];
    let played = crt.replay(&["--campaign", "--quest-id", id, "--replay", "\"a."]);
    assert_eq!(record["origin"], "shelter");
    assert_eq!(record["issuer"], played["quest_giver"]);
    assert_eq!(record["route"][0]["map"], played["quest_route"][0]["map"]);
    assert_eq!(
        record["route"][0]["region"],
        played["quest_route"][0]["region"]
    );
    assert_eq!(
        record["route"][0]["floors"],
        json!([-10, -6, -4, -3, -2, -1, 0])
    );
    assert!(record.get("error").is_none());
    let field = "MISSION_OLD_GUARD_NEC_COMMO_1";
    let data = crt.replay(&[
        "--audit-mission",
        field,
        "--seed",
        "7",
        "--mods",
        "speedydex",
    ]);
    assert_eq!(data["seed"], 7);
    assert_eq!(data["field_issuers"], 1);
    assert_eq!(data["active"], 0);
    let offer = &data["missions"][field];
    assert_eq!(offer["origin"], "field");
    assert_eq!(offer["issuer"], "old_guard_necropolis_commo");
    assert_eq!(offer["route"][0]["map"], "Necropolis");
    assert_eq!(offer["active"], false);
    assert_eq!(offer["resumed"], true);
    assert_eq!(fs::read_dir(&crt.dir).unwrap().count(), 0);
}

/// A chain uses the campaign resolver, including automatic visits. A ranch
/// terminator is not an offer and a repeated job cannot make the audit loop.
#[test]
fn mission_audit_traces_the_resolved_offer_sequence() {
    let crt = Sandbox::new("");
    let chain = |id: &str| crt.replay(&["--audit-mission", id])["missions"][id]["chain"].clone();
    let ranch: Vec<_> = (1..=17)
        .map(|n| format!("MISSION_RANCH_FOREMAN_{n}"))
        .collect();
    assert_eq!(chain(&ranch[0]), json!(ranch));
    let radio = "MISSION_ROBOFAC_MERC_1_RADIO";
    assert_eq!(
        chain(radio),
        json!([radio, "MISSION_ROBOFAC_MERC_1_RETURN_TO_HUB"])
    );
    let claire = "MISSION_ISHERWOOD_CLAIRE_1";
    assert_eq!(
        chain(claire),
        json!([
            claire,
            "MISSION_ISHERWOOD_CLAIRE_2",
            "MISSION_ISHERWOOD_CLAIRE_3"
        ])
    );
    assert_eq!(fs::read_dir(&crt.dir).unwrap().count(), 0);
}

/// An unplayable definition belongs in the report. Misspelled ids and
/// conflicting commands are usage errors and must leave existing saves alone.
#[test]
fn mission_audit_rejects_ambiguous_commands_without_writing_slots() {
    let crt = Sandbox::pinned("");
    fs::write(crt.dir.join(SAVE), b"untouched").unwrap();
    for args in [
        &["--audit-mission"][..],
        &["--audit-mission", "unknown-id"],
        &["--audit-missions", "--audit-mission", JOB],
        &["--audit-missions", "--campaign"],
        &["--audit-missions", "--replay", ""],
        &["--audit-missions", "--save", SAVE],
        &["--audit-mission", JOB, "--autosave", SAVE],
        &["--load", SAVE, "--audit-mission", JOB],
        &["--audit-mission", JOB, "--lua-mods", "bn"],
        &["--audit-mission", JOB, "--manual-pickup"],
    ] {
        crt.reject(args);
    }
    let report = crt.replay(&["--audit-mission", "MISSION_NULL"]);
    let def = &report["missions"]["MISSION_NULL"];
    assert_eq!(report["checked"], 1);
    assert_eq!(report["started"], 0);
    assert_eq!(def["resumed"], false);
    assert!(def["error"].as_str().unwrap().contains("campaign setup"));
    assert_eq!(fs::read(crt.dir.join(SAVE)).unwrap(), b"untouched");
    assert_eq!(fs::read_dir(&crt.dir).unwrap().count(), 1);
}

/// Start every catalog entry, preserving the distinction between automatic
/// assignments, shelter offers and the three underground contacts. Only
/// the end marker and the obsolete nurse entry may fail before a replay.
#[test]
#[ignore = "extended release check for all BN mission starts and checkpoint restores"]
fn mission_audit_covers_each_entry_once() {
    let crt = Sandbox::new("");
    let report = crt.replay(&["--seed", "42", "--audit-missions"]);
    let missions = report["missions"].as_object().unwrap();
    let list = crt.success(&["--list-missions"]);
    assert_eq!(missions.len(), 177);
    assert_eq!(missions.len(), list.lines().count());
    let mut rejected = Vec::new();
    for id in list.lines() {
        let record = &missions[id];
        if record.get("error").is_some() {
            rejected.push(id);
            assert_eq!(record["active"], false);
            assert_eq!(record["resumed"], false);
            assert!(record["origin"].is_null());
            continue;
        }
        let chain = record["chain"].as_array().unwrap();
        assert_eq!(chain[0], id);
        let mut seen = std::collections::BTreeSet::new();
        for step in chain {
            let key = step.as_str().unwrap();
            assert!(seen.insert(key), "duplicate step {key} from {id}");
            assert_eq!(missions[key]["resumed"], true, "{id} -> {key}");
        }
        assert_eq!(record["resumed"], true, "{id}");
        assert_eq!(record["active"], record["origin"] != "field", "{id}");
        assert_eq!(
            record["issuer"].is_null(),
            record["origin"] == "scenario",
            "{id}"
        );
    }
    rejected.sort_unstable();
    assert_eq!(rejected, ["MISSION_NULL", "MISSION_RANCH_NURSE_10"]);
    for (key, expected) in [
        ("checked", 177),
        ("started", 175),
        ("shelter_accepted", 163),
        ("scenarios", 9),
        ("field_issuers", 3),
        ("active", 172),
        ("resumed", 175),
    ] {
        assert_eq!(report[key], expected, "{key}");
    }
    let id = "MISSION_HEIST_DRIVER";
    let single = crt.replay(&["--audit-mission", id]);
    assert_eq!(single["missions"][id], missions[id]);
    assert_eq!(single["scenarios"], 1);
    assert_eq!(missions[id]["route"][0]["map"], "bank");
    assert_eq!(fs::read_dir(&crt.dir).unwrap().count(), 0);
}

/// Decline the inhaler credit from a suspended reply in a fresh process.
/// Verify the resident, saved choice, and refusal to complete twice.
#[test]
fn mission_payment_survives_a_restart_without_double_credit() {
    let crt = Sandbox::pinned("");
    let mut start = vec![
        "--campaign",
        "--quest-id",
        "MISSION_GET_INHALER",
        "--shelter-item",
        "inhaler",
        "--seed",
        "42",
        "--replay",
    ];
    let mut opening = start.clone();
    opening.extend(["\"a.\"u", "--save", SAVE]);
    let before = crt.replay(&opening);
    assert!(before.get("volunteer_opinions").is_none());
    let report = crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    assert_eq!(report["community_report"]["input"], "volunteer");
    assert_eq!(report["npcs"][0]["credit"], 0);
    assert_eq!(
        report["mission_rewards"]["residents"]["1"]["investigate_noises"],
        true
    );
    let change = &report["volunteer_opinions"]["1"];
    assert_eq!(change["trust"], 9);
    assert_eq!(change["waived_credit"], 150000);
    assert_eq!(change["fear"], -1);
    assert_eq!(change["anger"], -1);
    assert!(matches!(change["value"].as_u64(), Some(12 | 13)));
    start.push("\"a.\"u.");
    assert_eq!(report, crt.replay(&start));
    let slot = fs::read(crt.dir.join(SAVE)).unwrap();
    for retry in ["\"c.", "\"u."] {
        crt.reject(&["--load", SAVE, "--replay", retry, "--save", SAVE]);
        assert_eq!(slot, fs::read(crt.dir.join(SAVE)).unwrap());
    }
    assert_eq!(report, crt.replay(&["--load", SAVE, "--replay", ""]));
}
