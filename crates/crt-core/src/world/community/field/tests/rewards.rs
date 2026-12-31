//! Use the same definitions, physical exchanges and actor regeneration
//! as a running campaign. Only travel and the supply of materials are short.
use super::*;
use crate::{MonsterAttitude, Survivor};

fn start(id: &str) -> World<'static> {
    let d = data();
    let (rules, owner) = d
        .data
        .community_catalog()
        .unwrap()
        .with_mission(id, None)
        .unwrap_or_else(|e| panic!("{id}: {e}"));
    let mut w = base(&rules, &owner);
    w.set_survivor(Survivor::new(d.data)).unwrap();
    w.enable_mutations(if id == "MISSION_KILL_NEMESIS" {
        &["HAS_NEMESIS"]
    } else {
        &[]
    })
    .unwrap();
    w.enable_mission_events(None).unwrap();
    w.enable_mission_rewards().unwrap();
    w
}

fn bytes(w: &World<'_>) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}

fn resume(w: &World<'static>, initial: &World<'static>) -> World<'static> {
    let mut restored = initial.clone();
    restored
        .restore_snapshot(
            &serde_json::from_slice(&bytes(w)).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(bytes(&restored), bytes(w));
    restored
}

fn turn_in(w: &mut World<'static>, name: &str, amount: u32) {
    w.place_item_by_id(Point { x: 1, y: 1 }, name, amount)
        .unwrap();
    w.interact_npc(1, report()).unwrap();
}

/// The mark is a non-purifiable player trait. Reopening the slot must not
/// add a second mark or allow claims based on a forged or missing reward.
#[test]
fn mission_rewards_bind_player_traits_to_the_earned_step() {
    let initial = start("MISSION_SEER_GATHER_BONE");
    let mut w = initial.clone();
    w.interact_npc(1, NpcAction::Accept).unwrap();
    w.place_item_by_id(Point { x: 1, y: 1 }, "bone", 7).unwrap();
    let before = bytes(&w);
    assert!(w.interact_npc(1, report()).is_err());
    assert_eq!(bytes(&w), before);
    assert!(!w.has_mutation("seer_mark"));
    turn_in(&mut w, "bone", 1);
    let mut w = resume(&w, &initial);
    assert!(w.has_mutation("seer_mark"));
    assert_eq!(w.mutations().filter(|m| m.id == "seer_mark").count(), 1);
    let paid = bytes(&w);
    assert!(w.interact_npc(1, report()).is_err());
    assert_eq!(bytes(&w), paid);
    for forged in [
        json!(null),
        json!({"rules":0,"player_traits":{},"residents":{},"pets":[]}),
    ] {
        let mut row: serde_json::Value = serde_json::from_slice(&paid).unwrap();
        row["community"]["events"]["rewards"] = forged;
        let mut fresh = initial.clone();
        assert!(fresh
            .restore_snapshot(&serde_json::from_value(row).unwrap(), |_| unreachable!())
            .is_err());
        assert_eq!(bytes(&fresh), bytes(&initial));
    }
}

/// The Old Guard starts with issued equipment and a credential. Retrying
/// acceptance after a reload must not mint another badge or ammunition.
#[test]
fn mission_rewards_issue_the_old_guard_kit_once() {
    let initial = start("MISSION_OLD_GUARD_REP_4");
    let mut w = initial.clone();
    let first = w.interact_npc(1, NpcAction::Accept).unwrap();
    assert!(w.has_mutation("PROF_FED"));
    let ids: Vec<_> = first
        .received
        .iter()
        .map(|&id| w.item_id(w.instance(id).unwrap().kind))
        .collect();
    for required in ["ruger_redhawk", "44magnum", "holster", "badge_marshal"] {
        assert!(ids.contains(&required), "{ids:?}");
    }
    let mut w = resume(&w, &initial);
    assert!(w.interact_npc(1, NpcAction::Accept).is_err());
    assert!(w.has_mutation("PROF_FED"));
    assert_eq!(bytes(&w), bytes(&resume(&w, &initial)));
}

/// Every bartender trait belongs only to the NPC who received those
/// ingredients. Reporting again cannot unlock the next recipe or liquor.
#[test]
fn mission_rewards_follow_bartender_progress_and_medical_rules() {
    let initial = start("MISSION_RANCH_BARTENDER_2");
    let mut w = initial.clone();
    for (item, count, key) in [
        ("yeast", 20, "NPC_BRANDY"),
        ("seed_sugar_beet", 10, "NPC_RUM"),
        ("metal_tank", 12, "NPC_WHISKEY"),
    ] {
        w.interact_npc(1, NpcAction::Accept).unwrap();
        turn_in(&mut w, item, count);
        w = resume(&w, &initial);
        assert!(w.mission_rewards().unwrap().residents[&1]
            .traits
            .contains(key));
        assert!(!w.has_mutation(key));
        assert!(w.interact_npc(1, report()).is_err());
    }
    assert_eq!(w.mission_rewards().unwrap().residents[&1].traits.len(), 3);
    for (job, item) in [
        ("MISSION_GET_INHALER", "inhaler"),
        ("MISSION_GET_ANTIBIOTICS", "antibiotics"),
    ] {
        let initial = start(job);
        let mut w = initial.clone();
        w.npc_mut(1).stock.insert(item.into(), 2);
        w.interact_npc(1, NpcAction::Accept).unwrap();
        let mut w = resume(&w, &initial);
        let patient = &w.mission_rewards().unwrap().residents[&1];
        assert_eq!(patient.investigate_noises, Some(false));
        assert_eq!(patient.infection, item == "antibiotics");
        assert_eq!(patient.traits.contains("ASTHMA"), item == "inhaler");
        assert!(!w.npc(1).unwrap().stock.contains_key(item));
        turn_in(&mut w, item, 1);
        let w = resume(&w, &initial);
        let patient = &w.mission_rewards().unwrap().residents[&1];
        assert!(patient.thanked && !patient.infection);
        assert_eq!(patient.investigate_noises, Some(true));
    }
}

/// Eddie exchanges exactly 1,000 clay for real supplies and a named cow.
/// With every tile occupied, the failed exchange must leave no partial pay.
#[test]
fn mission_rewards_eddie_places_a_living_cow_or_rolls_back_the_exchange() {
    let initial = start("MISSION_ISHERWOOD_EDDIE_3");
    let mut w = initial.clone();
    w.interact_npc(1, NpcAction::Accept).unwrap();
    w.place_item_by_id(Point { x: 1, y: 1 }, "clay_lump", 1000)
        .unwrap();
    let mut blocked = w.clone();
    while let Some(at) = blocked.near_free(blocked.player(), 3) {
        blocked.spawn_monster(at, "mon_cow").unwrap();
    }
    let before = bytes(&blocked);
    let err = blocked.interact_npc(1, report()).unwrap_err();
    assert!(err.to_string().contains("no free square"), "{err}");
    assert_eq!(before, bytes(&blocked));
    let r = w.interact_npc(1, report()).unwrap();
    assert!(!r.received.is_empty());
    let mut w = resume(&w, &initial);
    let animal = &w.monsters()[0];
    assert_eq!(animal.kind.id(), "mon_cow");
    assert_eq!(animal.pet_name(), Some("Daisy"));
    assert_eq!(animal.attitude(w.player()), MonsterAttitude::Friend);
    let mut row: serde_json::Value = serde_json::from_slice(&bytes(&w)).unwrap();
    row["community"]["events"]["rewards"]["pets"][0]["name"] = json!("Duplicate");
    assert!(initial
        .clone()
        .restore_snapshot(&serde_json::from_value(row).unwrap(), |_| unreachable!())
        .is_err());
    assert!(w.kill_monster(0));
    let mut w = resume(&w, &initial);
    assert!(w.monsters().is_empty());
    assert!(w.corpses().any(|body| body.monster == "mon_cow"));
    assert!(w.interact_npc(1, report()).is_err());
}

/// Complete two real hunts and reload both before and after reporting.
/// Jesse's horse must remain a friend and a slain nemesis ends Hunted.
#[test]
fn mission_rewards_jesse_and_nemesis_use_the_real_hunt_target() {
    for id in ["MISSION_ISHERWOOD_JESSE_2", "MISSION_KILL_NEMESIS"] {
        let d = data();
        let initial = start(id);
        let site =
            Building::assignment(d.data, d.maps, &d.sites, initial.npc_quest(1).unwrap(), 42)
                .unwrap();
        let mut w = initial.clone();
        w.interact_npc(1, NpcAction::Accept).unwrap();
        w.enter_zone_at(
            "east",
            Some(site.fresh(0).unwrap()),
            site.gate(Direction::West).unwrap(),
        )
        .unwrap();
        w.populate_residents(site.sections(0), 42).unwrap();
        solve(&mut w);
        w.enter_zone("valley", None).unwrap();
        w.populate_residents(None, 42).unwrap();
        let mut w = restore(&w, &site, &initial);
        assert_eq!(w.has_mutation("HAS_NEMESIS"), id == "MISSION_KILL_NEMESIS");
        w.interact_npc(1, report()).unwrap();
        let w = restore(&w, &site, &initial);
        assert!(!w.has_mutation("HAS_NEMESIS"));
        if id == "MISSION_ISHERWOOD_JESSE_2" {
            let pet = &w.monsters()[0];
            assert_eq!(pet.kind.id(), "mon_horse");
            assert_eq!(pet.pet_name(), Some("Steve"));
            assert_eq!(pet.attitude(w.player()), MonsterAttitude::Friend);
        }
    }
}

/// The item is placed once on the bakery's rotated local (5,16) square.
/// A second entry and a snapshot reload cannot duplicate it.
#[test]
fn mission_rewards_dana_places_the_starter_in_the_original_bakery() {
    let id = "MISSION_REFUGEE_Dana_Sourdough";
    let d = data();
    let initial = start(id);
    let map = initial.npc_quest(1).unwrap().mission_item_site().unwrap();
    assert_eq!(map, "bakery");
    let site =
        Building::mission_item_section(d.data, d.maps, initial.npc_quest(1).unwrap(), 42).unwrap();
    let at = site.sections(0).unwrap()[0]
        .translate(Point { x: 5, y: 16 })
        .unwrap();
    let mut w = initial.clone();
    w.interact_npc(1, NpcAction::Accept).unwrap();
    for i in 0..2 {
        w.enter_zone_at(
            "east",
            (i == 0).then(|| site.fresh(0).unwrap()),
            site.gate(Direction::West).unwrap(),
        )
        .unwrap();
        w.populate_residents(site.sections(0), 42).unwrap();
        w = restore(&w, &site, &initial);
        let sources: Vec<_> = w
            .instances()
            .filter(|it| w.item_id(it.kind) == "landough_calrisean")
            .collect();
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].position, Some(at));
        if i == 1 {
            let id = sources[0].id;
            approach(&mut w, at);
            assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
        }
        w.enter_zone("valley", None).unwrap();
        w.populate_residents(None, 42).unwrap();
    }
    let at = w.elapsed_moves;
    w.interact_npc(1, report()).unwrap();
    let w = restore(&w, &site, &initial);
    assert_eq!(
        w.mission_rewards().unwrap().residents[&1].revival_until,
        Some(at + 1400)
    );
    assert_eq!(
        w.mission_variables().unwrap().player
            ["npctalk_var_counter_refugee_center_refugee_happiness"],
        "2"
    );
}

