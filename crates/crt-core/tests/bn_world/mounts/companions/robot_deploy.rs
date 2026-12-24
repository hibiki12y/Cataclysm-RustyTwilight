//! Inactive robot items are single-use sources of permanent actors.
use super::*;
use crate::mounts::companions::robots::robot_drops::crowd_save;

fn empty_yard(pack: Value) -> Value {
    let mut raw = pen("mon_haulerbot", pack);
    raw["active_monsters"] = json!([]);
    raw["player"]["skills"] = json!({"electronics":6,"computer":6});
    raw
}

fn yard(pack: Value, floor: Value) -> BnSave {
    crowd_save(
        empty_yard(pack),
        json!([["t_floor", 144]]),
        json!([]),
        floor,
    )
}

/// BN's hurt turret drops 90 rounds beside an item with 2,001 damage.
/// Activating that copy leaves the ground rounds alone and loads the
/// survivor's 80. The new turret has 14 HP and can be turned off again.
#[test]
fn a_hurt_turret_redeploys_with_only_the_carried_ammo() {
    let mut raw = deployed("mon_turret_light", json!({"9mmfmj":90}));
    raw["active_monsters"][0]["hp"] = json!(15);
    raw["player"]["skills"] = json!({"electronics":6,"computer":6});
    raw["player"]["inv"] = json!([{"typeid":"9mmfmj","charges":80}]);
    let s = native(raw).unwrap();
    let mut w = reloading(&s);
    let at = w.monsters()[0].position;
    let first = w.monster_origin(&w.monsters()[0]).1;
    assert_eq!(w.deactivate_robot(East).unwrap().damage, 2001);
    let bot = on(&w, at, "bot_turret_light")[0];
    let preview = w.robot_deployment(bot).unwrap();
    assert_eq!(
        (preview.skill, preview.difficulty, preview.moves),
        (12, 6, 100)
    );
    assert_eq!(preview.guaranteed_friendly, Some(true));
    assert_eq!(preview.hp, 14);
    let mut w = reloaded(&s, &w);
    let start = w.elapsed_moves();
    let cost = w.elapsed_cost(100);
    let report = w.deploy_robot(bot, Some(East)).unwrap().unwrap();
    assert_eq!(w.elapsed_moves() - start, u64::from(cost));
    assert_eq!(
        (report.position, report.hp, report.friendly, report.pet),
        (at, 14, true, false)
    );
    assert!(w.instance(bot).is_none() && w.robot_item(bot).is_none());
    assert_eq!(carried_rounds(&w, "9mmfmj"), 0);
    assert_eq!(units(&w, at, "9mmfmj"), 90);
    assert_eq!(turret_ammo(&w), [("9mmfmj".into(), 80)]);
    let mut w = reloaded(&s, &w);
    let m = &w.monsters()[0];
    assert_ne!(first, w.monster_origin(m).1);
    assert!(m.deployed_robot() && m.bn_friendly() && !m.bn_pet_effect());
    assert_eq!((m.hp, m.max_hp()), (14, 30));
    assert_eq!(w.robot_reload(East).unwrap().slots[0].loaded, 80);
    assert!(!w.deactivate_robot(East).unwrap().friendly_spawn);
    assert_eq!(w.kills(), 0);
    assert!(w.monsters().is_empty());
    assert_eq!(units(&w, at, "9mmfmj"), 170);
    let mut w = reloaded(&s, &w);
    let other = on(&w, at, "bot_turret_light")[0];
    assert_ne!(bot, other);
    w.deploy_robot(other, Some(East)).unwrap().unwrap();
    assert!(turret_ammo(&w).is_empty());
    assert_eq!(units(&w, at, "9mmfmj"), 170);
    reloaded(&s, &w);
}

/// A 360 kg hauler can be activated from a neighboring floor stack.
/// Check the pet effect, renamed copy, free cancellation and original
/// identity across two shutdowns and a placement on a different tile.
#[test]
fn bolt_keeps_its_name_and_pet_mark_without_being_picked_up() {
    let s = yard(
        json!([]),
        json!([6,5,[{"typeid":"bot_haulerbot",
        "item_vars":{"item_label":"Bolt"},"item_tags":["SPAWN_FRIENDLY"]}]]),
    );
    let mut w = reloading(&s);
    let id = ids(&w, "bot_haulerbot")[0];
    assert!(w.instance(id).unwrap().position.is_some());
    let before = state(&w);
    assert!(w.deploy_robot(id, None).is_err());
    assert_eq!(state(&w), before);
    let report = w.deploy_robot(id, Some(South)).unwrap().unwrap();
    assert!(report.pet && report.friendly);
    assert_eq!(report.hp, 120);
    let mut w = reloaded(&s, &w);
    let m = &w.monsters()[0];
    assert_eq!(m.position, w.player().neighbor(South).unwrap());
    assert_eq!(m.pet_effect_seconds(), Some(1));
    assert_eq!(w.pet_display_name(m), Some("Bolt"));
    assert!(w.robot_card(South).is_none());
    w.rename_pet(South, "번개").unwrap();
    let mut w = reloaded(&s, &w);
    let off = w.deactivate_robot(South).unwrap();
    assert!(off.friendly_spawn);
    assert_eq!(off.label.as_deref(), Some("번개"));
    let mut w = reloaded(&s, &w);
    let id = ids(&w, "bot_haulerbot")[0];
    w.deploy_robot(id, Some(East)).unwrap().unwrap();
    let w = reloaded(&s, &w);
    assert_eq!(w.pet_display_name(&w.monsters()[0]), Some("번개"));
}

