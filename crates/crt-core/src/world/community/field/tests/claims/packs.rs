//! All objectives start as physical BN offers. Build the intervening
//! submaps as well, so every animal uses the ordinary parked population.
use super::*;
use crate::community::NativeObjective;

const WOLVES: &str = "MISSION_ISHERWOOD_JESSE_1";
const POLYPS: &str = "MISSION_ISHERWOOD_JESSE_2";
const CATS: &str = "MISSION_ISHERWOOD_CLAIRE_3";
const CABIN: [i32; 3] = [111, 100, 0];
const FOREST: [i32; 3] = [116, 100, 0];

fn game(job: &str, crowded: bool) -> World<'static> {
    carrier_game(job, crowded, false)
}

fn carrier_game(job: &str, crowded: bool, directed: bool) -> World<'static> {
    let next = if job == WOLVES {
        POLYPS
    } else {
        "MISSION_NULL"
    };
    let player = json!({"turn":43200,"player":{"id":1,"name":"Scout","abs_pos":[2410,2411,0],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000},"active_monsters":[]});
    let master = json!({"next_mission_id":4,"active_missions":[{"uid":3,"type_id":job,
        "npc_id":2,"player_id":-1,"status":"yet_to_start","deadline":0,
        "target_npc_id":-1,"follow_up":next}]});
    let mut region = json!({"layers":vec![json!([["field",32400]]);21],"npcs":[{"id":2,
        "name":"Giver","abs_pos":[2409,2411,0],"my_fac":"no_faction","myclass":"NC_SCAVENGER",
        "attitude":1,"str_max":9,"op_of_u":{"trust":40},"inv":[],"chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR",
        "missions":[3],"mission_selected":3},"body":{"torso":{"hp_cur":83,"hp_max":87}}}]});
    region["layers"][10] = json!([
        ["field", 18111],
        ["cabin_isherwood", 1],
        ["field", 4],
        ["forest_thick", 1],
        ["field", 14283]
    ]);
    let save = fixture_with_maps(player, master, region, |root| {
        for x in 100..=116 {
            let mut rows = Vec::new();
            for dy in 0..=1 {
                for dx in 0..=1 {
                    let terrain = if x == 100 && crowded {
                        if dx + dy == 0 {
                            json!([["t_wall", 141], ["t_floor", 2], "t_wall"])
                        } else {
                            json!([["t_wall", 144]])
                        }
                    } else {
                        json!([["t_floor", 144]])
                    };
                    rows.push(
                        json!({"version":30,"coordinates":[2*x+dx,200+dy,0],"terrain":terrain}),
                    );
                }
            }
            std::fs::write(
                root.join(format!("maps/3.3.0/{x}.100.0.map")),
                serde_json::to_vec(&rows).unwrap(),
            )
            .unwrap();
        }
    });
    let d = &data().data;
    let sites = save.native_pack_sites(d, 42).unwrap();
    assert_eq!(sites.get(CATS), Some(&CABIN));
    assert_eq!(sites.get(WOLVES), Some(&FOREST));
    assert_eq!(sites.get(POLYPS), Some(&FOREST));
    let mut w = save.build_nearby(d).unwrap();
    w.enable_lifecycle(42).unwrap();
    w.import_bn_save(&save).unwrap();
    if directed {
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
    }
    w.enable_vehicles(d.vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    save.populate_nearby(&mut w).unwrap();
    rules(&mut w, Some(&save), 42);
    w.enable_mission_claims().unwrap();
    w.enable_native_tracker(None).unwrap();
    w.enable_native_horde(None, 42).unwrap();
    w.enable_native_packs(sites, 42).unwrap();
    if directed {
        w.enable_native_city_jobs(Default::default(), None, 42)
            .unwrap();
        w.enable_native_rescue_dogs().unwrap();
        w.enable_native_cat_carriers().unwrap();
        w.enable_native_caged_animals(&save).unwrap();
        w.enable_native_cat_capture(42).unwrap();
    }
    w
}

