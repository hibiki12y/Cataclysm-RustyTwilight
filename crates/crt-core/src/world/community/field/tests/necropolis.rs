//! Cross the original Necropolis footprint, use real mission transactions
//! and restore their ordered history. Skip long walks and combat animation.
use super::*;
use crate::{
    character::CharacterProfile,
    community::{necropolis::*, VaultTopic},
    crafting::ItemWork,
    overmap::{LevelCoord, Vertical},
    Calendar, Survivor,
};

fn at(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn expedition(job: &str, traits: &[&str]) -> World<'static> {
    let d = data();
    let (rules, owner) = d
        .data
        .community_catalog()
        .unwrap()
        .with_necropolis(job, None, d.data, d.maps, 42)
        .unwrap();
    let mut w = base(&rules, owner.as_deref().unwrap_or(CAPTAIN));
    let mut profile = CharacterProfile::valley(Survivor::new(d.data), 0);
    profile.skills.insert("electronics".into(), 5);
    profile.skills.insert("fabrication".into(), 5);
    w.set_survivor(profile.survivor(d.data)).unwrap();
    w.enable_training(&profile).unwrap();
    w.enable_mutations(traits).unwrap();
    w.enable_mission_events(None).unwrap();
    w.enable_mission_rewards().unwrap();
    w
}

fn resume(
    initial: &World<'static>,
    w: &World<'_>,
    b: Option<&Building<'static>>,
) -> World<'static> {
    let bytes = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    let mut copy = initial.clone();
    copy.restore_snapshot(&serde_json::from_slice(&bytes).unwrap(), |zone| {
        b.unwrap().fresh(LevelCoord::from_zone_id(zone).unwrap().z)
    })
    .unwrap();
    assert_eq!(
        serde_json::to_vec(&copy.snapshot().unwrap()).unwrap(),
        bytes
    );
    copy
}

/// A direct start must visit the correct officer and prove credentials.
/// Carrying a marshal badge only unlocks the response after putting it on.
#[test]
fn necropolis_requires_clearance_and_the_real_officers() {
    let d = data();
    let book = d.data.community_catalog().unwrap();
    for id in [LINK, LOCATE, CULL, REPEATER] {
        assert!(book
            .with_necropolis(id, Some("evac_broker"), d.data, d.maps, 42)
            .is_err());
        let (rules, owner) = book.with_necropolis(id, None, d.data, d.maps, 42).unwrap();
        assert_eq!(owner.as_deref(), (id == LINK).then_some("old_guard_rep"));
        assert!(rules.missions()[id].uses_mission_route());
        if id != LOCATE {
            assert!(book
                .with_mission_encounters(id, None, d.data, d.maps, 42)
                .is_err());
        }
    }
    let mut w = expedition(CULL, &[]);
    let key = w
        .give_starting_item(d.data.item_kind("badge_marshal").unwrap())
        .unwrap();
    assert!(w.interact_npc(1, NpcAction::Talk).is_err());
    assert!(w.interact_npc(1, NpcAction::Accept).is_err());
    assert_eq!(w.elapsed_moves(), 0);
    let initial = w.clone();
    assert!(matches!(
        w.apply(Action::ToggleInstance(key)),
        Outcome::Worn(_)
    ));
    let mut w = resume(&initial, &w, None);
    assert_eq!(w.vault_topic(1), Some(VaultTopic::Marshal));
    w.interact_npc(1, NpcAction::Talk).unwrap();
    w.interact_npc(1, NpcAction::Accept).unwrap();
    assert_eq!(w.npc_quest(1).unwrap().id, CULL);
    assert_eq!(w.vault_topic(1), None);
}

