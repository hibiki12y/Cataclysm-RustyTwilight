//! Match the BN city fixture. Only travel is shortened. A pre-existing
//! lookalike at the house shares the target's species and name.
use super::*;
use crate::{community::NativeObjective, MonsterAttitude};

const DOG: &str = "MISSION_RESCUE_DOG";
const MOM: &str = "MISSION_KILL_ZOMBIE_MOM";
const HOUSE: [i32; 3] = [116, 100, 0];
const NAME: &str = "Tom";

mod escort;

fn source(job: &str) -> BnSave {
    saved_city(job, false)
}

fn saved_city(job: &str, assigned_dog: bool) -> BnSave {
    let species = if job == DOG { "mon_dog" } else { "mon_zombie" };
    let mut player = json!({"turn":43200,"player":{"id":1,"name":"Scout","abs_pos":[2410,2411,0],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,"worn":[{"typeid":"jacket_leather"}]},
        "active_monsters":[{"typeid":species,"unique_name":NAME,"pos_abs":[2787,2404,0],"hp":1,"speed":1}]});
    let mut master = json!({"next_mission_id":3,"active_missions":[{"uid":2,"type_id":job,
        "npc_id":2,"player_id":-1,"status":"yet_to_start","deadline":0,
        "target_npc_id":-1,"follow_up":"MISSION_NULL"}]});
    let mut region = json!({"layers":vec![json!([["field",32400]]);21],
        "cities":[{"x":105,"y":100,"size":1,"name":"Near"},{"x":113,"y":100,"size":3,"name":"Larger"}],
        "npcs":[{"id":2,"name":"Keeper","abs_pos":[2409,2411,0],"my_fac":"no_faction","myclass":"NC_SCAVENGER",
        "attitude":1,"str_max":9,"op_of_u":{"trust":40},"inv":[],
        "chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR","missions":[2],"mission_selected":2},
        "body":{"torso":{"hp_cur":83,"hp_max":87}}}]});
    if assigned_dog {
        player["player"]["active_mission"] = json!(2);
        player["player"]["active_missions"] = json!([2]);
        player["player"]["inv"] = json!([{"typeid":"dog_whistle"}]);
        player["active_monsters"].as_array_mut().unwrap().push(
            json!({"typeid":"mon_dog","pos_abs":[2796,2412,0],"mission_id":2,"unique_name":"Rover","hp":17,"friendly":-1}));
        master["active_missions"][0]["status"] = json!("in_progress");
        master["active_missions"][0]["player_id"] = json!(1);
        master["active_missions"][0]["target"] = json!(HOUSE);
        region["npcs"][0]["chatbin"]["missions"] = json!([]);
        region["npcs"][0]["chatbin"]["missions_assigned"] = json!([2]);
    }
    region["layers"][10] = json!([
        ["field", 18105],
        ["house_01_north", 1],
        ["field", 10],
        ["house_01_north", 2],
        ["field", 14282]
    ]);
    fixture_with_maps(player, master, region, |root| {
        for x in 100..=117 {
            let mut rows = Vec::new();
            for dy in 0..=1 {
                for dx in 0..=1 {
                    rows.push(json!({"version":30,"coordinates":[2*x+dx,200+dy,0],"terrain":[["t_floor",144]]}));
                }
            }
            std::fs::write(
                root.join(format!("maps/3.3.0/{x}.100.0.map")),
                serde_json::to_vec(&rows).unwrap(),
            )
            .unwrap();
        }
    })
}

fn city(save: &BnSave, name: Option<&str>) -> World<'static> {
    game(save, name, false)
}

fn game(save: &BnSave, name: Option<&str>, travel: bool) -> World<'static> {
    let d = &data().data;
    let sites = save.native_city_sites(42);
    assert_eq!(sites.get(DOG), Some(&HOUSE));
    assert_eq!(sites.get(MOM), Some(&HOUSE));
    let mut w = save.build_nearby(d).unwrap();
    w.enable_lifecycle(42).unwrap();
    w.import_bn_save(save).unwrap();
    if travel {
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
    }
    w.enable_vehicles(d.vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    save.populate_nearby(&mut w).unwrap();
    rules(&mut w, Some(save), 42);
    w.enable_mission_claims().unwrap();
    w.enable_native_tracker(None).unwrap();
    w.enable_native_horde(None, 42).unwrap();
    w.enable_native_packs(Default::default(), 42).unwrap();
    w.enable_native_city_jobs(sites, name.map(str::to_owned), 42)
        .unwrap();
    if travel {
        w.enable_native_rescue_dogs().unwrap();
    }
    w
}

fn to_house(w: &mut World<'_>) {
    let zone = w
        .zones
        .parked
        .iter()
        .find(|(_, z)| z.monsters.len() == 2)
        .unwrap()
        .0
        .clone();
    w.enter_zone(&zone, None).unwrap();
    assert_eq!(
        w.map().absolute_position(w.monsters()[1].position),
        Some([2796, 2412, 0])
    );
}