fn visit(w: &mut World<'_>, kind: &str) {
    let zone = w
        .zones
        .parked
        .iter()
        .find(|(_, z)| z.monsters.iter().any(|m| m.kind.id() == kind))
        .unwrap()
        .0
        .clone();
    w.enter_zone(&zone, None).unwrap();
}

fn kill(w: &mut World<'_>, kind: &str) {
    let index = w
        .monsters()
        .iter()
        .position(|m| m.kind.id() == kind)
        .unwrap();
    assert!(w.kill_monster(index));
}

/// Jesse's second offer uses the same forest. Old wolves cannot qualify
/// for the polyp reward even after leaving the map and reloading.
#[test]
fn native_packs_jesse_assigns_two_independent_waves() {
    let start = game(WOLVES, false);
    let mut w = start.clone();
    assert!(w.native_animal_target(3).is_none());
    assert!(w.zones.parked.values().all(|z| z.monsters.is_empty()));
    w.interact_npc(1, NpcAction::Accept).unwrap();
    let mut w = resume(&start, &w);
    assert_eq!(w.native_animal_target(3), Some(FOREST));
    assert!(w.mission_claim_chance(1, 0).is_some());
    visit(&mut w, "mon_wolf");
    let wolves = w.monsters().len();
    assert!((4..=8).contains(&wolves));
    kill(&mut w, "mon_wolf");
    let mut w = resume(&start, &w);
    w.enter_zone("valley", None).unwrap();
    let reward = w.interact_npc(1, report()).unwrap();
    assert_eq!(
        w.item_id(w.instance(reward.received[0]).unwrap().kind),
        "horse_tack"
    );
    let mut w = resume(&start, &w);
    assert_eq!(w.npc(1).unwrap().other_quests[0].native_uid, Some(4));
    w.interact_npc_quest(1, 1, NpcAction::Accept).unwrap();
    let mut w = resume(&start, &w);
    assert_eq!(w.native_animal_target(4), Some(FOREST));
    visit(&mut w, "mon_flying_polyp");
    assert_eq!(
        w.monsters()
            .iter()
            .filter(|m| m.kind.id() == "mon_wolf")
            .count(),
        wolves - 1
    );
    assert!((3..=6).contains(&(w.monsters().len() + 1 - wolves)));
    kill(&mut w, "mon_wolf");
    assert!(matches!(
        w.native_objective(4),
        Some(NativeObjective::Hunt { slain: 0, total: 1 })
    ));
    kill(&mut w, "mon_flying_polyp");
    let mut w = resume(&start, &w);
    w.enter_zone("valley", None).unwrap();
    w.interact_npc_quest(1, 1, report()).unwrap();
    let mut w = resume(&start, &w);
    assert!(w.last_mission_pet_awarded(1));
    assert_eq!(
        w.monsters()
            .iter()
            .filter(|m| m.pet_name() == Some("Steve"))
            .count(),
        1
    );
    assert_eq!(
        w.mission_variables().unwrap().player["npctalk_var_general_recruit_u_did_jesse_missions"],
        "yes"
    );
    assert!(w.interact_npc_quest(1, 1, report()).is_err());
}

/// Enclose the giver and survivor on two floor squares. With no place for
/// Steve the report still completes and its recruitment flag survives.
#[test]
fn native_packs_crowded_report_omits_only_the_horse() {
    let start = game(POLYPS, true);
    let mut w = start.clone();
    w.interact_npc(1, NpcAction::Accept).unwrap();
    visit(&mut w, "mon_flying_polyp");
    kill(&mut w, "mon_flying_polyp");
    w.enter_zone("valley", None).unwrap();
    assert!(w.near_free(w.player(), 3).is_none());
    w.interact_npc(1, report()).unwrap();
    let w = resume(&start, &w);
    assert!(!w.last_mission_pet_awarded(1));
    assert!(w.monsters().is_empty());
    assert_eq!(
        w.mission_variables().unwrap().player["npctalk_var_general_recruit_u_did_jesse_missions"],
        "yes"
    );
}