/// The radio operator issues the frequencies and plans once. Study the
/// actual guide, checkpoint a partial build and deliver its physical output.
#[test]
fn necropolis_fabricates_and_delivers_one_repeater() {
    let d = data();
    let mut initial = expedition(REPEATER, &["PROF_MILITARY"]);
    let commo = initial.spawn_npc(COMMO, at(1, 1)).unwrap();
    let shelf = at(2, 0);
    for (name, count) in [
        ("screwdriver", 1),
        ("processor", 1),
        ("scrap", 2),
        ("wire", 5),
        ("power_supply", 2),
        ("transponder", 1),
        ("e_scrap", 2),
        ("amplifier", 2),
        ("cable", 1),
        ("battery_car", 1),
        ("solder_wire", 15),
    ] {
        initial.place_item_by_id(shelf, name, count).unwrap();
    }
    let iron = initial
        .place_single_by_id(shelf, "soldering_ethanol")
        .unwrap();
    initial.set_initial_charge(iron, 150).unwrap();
    let mut w = initial.clone();
    assert_eq!(w.vault_topic(1), Some(VaultTopic::Military));
    assert!(w.interact_npc(commo, NpcAction::Accept).is_err());
    w.interact_npc(1, NpcAction::Talk).unwrap();
    assert!(w.interact_npc(commo, NpcAction::Talk).is_err());
    w.interact_npc(1, NpcAction::Accept).unwrap();
    assert_eq!(w.vault_topic(commo), Some(VaultTopic::Frequencies));
    let freq = w.interact_npc(commo, NpcAction::Talk).unwrap().received[0];
    let mut w = resume(&initial, &w, None);
    assert!(w.interact_npc(commo, NpcAction::Talk).is_err());
    assert!(w.mission_variables().unwrap().has_og_comm_freq);
    let mut forged = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    forged["community"]["events"]["variables"]["has_og_comm_freq"] = json!(false);
    assert!(initial
        .clone()
        .restore_snapshot(&serde_json::from_value(forged).unwrap(), |_| unreachable!())
        .is_err());
    w.interact_npc(1, report()).unwrap();
    assert!(w.instance(freq).is_none());
    assert_eq!(w.npc_quest(1).unwrap().id, CULL);
    let guide = w.interact_npc(commo, NpcAction::Accept).unwrap().received[0];
    assert_eq!(
        w.item_id(w.instance(guide).unwrap().kind),
        "repeater_mod_guide"
    );
    assert!(w.interact_npc(commo, report()).is_err());
    let recipes = d.data.recipe_catalog().unwrap();
    let id = "radio_repeater_mod";
    let study = w.item_work(recipes, guide, ItemWork::Study).unwrap();
    assert!(study.learned.contains(id));
    assert!(!w.craft_for(recipes, id, 1, 60000).unwrap().completed);
    let mut w = resume(&initial, &w, None);
    assert_eq!(w.current_craft().unwrap().remaining(), 30000);
    assert_eq!(w.tool_charges(iron), Some(150));
    let made = w.craft(recipes, id, 1).unwrap();
    assert!(made.completed);
    assert_eq!(w.tool_charges(iron), Some(0));
    let product = made.produced[0];
    assert_eq!(w.item_id(w.instance(product).unwrap().kind), id);
    assert_eq!(
        w.interact_npc(commo, report())
            .unwrap()
            .completed
            .as_deref(),
        Some(REPEATER)
    );
    assert!(w.instance(product).is_none());
    let mut w = resume(&initial, &w, None);
    assert!(w.interact_npc(commo, report()).is_err());
    assert!(w.instance(guide).is_some());
    let rules = &initial.community.as_ref().unwrap().data;
    let mut field = rules.radio_assignment().unwrap();
    for i in 2..=4 {
        assert_eq!(w.npc_quest(commo).unwrap().id, field.id);
        let task = Building::assignment(d.data, d.maps, &d.sites, field, 42).unwrap();
        let issued = w.interact_npc(commo, NpcAction::Accept).unwrap();
        if i > 2 {
            assert_eq!(issued.received.len(), 1);
            assert!(matches!(
                w.apply(Action::Pickup(issued.received[0])),
                Outcome::PickedUp(_)
            ));
        }
        w.enter_zone_at(
            &format!("station-{i}"),
            Some(task.fresh(0).unwrap()),
            task.gate(Direction::West).unwrap(),
        )
        .unwrap();
        w.populate_residents(task.sections(0), 42).unwrap();
        let (_, at, _) = w.field_target().unwrap();
        approach(&mut w, at);
        w.interact_field_at(0).unwrap();
        assert!(w.interact_field_at(0).is_err());
        w.enter_zone("valley", None).unwrap();
        assert_eq!(
            w.interact_npc(commo, report())
                .unwrap()
                .completed
                .as_deref(),
            Some(field.id.as_str())
        );
        field = &rules.missions()[field.followup.as_ref().unwrap()];
    }
}

fn defeat(w: &mut World<'_>) {
    let idx = w
        .monsters()
        .iter()
        .position(|z| z.kind.id() == "mon_charred_nightmare")
        .unwrap();
    assert!(w.kill_monster(idx));
}