/// Pin BN's one free square for random placement and also close it.
/// A blocked drone or a manually placed turret must spend nothing,
/// including when an actor occupies the otherwise passable destination.
#[test]
fn automatic_and_manual_placement_require_a_free_neighbor() {
    for open in [false, true] {
        let tiles = if open {
            json!([["t_wall", 65], ["t_floor", 2], ["t_wall", 77]])
        } else {
            json!([["t_wall", 65], "t_floor", ["t_wall", 78]])
        };
        let s = crowd_save(
            empty_yard(json!([{"typeid":"bot_grenade_hack"},
            {"typeid":"bot_turret_light"},{"typeid":"9mmfmj","charges":30}])),
            tiles,
            json!([]),
            json!([]),
        );
        let mut w = reloading(&s);
        let drone = ids(&w, "bot_grenade_hack")[0];
        let turret = ids(&w, "bot_turret_light")[0];
        let before = state(&w);
        assert_eq!(w.deploy_robot(turret, Some(West)).unwrap(), None);
        assert!(w.deploy_robot(drone, Some(East)).is_err());
        assert_eq!(state(&w), before);
        let cost = w.elapsed_cost(60);
        let result = w.deploy_robot(drone, None).unwrap();
        if open {
            let placed = result.unwrap();
            assert_eq!(placed.position, w.player().neighbor(East).unwrap());
            assert_eq!(
                (placed.hp, placed.moves, placed.friendly, placed.pet),
                (10, 60, true, false)
            );
            assert_eq!(w.elapsed_moves(), u64::from(cost));
            assert!(w.instance(drone).is_none());
            assert!(w.robot_shutdown(East).unwrap().ammo.is_empty());
            assert!(w.robot_reload(East).is_none());
            let before = state(&w);
            assert_eq!(w.deploy_robot(turret, Some(East)).unwrap(), None);
            assert_eq!(state(&w), before);
        } else {
            assert_eq!(result, None);
            assert_eq!(state(&w), before);
        }
        reloaded(&s, &w);
    }
}

/// Force hostility on the second of two otherwise identical items. Even
/// perfect skill and a pet mark cannot override it. Only the chosen copy
/// and the first 90 loose rounds disappear.
#[test]
fn a_hostile_turret_takes_ammo_before_the_programming_check() {
    let s = yard(
        json!([{"typeid":"bot_turret_light"},
        {"typeid":"bot_turret_light","damaged":4000,"item_tags":["SPAWN_FRIENDLY","SPAWN_HOSTILE"],
        "item_vars":{"item_label":"Tripwire"}},{"typeid":"9mmfmj","charges":50},
        {"typeid":"9mmfmj","charges":60},{"typeid":"9mm","charges":7}]),
        json!([]),
    );
    let mut w = reloading(&s);
    let bots = ids(&w, "bot_turret_light");
    let preview = w.robot_deployment(bots[1]).unwrap();
    assert_eq!(preview.guaranteed_friendly, Some(false));
    let report = w.deploy_robot(bots[1], Some(East)).unwrap().unwrap();
    assert!(!report.friendly && !report.pet);
    assert_eq!(report.hp, 1);
    let w = reloaded(&s, &w);
    let m = &w.monsters()[0];
    assert!(!m.bn_friendly() && !m.bn_pet_effect());
    assert_eq!(w.mission_monster_name(m), Some("Tripwire"));
    assert!(w.robot_shutdown(East).is_none());
    assert!(w.robot_reload(East).is_none());
    assert_eq!(ids(&w, "bot_turret_light"), [bots[0]]);
    assert_eq!(turret_ammo(&w), [("9mmfmj".into(), 90)]);
    assert_eq!(carried_rounds(&w, "9mmfmj"), 20);
    assert_eq!(carried_rounds(&w, "9mm"), 7);
}

/// Exercise every concrete base robot, including inherited mech flags.
/// One floor pile is cloned before each activation so no other robot can
/// crowd it out. Regenerate every living actor from its own checkpoint.
#[test]
fn every_inactive_robot_can_be_placed_and_restored() {
    let items: Vec<Value> = serde_json::from_str(include_str!(
        "../../../../../../data/json/items/corpses/inactive_bots.json"
    ))
    .unwrap();
    let mut pile = Vec::new();
    let mut actions = Vec::new();
    for item in items {
        if item["use_action"]["type"] != "place_monster" {
            continue;
        }
        pile.push(json!({"typeid":item["id"],"item_tags":["SPAWN_FRIENDLY"]}));
        actions.push(item);
    }
    assert_eq!(actions.len(), 41);
    let s = yard(json!([]), json!([5, 6, pile]));
    let original = reloading(&s);
    let mut random = 0;
    let mut pets = 0;
    for item in actions {
        let id = item["id"].as_str().unwrap();
        let action = &item["use_action"];
        let mut w = original.clone();
        let copy = ids(&w, id)[0];
        let plan = w
            .robot_deployment(copy)
            .unwrap_or_else(|| panic!("{id}: {:?}", data().item_definition(id).unwrap().flags));
        let direction = (action["place_randomly"] != true).then_some(East);
        assert_eq!(plan.random, direction.is_none(), "{id}");
        assert_eq!(plan.monster, action["monster_id"], "{id}");
        assert_eq!(plan.is_pet, action["is_pet"] == true, "{id}");
        assert_eq!(plan.guaranteed_friendly, Some(true), "{id}");
        let result = w.deploy_robot(copy, direction).unwrap().unwrap();
        assert_eq!(json!(result.moves), action["moves"], "{id}");
        assert_eq!(result.pet, plan.is_pet, "{id}");
        assert!(result.friendly, "{id}");
        assert!(w.instance(copy).is_none(), "{id}");
        let w = resume_from(original.clone(), &w);
        assert_eq!(w.monsters().len(), 1, "{id}");
        let m = &w.monsters()[0];
        assert_eq!(m.kind.id(), plan.monster, "{id}");
        assert_eq!(m.hp, m.max_hp(), "{id}");
        assert!(m.bn_friendly(), "{id}");
        assert_eq!(m.bn_pet_effect(), plan.is_pet, "{id}");
        assert!(w.robot_ammo(m).is_empty(), "{id}");
        random += usize::from(plan.random);
        pets += usize::from(plan.is_pet);
    }
    assert_eq!((random, pets), (8, 5));
}