/// A friendly dog is visible beside a decoy. Only killing the designated
/// dog fails the mission. A live dog and the whistle survive reporting.
#[test]
fn native_city_rescue_gives_a_whistle_and_requires_the_living_dog() {
    let start = city(&source(DOG), Some(NAME));
    let mut w = start.clone();
    assert!(w.native_city_target(2).is_none());
    assert!(w.mission_target_available(1, 0));
    let supplies = w.interact_npc(1, NpcAction::Accept).unwrap();
    assert_eq!(supplies.received.len(), 1);
    let whistle = supplies.received[0];
    assert_eq!(w.item_id(w.instance(whistle).unwrap().kind), "dog_whistle");
    assert!(w.instance(whistle).unwrap().position.is_none());
    assert!(!w.quest_ready(1));
    assert_eq!(w.native_city_target(2), Some(HOUSE));
    assert!(w.native_mother_name(2).is_none());
    w.recruit_follow(1).unwrap();
    w.advance_time(100).unwrap();
    let mut w = resume(&start, &w);
    to_house(&mut w);
    assert!(w.monsters()[1].is_rescue_dog());
    assert_eq!(
        w.monsters()[1].attitude(w.player()),
        MonsterAttitude::Friend
    );
    assert!(w.monsters()[1].pet_name().is_none());
    assert!(!w.monsters()[0].is_rescue_dog());
    assert!(w.kill_monster(0));
    let mut w = resume(&start, &w);
    assert!(w.quest_ready(1));
    let mut lost = w.clone();
    assert!(lost.kill_monster(0));
    let mut lost = resume(&start, &lost);
    assert_eq!(
        lost.npc(1).unwrap().quest.as_ref().unwrap().status,
        QuestStatus::Failed
    );
    assert!(lost.native_city_target(2).is_none());
    assert!(lost.interact_npc(1, report()).is_err());
    assert!(lost.instance(whistle).is_some());
    // The giver joined the party for the trip. Companions settle directly.
    assert_eq!(w.mission_trade_credit_at(1, 0), None);
    let reward = w.interact_npc(1, report()).unwrap();
    assert_eq!(reward.completed.as_deref(), Some(DOG));
    assert_eq!(reward.credit, 0);
    let w = resume(&start, &w);
    assert!(w.native_city_target(2).is_none());
    assert!(w.instance(whistle).is_some());
    assert_eq!(w.monsters().len(), 1);
    assert_eq!(
        w.monsters()[0].attitude(w.player()),
        MonsterAttitude::Friend
    );
}

/// A second zombie has the same name. Check that killing only the real
/// mother advances the correct UID and that a changed name fails replay.
#[test]
fn native_city_kill_matches_the_mother_by_assignment() {
    let save = source(MOM);
    let start = city(&save, Some(NAME));
    let mut w = start.clone();
    assert!(w.native_mother_name(2).is_none());
    assert!(w
        .interact_npc(1, NpcAction::Accept)
        .unwrap()
        .received
        .is_empty());
    let mut w = resume(&start, &w);
    assert_eq!(w.native_mother_name(2), Some(NAME));
    assert_eq!(w.native_city_target(2), Some(HOUSE));
    assert!(w.mission_claim_chance(1, 0).is_some());
    to_house(&mut w);
    assert!(w
        .monsters()
        .iter()
        .all(|m| w.mission_monster_name(m) == Some(NAME)));
    assert!(w.kill_monster(0));
    let mut w = resume(&start, &w);
    assert!(matches!(
        w.native_objective(2),
        Some(NativeObjective::Hunt { slain: 0, total: 1 })
    ));
    let mut changed = city(&save, Some("Other"));
    let before = bytes(&changed);
    assert!(changed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(bytes(&changed), before);
    assert!(w.kill_monster(0));
    let mut w = resume(&start, &w);
    assert!(matches!(
        w.native_objective(2),
        Some(NativeObjective::Ready)
    ));
    w.enter_zone("valley", None).unwrap();
    assert_eq!(w.interact_npc(1, report()).unwrap().credit, 120000);
    let mut w = resume(&start, &w);
    assert!(w.native_city_target(2).is_none());
    assert!(w.native_mother_name(2).is_none());
    assert!(w.interact_npc(1, report()).is_err());
}

/// A missing name cannot produce an anonymous stand-in for the mother.
/// Rejected acceptance changes neither the population nor the journal.
#[test]
fn native_city_missing_name_leaves_the_offer_unmodified() {
    let mut w = city(&source(MOM), None);
    assert!(!w.mission_target_available(1, 0));
    let before = bytes(&w);
    assert!(w.interact_npc(1, NpcAction::Accept).is_err());
    assert_eq!(bytes(&w), before);
}