/// The 324 original sections must supply two officers and enough enemies.
/// Check the real stair pairs, restore at nineteen deaths, then return both
/// reports. The death path awards nothing for kills made before accepting.
#[test]
fn necropolis_retains_four_floors_and_twenty_confirmed_kills() {
    let d = data();
    let initial = expedition(LINK, &["PROF_FED"]);
    let rules = &initial.community.as_ref().unwrap().data;
    let mut route = Building::mission_route(d.data, d.maps, rules, LINK, 42).unwrap();
    assert_eq!(
        route.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(),
        [
            "Necropolis",
            "shelter_2",
            "station_radio",
            "station_radio_1"
        ]
    );
    let b = route.remove(0);
    assert_eq!(b.elevations().collect::<Vec<_>>(), [-3, -2, -1, 0]);
    for z in -3..=0 {
        assert_eq!(b.sections(z).unwrap().len(), 81);
    }
    let mut w = initial.clone();
    assert!(!b.available(&w));
    w.interact_npc(1, NpcAction::Accept).unwrap();
    assert!(b.available(&w));
    w.enter_zone_at(
        &Building::REGION.zone_id(),
        Some(b.fresh(0).unwrap()),
        b.gate(Direction::West).unwrap(),
    )
    .unwrap();
    w.populate_residents(b.sections(0), 42).unwrap();
    for (z, stairs) in [(-1, at(29, 10)), (-2, at(29, 65))] {
        w.player = stairs;
        b.travel(&mut w, Vertical::Down).unwrap();
        assert_eq!(w.player, stairs);
        w.populate_residents(b.sections(z), 42).unwrap();
    }
    let officer = |name: &str| {
        w.npcs()
            .find(|n| n.template == name)
            .map(|n| (n.id, n.position))
            .unwrap()
    };
    let (captain, cpt) = officer(CAPTAIN);
    let (commo, radio) = officer(COMMO);
    assert_eq!(cpt, at(191, 97));
    assert_eq!(radio, at(106, 66));
    approach(&mut w, cpt);
    w.interact_npc(captain, NpcAction::Talk).unwrap();
    assert_eq!(w.vault_topic(captain), Some(VaultTopic::Report));
    let sheet = w.interact_npc(captain, NpcAction::Talk).unwrap().received[0];
    assert_eq!(w.vault_topic(captain), None);
    assert!(matches!(
        w.apply(Action::Pickup(sheet)),
        Outcome::PickedUp(_)
    ));
    w.interact_npc(captain, NpcAction::Accept).unwrap();
    approach(&mut w, radio);
    let freq = w.interact_npc(commo, NpcAction::Talk).unwrap().received[0];
    assert!(matches!(
        w.apply(Action::Pickup(freq)),
        Outcome::PickedUp(_)
    ));
    approach(&mut w, cpt);
    w.interact_npc(captain, report()).unwrap();
    defeat(&mut w);
    w.interact_npc(captain, NpcAction::Accept).unwrap();
    assert_eq!(w.npc(captain).unwrap().quest.as_ref().unwrap().kills, 0);
    w.player = at(88, 129);
    b.travel(&mut w, Vertical::Down).unwrap();
    w.populate_residents(b.sections(-3), 42).unwrap();
    for _ in 0..19 {
        defeat(&mut w);
    }
    let mut w = resume(&initial, &w, Some(&b));
    assert_eq!(w.npc(captain).unwrap().quest.as_ref().unwrap().kills, 19);
    assert!(!w.quest_ready(captain));
    defeat(&mut w);
    assert!(w.quest_ready(captain));
    b.travel(&mut w, Vertical::Up).unwrap();
    w.populate_residents(b.sections(-2), 42).unwrap();
    approach(&mut w, cpt);
    assert_eq!(
        w.interact_npc(captain, report())
            .unwrap()
            .completed
            .as_deref(),
        Some(CULL)
    );
    assert!(w.interact_npc(captain, report()).is_err());
    for stairs in [at(29, 65), at(29, 10)] {
        w.player = stairs;
        b.travel(&mut w, Vertical::Up).unwrap();
    }
    w.enter_zone("valley", None).unwrap();
    assert_eq!(
        w.interact_npc(1, report()).unwrap().completed.as_deref(),
        Some(LINK)
    );
    assert!(w.instance(sheet).is_none());
    let mut w = resume(&initial, &w, Some(&b));
    assert!(w.interact_npc(1, report()).is_err());
}