/// Test each exclusion on a real imported copy. The flagged, distant or
/// sealed copies must survive refusals and the older campaign has no action.
#[test]
fn only_a_loose_accessible_inactive_copy_can_be_used() {
    let s = crowd_save(
        empty_yard(json!([{"typeid":"bot_manhack","active":true},
            {"typeid":"bot_manhack","item_tags":["RADIO_MOD"]},
            {"typeid":"bot_manhack","item_vars":{"place_monster_override":"mon_dog"}}])),
        json!([["t_floor", 144]]),
        json!([[6, 5, "f_rubble"]]),
        json!([6,5,[{"typeid":"bot_manhack"}],7,5,[{"typeid":"bot_manhack"}],
            6,6,[{"typeid":"bot_manhack"}]]),
    );
    let mut w = reloaded(&s, &reloading(&s));
    let old = current(&s);
    let before = state(&w);
    let mut usable = Vec::new();
    let copies = ids(&w, "bot_manhack");
    assert_eq!(copies.len(), 6);
    for id in copies {
        assert!(old.robot_deployment(id).is_none());
        if w.robot_deployment(id).is_some() {
            usable.push(w.instance(id).unwrap().position);
        } else {
            assert!(w.deploy_robot(id, None).is_err());
        }
    }
    assert_eq!(
        usable,
        [w.player().neighbor(crt_core::Direction::SouthEast)]
    );
    assert_eq!(state(&w), before);
}

/// Give the turret a wieldable melee profile in a data overlay. Its new
/// damage level combines with the precise BN damage and the hand empties.
#[test]
fn a_wielded_robot_keeps_its_wear_and_releases_the_hand() {
    let catalog = robot_drops::extended_catalog(
        "wielded-robot",
        json!([{
            "type":"GENERIC","id":"bot_turret_light","copy-from":"bot_turret_light"
        }]),
    );
    robot_drops::with_catalog(catalog, || {
        let mut raw = empty_yard(json!([]));
        raw["player"]["weapon"] = json!({"typeid":"bot_turret_light","damaged":2001});
        let s = native(raw).unwrap();
        let mut w = reloading(&s);
        let id = w.weapon_instance().unwrap();
        assert_eq!(w.robot_deployment(id).unwrap().hp, 14);
        assert_eq!(w.damage_weapon(id), Some(false));
        let mut w = reloaded(&s, &w);
        assert_eq!(w.robot_deployment(id).unwrap().hp, 7);
        assert_eq!(w.deploy_robot(id, Some(East)).unwrap().unwrap().hp, 7);
        let w = reloaded(&s, &w);
        assert_eq!(w.weapon_instance(), None);
        assert!(w.instance(id).is_none());
        assert_eq!(w.monsters()[0].hp, 7);
    });
}

/// An empty imported drone must not magically regain its payload on load.
/// Deactivating and using its item once gives it the single built-in
/// grenade, leaving the survivor's grenade untouched.
#[test]
fn a_sealed_payload_is_restored_only_by_a_new_deployment() {
    let mut raw = deployed("mon_grenade_hack", json!({}));
    raw["player"]["skills"] = json!({"electronics":6,"computer":6});
    raw["player"]["inv"] = json!([{"typeid":"grenade"}]);
    let s = native(raw).unwrap();
    let mut w = reloading(&s);
    assert_eq!(w.robot_payload(&w.monsters()[0]), Some(Default::default()));
    let grenade = ids(&w, "grenade");
    assert_eq!(grenade.len(), 1);
    w.deactivate_robot(East).unwrap();
    let id = ids(&w, "bot_grenade_hack")[0];
    w.deploy_robot(id, None).unwrap().unwrap();
    let w = reloaded(&s, &w);
    assert_eq!(
        w.robot_payload(&w.monsters()[0]).unwrap(),
        [("grenade".to_owned(), 1)].into()
    );
    assert!(w.robot_ammo(&w.monsters()[0]).is_empty());
    assert_eq!(ids(&w, "grenade"), grenade);
}