/// Chris formally joins the player's faction. Barry's separate return job
/// releases a real recruited escort and changes the greeting on leave.
#[test]
fn mission_rewards_follow_and_leave_change_the_original_resident_only() {
    let chris = start("MISSION_ISHERWOOD_CHRIS_1");
    let mut party = chris.clone();
    party.interact_npc(1, NpcAction::Accept).unwrap();
    let party = resume(&party, &chris);
    let ally = party.npc(1).unwrap();
    assert_eq!(ally.duty, Duty::Follow);
    assert_eq!(ally.faction, "your_followers");
    let mut state: serde_json::Value = serde_json::from_slice(&bytes(&party)).unwrap();
    state["community"]["npcs"][0]["faction"] = json!("no_faction");
    assert!(chris
        .clone()
        .restore_snapshot(&serde_json::from_value(state).unwrap(), |_| unreachable!())
        .is_err());

    let barry = start("MISSION_ISHERWOOD_BARRY_1");
    let (w, site) = return_barry(&barry);
    let w = restore(&w, &site, &barry);
    assert_eq!(w.npc(1).unwrap().duty, Duty::Guard);
    assert_eq!(w.npc(1).unwrap().faction, "no_faction");
    assert_eq!(w.npc_topic(1).unwrap(), "TALK_STRANGER_FRIENDLY");
    assert!(w
        .instances()
        .any(|it| w.item_id(it.kind) == "hsurvivor_suit"));
}