/// Trace the seeded walk through doors using actual sledge strikes and gate
/// controls. Keep the original terrain and omit combat during path searches.
#[test]
fn necropolis_has_a_round_trip_from_the_surface_to_twenty_targets() {
    let d = data();
    let floor = |z| {
        d.sites
            .build_floor(d.data, d.maps, "Necropolis", z, 42)
            .unwrap()
            .generated
    };
    let surface = floor(0).map;
    let marker = {
        let reachable = surface.connected_to(at(0, 108));
        Direction::ALL
            .into_iter()
            .filter_map(|dir| at(36, 84).neighbor(dir))
            .find(|&p| reachable(p) && surface.standing_cost(p).is_some())
            .expect("no route to necropolis_a_29")
    };
    assert!(surface
        .route(at(0, 108), marker, crate::Distance::Circular)
        .is_some());
    assert!(surface
        .route(marker, at(29, 10), crate::Distance::Circular)
        .is_some());
    let mut sewer = World::new(floor(-1).map, at(29, 10)).unwrap();
    sewer.enable_settlement(Calendar::default()).unwrap();
    let hammer = sewer
        .give_starting_item(d.data.item_kind("hammer_sledge").unwrap())
        .unwrap();
    sewer.wield_starting_item(hammer).unwrap();
    for point in [at(34, 22), at(28, 176), at(7, 120), at(29, 96)] {
        approach_by_route(&mut sewer, point);
        for _ in 0..200 {
            if sewer.map().standing_cost(point).is_some() {
                break;
            }
            sewer.bash_at(point).unwrap();
        }
        assert!(sewer.map().standing_cost(point).is_some());
    }
    assert!(sewer.map().connected_to(at(29, 10))(at(29, 65)));
    let mut vault = World::new(floor(-2).map, at(29, 65)).unwrap();
    vault.enable_settlement(Calendar::default()).unwrap();
    for lever in [at(129, 101), at(158, 101), at(113, 60), at(86, 112)] {
        approach_by_route(&mut vault, lever);
        assert!(vault.toggle_gate(lever).unwrap());
    }
    let reached = vault.map().connected_to(at(29, 65));
    assert!(reached(at(191, 97)) && reached(at(106, 66)) && reached(at(88, 129)));
    let last = World::from_vault(floor(-3), 42).unwrap();
    let reached = last.map().connected_to(at(88, 129));
    assert!(
        last.monsters()
            .iter()
            .filter(|m| m.kind.id() == "mon_charred_nightmare" && reached(m.position))
            .count()
            >= 20
    );
}

fn approach_by_route(w: &mut World<'_>, target: Point) {
    let near = {
        let reachable = w.map().connected_to(w.player());
        Direction::ALL
            .into_iter()
            .filter_map(|d| target.neighbor(d))
            .find(|&p| reachable(p) && w.map().standing_cost(p).is_some())
            .unwrap_or_else(|| panic!("cannot reach {target:?}"))
    };
    w.player = near;
}

/// The frequency list exists once, whether the player asks for it in the short
/// talk or by the topics of BN. The test takes it in a conversation, reports
/// the captain's job and accepts the operator's own job, which needs the list.
#[test]
fn necropolis_conversation_and_short_talk_share_one_frequency_list() {
    const ASK: &str = "[MISSION] The captain sent me to get a frequency list from you.";
    let mut initial = expedition(REPEATER, &["PROF_MILITARY"]);
    initial.enable_wave(crate::Wave::CURRENT).unwrap();
    let commo = initial.spawn_npc(COMMO, at(1, 1)).unwrap();
    let mut start = initial.clone();
    start.interact_npc(1, NpcAction::Talk).unwrap();
    start.interact_npc(1, NpcAction::Accept).unwrap();

    let mut w = start.clone();
    w.interact_npc(commo, NpcAction::Open).unwrap();
    assert!(!offers(&w, commo, "Do you need any help?"));
    answer(&mut w, commo, ASK);
    let given = answer(&mut w, commo, "Thanks.").received;
    assert_eq!(given.len(), 1);
    assert_eq!(w.item_id(w.instance(given[0]).unwrap().kind), LIST);
    assert!(w.mission_variables().unwrap().has_og_comm_freq);
    let mut w = resume(&initial, &w, None);
    assert!(!offers(&w, commo, ASK));
    assert_eq!(w.vault_topic(commo), None);
    assert!(w.interact_npc(commo, NpcAction::Talk).is_err());
    w.interact_npc(1, report()).unwrap();
    answer(&mut w, commo, "Do you need any help?");
    answer(&mut w, commo, "Tell me about it.");
    answer(&mut w, commo, "I'll do it!");
    let quest = w.npc(commo).unwrap().quest.as_ref().unwrap();
    assert_eq!(
        (quest.id.as_str(), quest.status),
        (REPEATER, QuestStatus::Active)
    );
    resume(&initial, &w, None);

    let mut w = start;
    w.interact_npc(commo, NpcAction::Talk).unwrap();
    w.interact_npc(commo, NpcAction::Open).unwrap();
    assert!(!offers(&w, commo, ASK));
}