/// A single activation can draw more than one caliber variant. A science
/// bot consumes whole manhacks instead of charges and leaves floor copies
/// and the other inventory items alone.
#[test]
fn deployment_spends_mixed_rounds_and_whole_tools_only_once() {
    let s = yard(
        json!([{"typeid":"9mm","charges":40},{"typeid":"9mmfmj","charges":60},
            {"typeid":"bot_manhack"},{"typeid":"bot_manhack"}]),
        json!([6,5,[{"typeid":"bot_turret_light"},{"typeid":"bot_science_bot"},
            {"typeid":"bot_manhack"}]]),
    );
    let mut w = reloading(&s);
    let turret = ids(&w, "bot_turret_light")[0];
    let science = ids(&w, "bot_science_bot")[0];
    let ground = ids(&w, "bot_manhack")
        .into_iter()
        .find(|&id| w.instance(id).unwrap().position.is_some())
        .unwrap();
    w.deploy_robot(turret, Some(East)).unwrap().unwrap();
    assert_eq!(turret_ammo(&w), [("9mm".into(), 30), ("9mmfmj".into(), 60)]);
    assert_eq!(carried_rounds(&w, "9mm"), 10);
    assert_eq!(carried_rounds(&w, "9mmfmj"), 0);
    let mut w = reloaded(&s, &w);
    w.deploy_robot(science, Some(South)).unwrap().unwrap();
    let w = reloaded(&s, &w);
    assert_eq!(ids(&w, "bot_manhack"), [ground]);
    let bot = w
        .monsters()
        .iter()
        .find(|m| m.kind.id() == "mon_science_bot")
        .unwrap();
    assert_eq!(w.robot_ammo(bot)["bot_manhack"], 2);
    assert_eq!(w.monsters().len(), 2);
}

/// Each deployment has a stable roll independent of previewing, choosing
/// a direction or naming the item. At low skill both outcomes must occur.
/// Only an actual placement advances the sequence, including after reload.
#[test]
fn programming_is_reproducible_and_does_not_depend_on_a_label() {
    let run = |label: &str| {
        let mut raw = empty_yard(json!([]));
        raw["player"]["skills"] = json!({});
        let s = crowd_save(
            raw,
            json!([["t_floor", 144]]),
            json!([]),
            json!([6,5,[{"typeid":"bot_turret_light","item_vars":{"item_label":label}},
            {"typeid":"bot_turret_light","item_vars":{"item_label":label}}]]),
        );
        let original = reloading(&s);
        let id = ids(&original, "bot_turret_light")[0];
        let plan = original.robot_deployment(id).unwrap();
        assert_eq!(
            (
                plan.intelligence,
                plan.skill,
                plan.difficulty,
                plan.guaranteed_friendly
            ),
            (8, 0, 6, None)
        );
        let mut results = Vec::new();
        for n in 0..12 {
            let mut w = original.clone();
            if n > 0 {
                w.advance_time(n * 100).unwrap();
            }
            let mut copy = resume_from(original.clone(), &w);
            let first = w.deploy_robot(id, Some(East)).unwrap().unwrap();
            for _ in 0..3 {
                assert_eq!(copy.robot_deployment(id), Some(plan));
            }
            let second = copy.deploy_robot(id, Some(West)).unwrap().unwrap();
            assert_eq!(first.friendly, second.friendly);
            assert!(!first.pet);
            let w = resume_from(original.clone(), &w);
            assert_eq!(w.monsters()[0].bn_friendly(), first.friendly);
            results.push(first.friendly);
        }
        results
    };
    let results = run("Bolt");
    assert!(results.contains(&true) && results.contains(&false));
    assert_eq!(run("다른 이름"), results);
}

/// An activated frame needs no card. Install a real cell, pilot it,
/// cross the stairs twice and deactivate it on the original floor.
/// Check that the physical battery and robot never get duplicated.
#[test]
fn a_deployed_mech_can_carry_its_pilot_across_saved_floors() {
    use crt_core::overmap::Vertical::{Down, Up};
    let files = stairs::column("mon_mech_lifter", "t_stairs_down", "t_stairs_up");
    let raw = empty_yard(json!([{"typeid":CELL,"charges":90001}]));
    files.map(&json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_floor",65],"t_stairs_down",["t_floor",78]],
        "items":[6,5,[{"typeid":"bot_mech_lifter","item_tags":["SPAWN_FRIENDLY"],
                       "item_vars":{"item_label":"Cargo"}}]]}]));
    files.write("test.sav", raw);
    let s = files.load().unwrap();
    drop(files);
    let mut w = reloading(&s);
    let id = ids(&w, "bot_mech_lifter")[0];
    let cell = ids(&w, CELL)[0];
    assert!(w.deploy_robot(id, Some(East)).unwrap().unwrap().pet);
    assert!(w.monsters()[0].is_mech());
    assert!(w.robot_card(East).is_none());
    let origin = w.monster_origin(&w.monsters()[0]).1;
    let mut w = reloaded(&s, &w);
    w.change_mech_battery(East, MechAction::Insert(cell))
        .unwrap();
    let mut w = reloaded(&s, &w);
    w.mount_animal(East).unwrap();
    // Mounting puts the pilot on the robot, one tile east of the stairs.
    assert_eq!(w.apply(Action::Step(West)), Outcome::Moved);
    let mut w = reloaded(&s, &w);
    for dir in [Down, Up] {
        w.travel_native(dir).unwrap();
        w = reloaded(&s, &w);
        assert!(w.piloting_mech());
        assert_eq!(w.monsters().len(), 1);
        let frame = w.ridden_animal().unwrap();
        assert_eq!(w.monster_origin(frame).1, origin);
        assert_eq!(w.mech_status(frame).unwrap().cell, Some(cell));
        assert_eq!(w.pet_display_name(frame), Some("Cargo"));
    }
    w.dismount_animal(West).unwrap();
    w.deactivate_robot(East).unwrap();
    let w = reloaded(&s, &w);
    assert_eq!(w.kills(), 0);
    assert!(w.monsters().is_empty());
    assert_eq!(ids(&w, CELL), [cell]);
    let bots = ids(&w, "bot_mech_lifter");
    assert_eq!(bots.len(), 1);
    assert_ne!(bots[0], id);
    assert_eq!(
        w.robot_item(bots[0]).unwrap().label.as_deref(),
        Some("Cargo")
    );
}