fn return_barry(barry: &World<'static>) -> (World<'static>, Building<'static>) {
    let mut w = barry.clone();
    w.interact_npc(1, NpcAction::Follow).unwrap();
    w.interact_npc(1, NpcAction::Accept).unwrap();
    let d = data();
    let site = Building::quest_section(d.data, d.maps, "dairy_farm_isherwood_W", 42).unwrap();
    w.enter_zone_at(
        "east",
        Some(site.fresh(0).unwrap()),
        site.gate(Direction::West).unwrap(),
    )
    .unwrap();
    w.populate_residents(site.sections(0), 42).unwrap();
    let at = w.npc(1).unwrap().position;
    approach(&mut w, at);
    w.interact_npc(1, report()).unwrap();
    (w, site)
}

/// Barry's report improves the family's standing before he leaves. A new
/// private faction uses the original BN template, even when the imported
/// journal has already raised the shared no_faction scores.
#[test]
fn mission_standing_barry_leaves_with_a_fresh_independent_faction() {
    let mut initial = start("MISSION_ISHERWOOD_BARRY_1");
    let c = initial.community.as_mut().unwrap();
    let live = std::sync::Arc::make_mut(&mut c.data.0)
        .factions
        .get_mut("no_faction")
        .unwrap();
    live.likes = 3;
    live.respect = 3;
    live.power = 4;
    c.state
        .factions
        .insert("no_faction".into(), (&*live).into());
    initial.enable_mission_standing(42).unwrap();
    let solo = "solo_Barry Isherwood";
    let family = "isherwood_family";
    let old = initial.reputation(family).unwrap();
    let shared = initial.reputation("no_faction").unwrap();
    assert_eq!(
        (shared.likes, shared.respect, shared.power),
        (3, 3, Some(4))
    );
    assert_eq!(initial.reputation(solo), None);
    let (w, site) = return_barry(&initial);
    let mut w = restore(&w, &site, &initial);
    let n = w.npc(1).unwrap();
    assert_eq!(n.faction, solo);
    assert_eq!(w.faction_name(solo), "Barry Isherwood");
    assert_eq!(n.duty, Duty::Guard);
    assert_eq!(w.npc_topic(1).unwrap(), "TALK_STRANGER_FRIENDLY");
    let earned = w.reputation(family).unwrap();
    assert_eq!(
        (earned.likes, earned.respect, earned.power),
        (old.likes + 2, old.respect + 2, Some(old.power.unwrap() + 2))
    );
    let private = w.reputation(solo).unwrap();
    assert_eq!(
        (private.likes, private.respect, private.power),
        (0, 0, Some(1))
    );
    assert_eq!(w.reputation("no_faction"), Some(shared));
    assert_eq!(
        w.instances()
            .filter(|it| w.item_id(it.kind) == "hsurvivor_suit")
            .count(),
        1
    );
    let paid = bytes(&w);
    assert!(w.interact_npc(1, report()).is_err());
    assert_eq!(bytes(&w), paid);

    for (path, value) in [
        ("/factions/solo_Barry Isherwood/likes", json!(5)),
        ("/events/standing/independent", json!(["solo_other"])),
        ("/events/standing/gains/isherwood_family", json!(3)),
        ("/npcs/0/faction", json!("no_faction")),
        ("/events/rewards/residents/1/faction", json!("no_faction")),
        (
            "/factions/solo_Barry Isherwood",
            json!({"likes":0,"respect":0,"power":1}),
        ),
        ("/factions", json!({})),
    ] {
        let mut row: serde_json::Value = serde_json::from_slice(&paid).unwrap();
        *row["community"].pointer_mut(path).unwrap() = value;
        let mut fresh = initial.clone();
        assert!(
            fresh
                .restore_snapshot(&serde_json::from_value(row).unwrap(), |_| site.fresh(0))
                .is_err(),
            "{path}"
        );
        assert_eq!(bytes(&fresh), bytes(&initial));
    }

    let beside = w.npc(1).unwrap().position;
    assert!(w.can_access_items(beside));
    let gift = w.place_single_by_id(beside, "jerky").unwrap();
    assert!(matches!(
        w.apply(Action::Pickup(gift)),
        Outcome::PickedUp(_)
    ));
    w.interact_npc(1, NpcAction::Donate(gift)).unwrap();
    let w = restore(&w, &site, &initial);
    let private = w.reputation(solo).unwrap();
    assert_eq!(
        (private.likes, private.respect, private.power),
        (1, 1, Some(1))
    );
    assert_eq!(w.reputation(family), Some(earned));
    assert_eq!(w.reputation("no_faction"), Some(shared));
}