/// A living member on the giver's own map can be reported directly.
/// The original cage and every cat survive the unassisted hand-in.
#[test]
fn native_packs_claire_can_witness_an_uncaged_cat() {
    let start = game(CATS, false);
    let mut w = start.clone();
    let cage = w.interact_npc(1, NpcAction::Accept).unwrap().received[0];
    assert_eq!(w.item_id(w.instance(cage).unwrap().kind), "chicken_cage");
    w.recruit_follow(1).unwrap();
    w.advance_time(100).unwrap();
    visit(&mut w, "mon_cat");
    let count = w.monsters().len();
    assert!((3..=6).contains(&count));
    assert!(w.quest_ready(1));
    let reward = w.interact_npc(1, report()).unwrap();
    assert_eq!(
        w.item_id(w.instance(reward.received[0]).unwrap().kind),
        "isherwood_herbal_remedies"
    );
    let w = resume(&start, &w);
    assert_eq!(w.monsters().len(), count);
    assert_eq!(
        w.mission_variables().unwrap().player["npctalk_var_general_recruit_u_did_claire_missions"],
        "yes"
    );
}

/// The physical carrier must travel with the survivor. Removing a cat
/// costs no kill, and a different cage cannot release it on the return.
#[test]
fn native_packs_carrier_releases_the_same_registered_cat() {
    let start = game(CATS, false);
    let mut w = start.clone();
    let cage = w.interact_npc(1, NpcAction::Accept).unwrap().received[0];
    if w.instance(cage).unwrap().position.is_some() {
        assert!(matches!(
            w.apply(Action::Pickup(cage)),
            Outcome::PickedUp(_)
        ));
    }
    assert_eq!(w.native_animal_target(3), Some(CABIN));
    visit(&mut w, "mon_cat");
    let count = w.monsters().len();
    let at = w.monsters()[0].position;
    approach(&mut w, at);
    let (uid, at, release) = w.native_cat_action().unwrap();
    assert_eq!((uid, release), (3, false));
    assert_eq!(w.field_target(), Some((CATS, at, 1)));
    let slot = w
        .monsters()
        .iter()
        .find(|m| m.position == at)
        .unwrap()
        .spawn_index;
    w.interact_field_at(0).unwrap();
    let mut w = resume(&start, &w);
    assert_eq!(w.monsters().len(), count - 1);
    assert_eq!(w.kills, 0);
    assert_eq!(w.native_cat_cage(3), Some(cage));
    assert!(w.native_animal_target(3).is_none());
    assert!(w.quest_ready(1));
    w.enter_zone("valley", None).unwrap();
    assert!(!w.quest_ready(1));
    assert!(w.interact_npc(1, report()).is_err());
    assert!(matches!(w.native_cat_action(), Some((3, _, true))));
    for (key, value) in [
        ("slot", json!(42)),
        ("origin", json!([2410, 2411, 0])),
        ("hp", json!(0)),
        ("cage", json!(0)),
        ("caught_at", json!(0)),
    ] {
        let mut edit = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        edit["community"]["cat_trips"]["3"][key] = value;
        let mut copy = start.clone();
        assert!(
            copy.restore_snapshot(&serde_json::from_value(edit).unwrap(), |_| unreachable!())
                .is_err(),
            "{key}"
        );
        assert_eq!(bytes(&copy), bytes(&start));
    }
    w.apply(Action::Drop {
        id: cage,
        count: 1,
        position: w.player(),
    });
    let mut w = resume(&start, &w);
    assert!(w.native_cat_action().is_none());
    let mut swapped = w.clone();
    let mut items = vec![];
    swapped
        .make_product("chicken_cage", 1, swapped.player(), None, &mut items)
        .unwrap();
    assert!(matches!(
        swapped.apply(Action::Pickup(items[0])),
        Outcome::PickedUp(_)
    ));
    let swapped = resume(&start, &swapped);
    assert_eq!(swapped.native_cat_cage(3), Some(cage));
    assert!(swapped.native_cat_action().is_none());
    let before = bytes(&w);
    assert!(w.interact_field_at(0).is_err());
    assert_eq!(bytes(&w), before);
    assert!(matches!(
        w.apply(Action::Pickup(cage)),
        Outcome::PickedUp(_)
    ));
    w.interact_field_at(0).unwrap();
    let mut w = resume(&start, &w);
    assert_eq!(w.monsters()[0].spawn_index, slot);
    assert!(w.native_cat_cage(3).is_none());
    let mut lost = w.clone();
    kill(&mut lost, "mon_cat");
    let lost = resume(&start, &lost);
    assert_eq!(
        lost.npc(1).unwrap().quest.as_ref().unwrap().status,
        QuestStatus::Failed
    );
    assert!(w.quest_ready(1));
    w.interact_npc(1, report()).unwrap();
    let w = resume(&start, &w);
    assert_eq!(w.monsters()[0].kind.id(), "mon_cat");
    assert!(w.native_cat_action().is_none());
}