/// The captain writes one report for the representative. He hands it over when
/// his topic opens, and neither way of talking gives another one while the
/// first one lies at the player's feet.
#[test]
fn necropolis_conversation_gives_one_report() {
    let mut initial = expedition(LINK, &["PROF_FED"]);
    initial.enable_wave(crate::Wave::CURRENT).unwrap();
    initial.set_manual_pickup(true);
    let captain = initial.spawn_npc(CAPTAIN, at(1, 1)).unwrap();
    let mut w = initial.clone();
    w.interact_npc(1, NpcAction::Accept).unwrap();
    w.interact_npc(captain, NpcAction::Talk).unwrap();
    assert_eq!(w.vault_topic(captain), Some(VaultTopic::Report));
    w.interact_npc(captain, NpcAction::Open).unwrap();
    let ask = "[MISSION] I was asked to get a report from you to send to your superiors.";
    let given = answer(&mut w, captain, ask).received;
    assert_eq!(given.len(), 1);
    assert_eq!(w.item_id(w.instance(given[0]).unwrap().kind), SHEET);
    assert_eq!(w.vault_topic(captain), None);
    let mut w = resume(&initial, &w, None);
    answer(&mut w, captain, "Thank you.");
    assert!(!offers(&w, captain, ask));
    assert!(w.interact_npc(captain, NpcAction::Talk).is_err());
}

/// What: in a standard campaign (without `with_necropolis`), CPT blocks
/// uncredentialed civilians (including `badge_marshal` only carried in a bag)
/// from accepting `MISSION_OLD_GUARD_NEC_1`, lets a soldier grant clearance
/// via the normal dialogue reply, lets them accept `LOCATE`, lets SFC hand
/// over `necropolis_freq`, and reloads cleanly (#482).
/// Why: `underground_issuer()` previously returned `false` outside preselected
/// expedition starts, locking credential replies with `TalkLock::Mission`.
/// How: build a plain `community_catalog()` world with `CAPTAIN` and `COMMO`.
#[test]
fn standard_campaign_necropolis_clearance_blocks_civilian_and_unlocks_soldier() {
    let d = data();
    let rules = d.data.community_catalog().unwrap();
    let make_world = |traits: &[&str]| {
        let mut w = base(rules, CAPTAIN);
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        let profile = CharacterProfile::valley(Survivor::new(d.data), 0);
        w.set_survivor(profile.survivor(d.data)).unwrap();
        w.enable_training(&profile).unwrap();
        w.enable_mutations(traits).unwrap();
        w.enable_mission_events(None).unwrap();
        w.enable_mission_rewards().unwrap();
        w.spawn_npc(COMMO, at(1, 1)).unwrap();
        w
    };

    // Uncredentialed civilian with badge only carried (not worn) stays blocked.
    let mut civ = make_world(&[]);
    let _badge = civ
        .give_starting_item(d.data.item_kind("badge_marshal").unwrap())
        .unwrap();
    assert_eq!(civ.vault_topic(1), None);
    assert!(!civ.expedition_offer(1));
    assert!(civ.interact_npc(1, NpcAction::Accept).is_err());

    // Soldier unlocks clearance through CPT's normal dialogue reply and gets frequencies from SFC.
    let initial = make_world(&["PROF_MILITARY"]);
    let mut w = initial.clone();
    assert_eq!(w.vault_clearance_topic(1), Some(VaultTopic::Military));
    assert!(!w.expedition_offer(1));
    w.interact_npc(1, NpcAction::Open).unwrap();
    let military = "This seems like a military matter to me, I'm here to assist.";
    assert!(offers(&w, 1, military), "military reply must be unlocked");
    answer(&mut w, 1, military);
    assert!(w.expedition_offer(1));
    w.interact_npc(1, NpcAction::Accept).unwrap();
    assert_eq!(w.vault_topic(2), Some(VaultTopic::Frequencies));
    let freq = w.interact_npc(2, NpcAction::Talk).unwrap().received;
    assert_eq!(freq.len(), 1);
    assert_eq!(w.item_id(w.instance(freq[0]).unwrap().kind), LIST);
    let _ = resume(&initial, &w, None);
}