/// Boris's damaged shelter can have a closed west wall. The mission
/// entrance must reach both original objects, with no refill on return.
#[test]
fn mission_rewards_boris_places_the_laptop_and_bag_together() {
    let initial = start("MISSION_REFUGEE_Boris_LAPTOP");
    let d = data();
    let site =
        Building::mission_item_section(d.data, d.maps, initial.npc_quest(1).unwrap(), 42).unwrap();
    let square = site.sections(0).unwrap()[0]
        .translate(Point { x: 15, y: 12 })
        .unwrap();
    let mut w = initial.clone();
    w.interact_npc(1, NpcAction::Accept).unwrap();
    w.enter_zone_at(
        "east",
        Some(site.fresh(0).unwrap()),
        site.gate(Direction::West).unwrap(),
    )
    .unwrap();
    w.populate_residents(site.sections(0), 42).unwrap();
    let w = restore(&w, &site, &initial);
    for name in ["laptop_boris", "mbag"] {
        assert!(w
            .instances()
            .any(|it| it.position == Some(square) && w.item_id(it.kind) == name));
    }
}

/// An earned cow is a real unsaddled mount. Both its name and occupied
/// rider square must survive restoration, then separate on dismount.
/// Give her a physical saddle, remount and recover it after another load.
#[test]
fn mission_rewards_allow_riding_a_real_unsaddled_animal() {
    use crate::{character::CharacterProfile, Calendar};
    let mut initial = start("MISSION_ISHERWOOD_EDDIE_3");
    let mut profile = CharacterProfile::valley(initial.survivor().unwrap(), 0);
    profile.skills.insert("survival".into(), 4);
    initial.enable_training(&profile).unwrap();
    initial.enable_injuries().unwrap();
    initial.enable_combat().unwrap();
    initial.enable_needs().unwrap();
    initial.enable_senses(Calendar::default()).unwrap();
    initial.enable_mobility(0).unwrap();
    initial.enable_environment(Calendar::default(), 9).unwrap();
    initial.enable_thermoregulation().unwrap();
    initial.enable_hazard_fields().unwrap();
    initial.enable_web_fields().unwrap();
    initial.enable_animal_mounts(175).unwrap();
    initial.enable_animal_care().unwrap();
    initial.enable_monster_tactics().unwrap();
    initial.enable_advanced_tactics().unwrap();
    initial.enable_mounted_travel().unwrap();
    let mut w = initial.clone();
    w.interact_npc(1, NpcAction::Accept).unwrap();
    turn_in(&mut w, "clay_lump", 1000);
    let at = w.monsters()[0].position;
    assert_eq!(w.animal_at(at).unwrap().pet_name(), Some("Daisy"));
    assert!(!w.monsters()[0].saddled());
    let from = w.player();
    let direction = Direction::ALL
        .into_iter()
        .find(|&d| from.neighbor(d) == Some(at))
        .unwrap();
    w.mount_animal(direction).unwrap();
    let mut w = resume(&w, &initial);
    assert_eq!(w.ridden_animal().unwrap().pet_name(), Some("Daisy"));
    let back = Direction::ALL
        .into_iter()
        .find(|&d| at.neighbor(d) == Some(from))
        .unwrap();
    w.dismount_animal(back).unwrap();
    let mut w = resume(&w, &initial);
    assert!(!w.is_riding());
    let tack = w.place_single_by_id(at, "horse_tack").unwrap();
    assert!(matches!(w.pickup(tack), crate::Outcome::PickedUp(_)));
    w.toggle_animal_tack(direction).unwrap();
    w.mount_animal(direction).unwrap();
    let mut w = resume(&w, &initial);
    let cow = w.ridden_animal().unwrap();
    assert!(cow.saddled());
    assert_eq!(cow.pet_name(), Some("Daisy"));
    assert_eq!(w.animal_care(cow).unwrap().tack_id, Some(tack));
    // Daisy was awarded on an older map. A newer region has no native
    // slot for the cow and must regenerate her from the original quest.
    let fresh = || {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":[".....",".....","....."],"fill_ter":"t_floor"}))
                .unwrap();
        World::new(spec.build(data().data).unwrap(), Point { x: 2, y: 1 }).unwrap()
    };
    let reload = |w: &World<'static>| {
        let mut restored = initial.clone();
        restored
            .restore_snapshot(&w.snapshot().unwrap(), |_| Ok(fresh()))
            .unwrap();
        assert_eq!(bytes(&restored), bytes(w));
        restored
    };
    assert_eq!(at.y, 0);
    let cost = w
        .ride_across_boundary("frontier/0/-1", Some(fresh()), Point { x: 2, y: 2 })
        .unwrap();
    w.advance_travel(cost).unwrap();
    let mut w = reload(&w);
    assert_eq!(w.ridden_animal().unwrap().pet_name(), Some("Daisy"));
    let cost = w.ride_across_boundary("valley", None, at).unwrap();
    w.advance_travel(cost).unwrap();
    let mut w = reload(&w);
    w.dismount_animal(back).unwrap();
    w.toggle_animal_tack(direction).unwrap();
    assert_eq!(reload(&w).instance(tack).unwrap().position, None);
}