/// A deployment source cannot be reused, pointed at a present item, moved
/// beyond its neighbor or edited to change the reconstructed robot. All
/// failures leave the fresh destination world unchanged.
#[test]
fn an_edited_robot_origin_cannot_be_restored() {
    let s = yard(
        json!([{"typeid":"rock"}]),
        json!([6,5,[{"typeid":"bot_turret_light","damaged":2001}]]),
    );
    let original = reloading(&s);
    let mut w = original.clone();
    let id = ids(&w, "bot_turret_light")[0];
    let rock = ids(&w, "rock")[0];
    w.deploy_robot(id, Some(East)).unwrap().unwrap();
    let snap = state(&w);
    let pristine = state(&original);
    for (key, value) in [
        ("item", json!(rock)),
        ("item", json!(0)),
        ("item", json!(9999)),
        ("at", json!(w.elapsed_moves())),
        ("at", json!(1)),
        ("kind", json!("rock")),
        ("kind", json!("bot_haulerbot")),
        ("center", json!({"x":0,"y":0})),
        ("position", json!(w.player())),
        ("state", json!({"damage":4001})),
        ("state", json!({"damage":1999})),
        ("state", json!({"label":"Forged"})),
        ("state", json!({"unavailable":true})),
        ("skill", json!(21)),
        ("intelligence", json!(0)),
    ] {
        let mut edited = snap.clone();
        let mut changed = 0;
        visit(&mut edited, "deployments", &mut |row| {
            row["deployments"][0][key] = value.clone();
            changed += 1;
        });
        assert_eq!(changed, 1);
        let mut next = original.clone();
        let snap = serde_json::from_value(edited).unwrap();
        assert!(
            next.restore_snapshot(&snap, |_| unreachable!()).is_err(),
            "{key}={value}"
        );
        assert_eq!(state(&next), pristine);
    }
}

/// A hostile damaged drone with one hit point dies to a survivor's melee
/// attack. It must not be resurrected on restore or counted like a robot
/// that left the map through the free-standing shutdown action.
#[test]
fn a_destroyed_deployment_counts_as_one_kill_across_restore() {
    let mut raw = empty_yard(json!([{"typeid":"bot_manhack","damaged":4000,
        "item_tags":["SPAWN_HOSTILE"]}]));
    raw["player"]["weapon"] = json!({"typeid":"hammer"});
    raw["player"]["skills"] = json!({"melee":10,"bashing":10});
    let s = crowd_save(
        raw,
        json!([["t_wall", 65], ["t_floor", 2], ["t_wall", 77]]),
        json!([]),
        json!([]),
    );
    let mut w = reloading(&s);
    let id = ids(&w, "bot_manhack")[0];
    assert!(!w.deploy_robot(id, None).unwrap().unwrap().friendly);
    let mut w = reloaded(&s, &w);
    for _ in 0..20 {
        if w.monsters().is_empty() {
            break;
        }
        w.apply(Action::Step(East));
    }
    assert_eq!(w.kills(), 1);
    assert!(w.monsters().is_empty());
    let w = reloaded(&s, &w);
    assert_eq!(w.kills(), 1);
    assert!(w.monsters().is_empty());
    assert!(w.instance(id).is_none());
}