/// A newly offered litter has no imported map actor. Release the same
/// injured member on each side of a trip, reloading after every action.
#[test]
fn directed_cat_recaptures_a_generated_litter_member_after_travel() {
    use crate::community::CatOutcome;
    let start = carrier_game(CATS, false, true);
    let mut w = start.clone();
    let cage = w.interact_npc(1, NpcAction::Accept).unwrap().received[0];
    if w.instance(cage).unwrap().position.is_some() {
        assert!(matches!(
            w.apply(Action::Pickup(cage)),
            Outcome::PickedUp(_)
        ));
    }
    visit(&mut w, "mon_cat");
    let home = w.active_zone().to_owned();
    let at = w.monsters()[0].position;
    approach(&mut w, at);
    let (_, at, _) = w.native_cat_action().unwrap();
    let index = w.monsters().iter().position(|m| m.position == at).unwrap();
    let slot = w.monsters()[index].spawn_index;
    w.zombies[index].hp = 2;
    let stamp = w.elapsed_moves();
    let caught = w.interact_native_cat(None).unwrap();
    assert_eq!(caught.outcome, CatOutcome::Captured);
    assert_eq!(caught.cage, cage);
    assert!(w.valid_cat_report(caught));
    for zone in ["valley", home.as_str(), "valley"] {
        w.enter_zone(zone, None).unwrap();
        w = resume(&start, &w);
        assert_eq!(w.caged_cat(cage), Some((3, 2)));
        let released = w.interact_native_cat(None).unwrap();
        assert_eq!(released.outcome, CatOutcome::Released);
        w = resume(&start, &w);
        assert!(w.valid_cat_report(released));
        let cat = w
            .monsters()
            .iter()
            .find(|m| m.position == released.at)
            .unwrap();
        assert_eq!((cat.spawn_index, cat.hp), (slot, 2));
        let dir = Direction::ALL
            .into_iter()
            .find(|&d| w.player().neighbor(d) == Some(released.at))
            .unwrap();
        let recaptured = w.interact_native_cat(Some(dir)).unwrap();
        assert_eq!(recaptured.outcome, CatOutcome::Captured);
        w = resume(&start, &w);
        assert!(w.valid_cat_report(recaptured));
        assert_eq!(w.elapsed_moves(), stamp);
        assert_eq!(w.kills(), 0);
    }
    w.interact_native_cat(None).unwrap();
    let mut w = resume(&start, &w);
    assert!(w.quest_ready(1));
    assert_eq!(
        w.interact_npc(1, report()).unwrap().completed.as_deref(),
        Some(CATS)
    );
    let w = resume(&start, &w);
    assert_eq!(w.monsters().len(), 1);
    assert!(w.native_cat_action().is_none());
}