/// The same campaign with the rules of a new game and free hands.
fn start_with_hands(id: &str) -> World<'static> {
    let mut w = start(id);
    w.enable_wave(crate::Wave::CURRENT).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w
}

/// Put a pile next to the survivor and take all of it in hand.
fn hold_pile(w: &mut World<'static>, item: &str, count: u32) -> u64 {
    let at = Point { x: 1, y: 1 };
    w.place_item_by_id(at, item, count).unwrap();
    let id = w.ground_instances_at(at).next().unwrap().id;
    assert!(matches!(
        w.apply(Action::EquipPickup(id, crate::PickupGear::Hold)),
        Outcome::Wielded(_)
    ));
    assert_eq!(w.item_units(id), count);
    id
}

/// What: a report takes the loose bones first and then as many as it still
/// needs from the pile in the hands, and the rest stays held.
/// Why: BN `inventory::use_charges` counts the weapon too, and only
/// the charges of the pile that the mission asks for may go.
/// How: hold seven of the eight bones, lay three beside, report, and compare
/// what is left and the weight before and after a load of the save.
#[test]
fn a_report_takes_a_part_of_the_pile_in_the_hands() {
    let initial = start_with_hands("MISSION_SEER_GATHER_BONE");
    let mut w = initial.clone();
    w.interact_npc(1, NpcAction::Accept).unwrap();
    let held = hold_pile(&mut w, "bone", 7);
    let weight = w.load().weight_mg;
    let before = bytes(&w);
    assert!(w.interact_npc(1, report()).is_err());
    assert_eq!(bytes(&w), before);
    turn_in(&mut w, "bone", 3);
    assert_eq!(w.weapon_instance(), Some(held));
    assert_eq!(w.item_units(held), 2);
    assert_eq!(w.load().weight_mg, weight * 2 / 7);
    let left = w
        .instances()
        .filter(|it| it.kind == w.instance(held).unwrap().kind);
    assert_eq!(left.count(), 1);
    resume(&w, &initial);
}

/// What: a donation takes one piece of the pile in the hands, and the last
/// piece leaves them empty.
/// Why: a donation eats a portion, so the pile must stay held until it
/// is used up, and nothing may point at an item that is gone.
/// How: hold two pieces of jerky, give both, and save after each.
#[test]
fn donations_empty_the_hands_piece_by_piece() {
    let initial = start_with_hands("MISSION_SEER_GATHER_BONE");
    let mut w = initial.clone();
    let held = hold_pile(&mut w, "jerky", 2);
    w.interact_npc(1, NpcAction::Donate(held)).unwrap();
    assert_eq!(w.weapon_instance(), Some(held));
    assert_eq!(w.item_units(held), 1);
    let mut w = resume(&w, &initial);
    w.interact_npc(1, NpcAction::Donate(held)).unwrap();
    assert_eq!(w.weapon_instance(), None);
    assert!(w.instance(held).is_none());
    assert_eq!(w.load().weight_mg, 0);
    resume(&w, &initial);
}