/// The shipped Lua hook mod observes one creature and one monster event
/// per placement. A failed placement emits nothing. Reopening the save
/// invokes only the corresponding load handlers for the live robot.
#[cfg(feature = "lua")]
#[test]
fn robot_deployment_runs_the_shipped_spawn_and_load_hooks_once() {
    use crt_core::mods::ModIndex;
    let catalog =
        ModIndex::discover(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods"))
            .unwrap()
            .resolve_existing(&["spawn_hook_test"])
            .unwrap()
            .load_with_maps()
            .unwrap()
            .0;
    let catalog = Box::leak(Box::new(catalog));
    robot_drops::with_catalog(catalog, || {
        let runtime = data().start_lua(&["spawn_hook_test"]).unwrap();
        let s = crowd_save(
            empty_yard(json!([])),
            json!([["t_wall", 65], ["t_floor", 2], ["t_wall", 77]]),
            json!([]),
            json!([6,5,[{"typeid":"bot_turret_light"}]]),
        );
        let new = || {
            let mut w = reloading(&s);
            w.enable_lua(&runtime).unwrap();
            w
        };
        let mut w = new();
        let id = ids(&w, "bot_turret_light")[0];
        assert_eq!(w.deploy_robot(id, Some(West)).unwrap(), None);
        assert_eq!(w.lua_messages().count(), 0);
        w.deploy_robot(id, Some(East)).unwrap().unwrap();
        let messages = w.lua_messages().collect::<Vec<_>>();
        assert_eq!(messages.len(), 2);
        assert!(messages[0].ends_with("Creature Spawned"));
        assert!(messages[1].ends_with("mon_turret_light Spawned"));
        let mut copy = new();
        copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        let messages = copy.lua_messages().collect::<Vec<_>>();
        assert_eq!(messages.len(), 2);
        assert!(messages[0].ends_with("Creature Loaded"));
        assert!(messages[1].ends_with("mon_turret_light Loaded"));
    });
}

/// A mod can replace a use action or put it in a list. Two overlapping
/// slots share their rounds, and losing DROPS_AMMO hides the reload menu
/// without discarding the rounds spent when placing the robot.
#[test]
fn a_modded_robot_fills_shared_slots_and_respects_remote_use() {
    let catalog = robot_drops::extended_catalog(
        "deploy-slots",
        json!([
            {"type":"MONSTER","id":"mon_crt_pair","copy-from":"mon_turret_light",
             "name":{"str":"pair"},"revert_to_itype":"bot_crt_pair",
             "starting_ammo":{"9mm":100,"9mmfmj":50},"delete":{"flags":["DROPS_AMMO"]}},
            {"type":"TOOL","id":"bot_crt_pair","copy-from":"bot_turret_light",
             "use_action":[{"type":"place_monster","monster_id":"mon_crt_pair",
                "difficulty":3,"moves":135,"skills":["electronics","mechanics"]}]},
            {"type":"TOOL","id":"bot_manhack","copy-from":"bot_manhack",
             "delete":{"flags":["ALLOWS_REMOTE_USE"]}},
            {"type":"TOOL","id":"bot_eyebot","copy-from":"bot_eyebot","use_action":[]}
        ]),
    );
    robot_drops::with_catalog(catalog, || {
        let s = yard(
            json!([{"typeid":"9mmfmj","charges":130},{"typeid":"bot_manhack"},
            {"typeid":"bot_eyebot"}]),
            json!([6,5,[{"typeid":"bot_crt_pair"},{"typeid":"bot_manhack"}]]),
        );
        let mut w = reloading(&s);
        assert_eq!(ids(&w, "bot_manhack").len(), 2);
        for id in ids(&w, "bot_manhack") {
            assert_eq!(
                w.robot_deployment(id).is_some(),
                w.instance(id).unwrap().position.is_none()
            );
        }
        assert!(w.robot_deployment(ids(&w, "bot_eyebot")[0]).is_none());
        let id = ids(&w, "bot_crt_pair")[0];
        let plan = w.robot_deployment(id).unwrap();
        assert_eq!(
            (plan.moves, plan.skill, plan.guaranteed_friendly),
            (135, 6, Some(true))
        );
        assert!(plan.loads_ammo);
        w.deploy_robot(id, Some(East)).unwrap().unwrap();
        let w = reloaded(&s, &w);
        assert_eq!(turret_ammo(&w), [("9mmfmj".to_owned(), 100)]);
        assert_eq!(carried_rounds(&w, "9mmfmj"), 30);
        assert!(w.robot_reload(East).is_none());
        assert_eq!(w.robot_shutdown(East).unwrap().ammo["9mmfmj"], 100);
    });
}

/// Both walkers allow activation from the ground in BN. A copy-from
/// update may keep or explicitly delete the flag, even though the older
/// duplicate definitions in obsoletion lack it on both items.
#[test]
fn copied_walkers_inherit_only_the_live_remote_use_flag() {
    let catalog = robot_drops::extended_catalog(
        "walkers",
        json!([
            {"type":"TOOL","id":"bot_chickenbot","copy-from":"bot_chickenbot",
             "extend":{"flags":["WATERPROOF"]}},
            {"type":"TOOL","id":"bot_tripod","copy-from":"bot_tripod",
             "delete":{"flags":["ALLOWS_REMOTE_USE"]}}
        ]),
    );
    robot_drops::with_catalog(catalog, || {
        let s = yard(
            json!([]),
            json!([6,5,[{"typeid":"bot_chickenbot"},{"typeid":"bot_tripod"}]]),
        );
        let w = reloading(&s);
        let walker = ids(&w, "bot_chickenbot")[0];
        let tripod = ids(&w, "bot_tripod")[0];
        assert_eq!(w.robot_deployment(walker).unwrap().moves, 250);
        assert!(w.robot_deployment(tripod).is_none());
    });
}

/// Change only the item's deployment cost in a catalog overlay. Earlier
/// snapshots must still open and only the campaign that read it must fail.
/// Malformed costs are checked when enabling this rule, even without a bot.
#[test]
fn deployment_rules_are_checked_only_for_their_campaign_revision() {
    let s = yard(json!([]), json!([]));
    let old = state(&current(&s));
    let current_state = state(&reloading(&s));
    for cost in [json!(135), json!(0), json!(-1)] {
        let catalog = robot_drops::extended_catalog(
            &format!("deploy-cost-{cost}"),
            json!([{
            "type":"TOOL","id":"bot_turret_light","copy-from":"bot_turret_light",
            "use_action":{"type":"place_monster","monster_id":"mon_turret_light",
            "difficulty":6,"moves":cost,"skills":["electronics","computer"]}}]),
        );
        robot_drops::with_catalog(catalog, || {
            let s = yard(json!([]), json!([]));
            let mut legacy = current(&s);
            legacy
                .restore_snapshot(
                    &serde_json::from_value(old.clone()).unwrap(),
                    |_| unreachable!(),
                )
                .unwrap();
            let mut w = current(&s);
            if cost == 135 {
                w.enable_native_robot_items().unwrap();
                let original = state(&w);
                assert!(w
                    .restore_snapshot(
                        &serde_json::from_value(current_state.clone()).unwrap(),
                        |_| unreachable!()
                    )
                    .is_err());
                assert_eq!(state(&w), original);
            } else {
                assert!(w.enable_native_robot_items().is_err());
                assert!(!w.native_robot_items_enabled());
            }
        });
    }
}

/// The native import owns the initial payload. It must never appear on
/// a turret, carry an unknown item, or escape into an older revision.
#[test]
fn imported_payloads_require_the_matching_drone_and_revision() {
    for (kind, payload) in [
        ("mon_turret_light", json!({"grenade":1})),
        ("mon_grenade_hack", json!({"crt_unknown":1})),
        ("mon_grenade_hack", json!({"grenade":0})),
    ] {
        let s = native(deployed(kind, json!({"grenade":1}))).unwrap();
        let mut raw = serde_json::to_value(s).unwrap();
        let key = if kind == "mon_grenade_hack" {
            "robot_payload"
        } else {
            "robot_ammo"
        };
        let mut changed = 0;
        visit(&mut raw, key, &mut |m| {
            m.remove("robot_ammo");
            m.insert("robot_payload".into(), payload.clone());
            changed += 1;
        });
        assert_eq!(changed, 1);
        let edited: BnSave = serde_json::from_value(raw).unwrap();
        assert!(edited.build_nearby(data()).is_err(), "{kind} {payload}");
    }
}

/// The record of a robot keeps the intelligence that programmed it. Activate
/// one with 35 and reload it. The same number in a campaign before the common
/// limit of 100 is refused, because its survivor could not have it.
#[test]
fn a_robot_programmed_with_a_high_intelligence_survives_a_reload() {
    let mut raw = empty_yard(json!([{"typeid":"bot_haulerbot"}]));
    raw["player"]["int_max"] = json!(35);
    let new = native(raw).unwrap();
    let w = activated(&new);
    assert_eq!(recorded(&w), 35);
    reloaded(&new, &w);

    let average = yard(json!([{"typeid":"bot_haulerbot"}]), json!([]));
    let mut raw = serde_json::to_value(average).unwrap();
    rewind(&mut raw, "0.208.0");
    let old: BnSave = serde_json::from_value(raw).unwrap();
    let w = activated(&old);
    assert_eq!(recorded(&w), 8);
    reloaded(&old, &w);
    let mut edited = state(&w);
    *record(&mut edited) = json!(21);
    let error = reloading(&old)
        .restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!())
        .unwrap_err();
    assert!(format!("{error:#}").contains("invalid robot origin"));
}

fn activated(save: &BnSave) -> World<'static> {
    let mut w = reloading(save);
    let id = ids(&w, "bot_haulerbot")[0];
    w.deploy_robot(id, Some(East)).unwrap().unwrap();
    w
}

fn recorded(w: &World) -> u64 {
    record(&mut state(w)).as_u64().unwrap()
}

fn record(saved: &mut Value) -> &mut Value {
    let zones = saved["lifecycle"]["zones"].as_object_mut().unwrap();
    &mut zones.values_mut().next().unwrap()["deployments"][0]["intelligence"]
}

/// A thrown robot item activates on the tile where it lands (surviving
/// snapshot round-trip). When the landing tile and its neighbors are all
/// blocked, the item remains untouched on the ground.
#[test]
fn thrown_robot_activates_on_landing_and_stays_when_blocked() {
    let s = yard(json!([{"typeid":"bot_haulerbot"}]), json!([]));
    let mut w = reloading(&s);
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let bot = ids(&w, "bot_haulerbot")[0];
    let target = w.player();
    let deployed = w.deploy_thrown_robot(bot, target).unwrap().unwrap();
    // Round-trips cleanly even immediately after deployment (at == elapsed_moves).
    assert!(w.instance(bot).is_none());
    assert!(w
        .monsters()
        .iter()
        .any(|m| m.position == deployed.position && m.deployed_robot()));
    let mut resumed = reloading(&s);
    resumed.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let snap: WorldSnapshot = serde_json::from_value(state(&w)).unwrap();
    resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert!(resumed
        .monsters()
        .iter()
        .any(|m| m.position == deployed.position && m.deployed_robot()));

    // Surrounded by monsters on all 8 neighbors, the item stays intact.
    let walled = yard(json!([{"typeid":"bot_haulerbot"}]), json!([]));
    let mut w2 = reloading(&walled);
    w2.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let bot2 = ids(&w2, "bot_haulerbot")[0];
    let center = w2.player();
    for d in crt_core::Direction::ALL {
        w2.spawn_monster(center.neighbor(d).unwrap(), "mon_zombie")
            .unwrap();
    }
    let res = w2.deploy_thrown_robot(bot2, center).unwrap();
    assert_eq!(res, None);
    assert!(w2.instance(bot2).is_some());
}

/// An artificial womb (`embryo`) carrying `place_monster_override` deploys
/// the overridden creature even without `revert_to_itype`, persists across
/// snapshot round-trip, and cannot be reverted back into an item.
#[test]
fn embryo_override_deploys_without_revert_to_itype() {
    let s = yard(
        json!([{"typeid":"embryo","item_vars":{"place_monster_override":"mon_zombie"}}]),
        json!([]),
    );
    let mut w = reloading(&s);
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let id = ids(&w, "embryo")[0];
    let preview = w.robot_deployment(id).unwrap();
    assert_eq!(preview.monster, "mon_zombie");
    let deployed = w.deploy_robot(id, Some(East)).unwrap().unwrap();
    assert!(w.instance(id).is_none());
    let mon = w
        .monsters()
        .iter()
        .find(|m| m.position == deployed.position)
        .expect("spawned override monster");
    assert_eq!(mon.kind.id(), "mon_zombie");
    assert!(!w.can_revert_robot(mon));

    let mut resumed = reloading(&s);
    resumed.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let snap: WorldSnapshot = serde_json::from_value(state(&w)).unwrap();
    resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert!(resumed
        .monsters()
        .iter()
        .any(|m| m.kind.id() == "mon_zombie" && m.deployed_robot()));
}

/// A button of the remote control deploys a robot item that is tuned to its
/// channel. No item of BN's data is both a robot and fit for a radio mod, so
/// the channel is set by hand; the rest is the path of the button.
#[test]
fn a_radio_signal_deploys_a_tuned_robot() {
    use crt_core::character::RadioChannel;
    let s = yard(
        json!([{"typeid":"bot_haulerbot"}, {"typeid":"radiocontrol"},
            {"typeid":"light_battery_cell", "charges": 20}]),
        json!([]),
    );
    let mut w = reloading(&s);
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let bot = ids(&w, "bot_haulerbot")[0];
    let control = ids(&w, "radiocontrol")[0];
    w.update_item_state(bot, |state| state.radio_channel = Some(RadioChannel::Blue))
        .unwrap();

    w.emit_radio_signal(control, RadioChannel::Red).unwrap();
    assert!(w.instance(bot).is_some(), "another channel");
    w.emit_radio_signal(control, RadioChannel::Blue).unwrap();
    assert!(w.instance(bot).is_none());
    assert!(w.monsters().iter().any(|m| m.deployed_robot()));
}

/// Checks `trigger_radio_robot` (refusal of a robot without a radio mod) and verifies that a
/// tampered `0.209.0` snapshot carrying non-`Manual` `mode` or
/// `override_monster` is rejected on restore.
#[test]
fn radio_robot_guard_and_legacy_wave_rejection() {
    let s = yard(json!([{"typeid":"bot_haulerbot"}]), json!([]));
    let mut w = reloading(&s);
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let bot = ids(&w, "bot_haulerbot")[0];
    // A robot without a radio mod refuses the radio trigger.
    let red = crt_core::character::RadioChannel::Red;
    assert_eq!(w.trigger_radio_robot(bot, red).unwrap(), None);
    assert!(w.instance(bot).is_some());

    // Tampered 0.209.0 snapshot with non-Manual mode is rejected.
    let thrown = w.deploy_thrown_robot(bot, w.player()).unwrap().unwrap();
    assert!(w.instance(bot).is_none());
    assert!(w
        .monsters()
        .iter()
        .any(|m| m.position == thrown.position && m.deployed_robot()));
    let mut saved = state(&w);
    saved["wave"] = serde_json::to_value(crt_core::Wave::of_release("0.209.0").unwrap()).unwrap();
    let zones = saved["lifecycle"]["zones"].as_object_mut().unwrap();
    let first = zones.values_mut().next().unwrap();
    first["deployments"][0]["mode"] = json!("thrown");
    assert!(reloading(&s)
        .restore_snapshot(&serde_json::from_value(saved.clone()).unwrap(), |_| {
            unreachable!()
        })
        .is_err());

    // Tampered 0.209.0 snapshot with override_monster is rejected.
    let zones = saved["lifecycle"]["zones"].as_object_mut().unwrap();
    let first = zones.values_mut().next().unwrap();
    first["deployments"][0]["mode"] = json!("manual");
    first["deployments"][0]["override_monster"] = json!("mon_zombie");
    assert!(reloading(&s)
        .restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| unreachable!())
        .is_err());
}

/// Two thrown robot deployments at the exact same `elapsed_moves` survive
/// `restore_snapshot()` without colliding on `birth.at`.
#[test]
fn two_same_turn_non_manual_deployments_restore_cleanly() {
    let s = yard(
        json!([{"typeid":"bot_haulerbot"},{"typeid":"bot_haulerbot"}]),
        json!([]),
    );
    let mut w = reloading(&s);
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let bots = ids(&w, "bot_haulerbot");
    let before = w.elapsed_moves();
    let a = w.deploy_thrown_robot(bots[0], w.player()).unwrap().unwrap();
    let b = w.deploy_thrown_robot(bots[1], w.player()).unwrap().unwrap();
    assert_eq!(w.elapsed_moves(), before);
    assert_ne!(a.position, b.position);

    let mut resumed = reloading(&s);
    resumed.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let snap: WorldSnapshot = serde_json::from_value(state(&w)).unwrap();
    resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(
        resumed
            .monsters()
            .iter()
            .filter(|m| m.deployed_robot())
            .count(),
        2
    );
}
