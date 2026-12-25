//! Handing over control to a companion (`N09:control`, BN
//! `avatar::control_npc`).
use std::path::Path;
use std::sync::OnceLock;

use crt_core::character::CharacterProfile;
use crt_core::community::{ControlRefusal, NpcAction};
use crt_core::{Action, Catalog, MapSpec, Outcome, Point, Survivor, Wave, World};
use serde_json::{json, Value};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn profile() -> CharacterProfile {
    let mut profile = CharacterProfile::valley(Survivor::new(data()), 0);
    profile.skills.insert("melee".into(), 3);
    profile.skills.insert("cooking".into(), 4);
    profile
}

fn blank(wave: Wave) -> World<'static> {
    let data = data();
    let row = ".".repeat(24);
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [row, row, row, row, row],
        "fill_ter": "t_floor"
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), p(1, 1)).unwrap();
    w.enable_wave(wave).unwrap();
    w.seed_combat(42);
    let profile = profile();
    w.set_survivor(profile.survivor(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w.equip_profile(&profile).unwrap();
    w.enable_training(&profile).unwrap();
    w.enable_martial_arts(2, &[]).unwrap();
    w.enable_mutations(&[]).unwrap();
    w.enable_community(data.community_catalog().unwrap())
        .unwrap();
    w
}

/// A current game with one companion who follows the survivor, and a knife in
/// the survivor's hand.
fn party() -> (World<'static>, u32) {
    let (w, _, id) = party_with(&[]);
    (w, id)
}

fn party_with(monsters: &[(&str, Point)]) -> (World<'static>, World<'static>, u32) {
    let mut w = blank(Wave::CURRENT);
    for &(kind, at) in monsters {
        w.spawn_monster(at, kind).unwrap();
    }
    let origin = w.clone();
    let knife = w
        .give_starting_item(data().item_kind("knife_combat").unwrap())
        .unwrap();
    w.wield_starting_item(knife).unwrap();
    let id = w.spawn_npc("survivor_camper", p(2, 1)).unwrap();
    w.interact_npc(id, NpcAction::Follow).unwrap();
    (w, origin, id)
}

fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn resume(w: &World<'_>) -> World<'static> {
    resume_into(w, blank(Wave::CURRENT))
}

fn resume_into(w: &World<'_>, mut fresh: World<'static>) -> World<'static> {
    let text = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    fresh
        .restore_snapshot(&serde_json::from_slice(&text).unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(saved(w), saved(&fresh));
    fresh
}

/// Control moves into the companion's body and back with no time passing, and
/// the whole saved game is then as it was: bodies, gear and skills stayed.
#[test]
fn control_goes_and_returns_with_nothing_changed() {
    let (mut w, id) = party();
    let before = saved(&w);
    let (me, them) = (w.player(), w.npc(id).unwrap().position);
    let weapon = w.npc(id).unwrap().gear.clone().and_then(|g| g.weapon);
    let strength = w.npc(id).unwrap().strength;

    w.control_npc(id).unwrap();
    assert_eq!(w.left_body(), Some(id));
    assert_eq!(w.player(), them);
    assert_eq!(w.npc(id).unwrap().position, me);
    assert_eq!(u16::from(w.survivor().unwrap().strength), strength);
    assert_eq!(
        w.snapshot()
            .map(|s| serde_json::to_value(s).unwrap()["inventory"]["weapon"].clone())
            .unwrap(),
        json!(weapon)
    );

    w.control_npc(id).unwrap();
    assert_eq!(w.left_body(), None);
    assert_eq!(saved(&w), before);
}

/// A game saved while the player is in the other body resumes with both
/// characters as they were, also after turns have passed, and the way back
/// still works.
#[test]
fn a_save_in_the_other_body_resumes_both_characters() {
    let (mut w, id) = party();
    w.control_npc(id).unwrap();
    let mut fresh = resume(&w);
    for _ in 0..20 {
        assert!(matches!(w.apply(Action::Wait), Outcome::Waited));
        assert!(matches!(fresh.apply(Action::Wait), Outcome::Waited));
    }
    assert_eq!(saved(&w), saved(&fresh));
    let mut fresh = resume(&fresh);
    fresh.control_npc(id).unwrap();
    assert_eq!(fresh.survivor().unwrap().melee, 3);
    resume(&fresh);
}

/// What happens to the body that the player left is still there on return: a
/// monster's wounds are on the survivor again.
#[test]
fn the_left_body_keeps_the_harm_done_to_it() {
    let (mut w, origin, id) = party_with(&[("mon_zombie_brute", p(0, 1))]);
    let whole = w.hp();
    w.control_npc(id).unwrap();
    let start = w.npc(id).unwrap().hp;
    for _ in 0..200 {
        w.apply(Action::Wait);
        if w.npc(id).unwrap().hp < start {
            break;
        }
    }
    let hurt = w.npc(id).unwrap();
    assert!(
        hurt.alive() && hurt.hp < start,
        "no wound: {} (player hp {})",
        hurt.hp,
        w.hp()
    );
    let mut w = resume_into(&w, origin.clone());
    w.control_npc(id).unwrap();
    assert!(w.hp() < whole, "{} of {whole}", w.hp());
    resume_into(&w, origin);
}

/// A dead old body cannot be taken again, and the player plays on in the
/// companion's body.
#[test]
fn a_dead_left_body_cannot_be_taken_again() {
    // West of the left body, so all three hulks target it before the player.
    let (mut w, origin, id) = party_with(&[
        ("mon_zombie_hulk", p(0, 0)),
        ("mon_zombie_hulk", p(0, 1)),
        ("mon_zombie_hulk", p(0, 2)),
    ]);
    w.control_npc(id).unwrap();
    for _ in 0..200 {
        if !w.npc(id).unwrap().alive() {
            break;
        }
        w.apply(Action::Wait);
    }
    assert!(
        !w.npc(id).unwrap().alive(),
        "the old body lives (hp {}, player hp {})",
        w.npc(id).unwrap().hp,
        w.hp()
    );
    assert!(w.hp() > 0, "the player died too");
    assert_eq!(w.control_npc(id), Err(ControlRefusal::OldBodyDead));
    assert_eq!(w.left_body(), Some(id));
    resume_into(&w, origin);
}

/// Only an ally who follows can be controlled; a refusal changes nothing, and
/// a game from before this rule has no handover at all.
#[test]
fn a_refused_handover_changes_nothing() {
    let (mut w, id) = party();
    w.interact_npc(id, NpcAction::Guard).unwrap();
    let before = saved(&w);
    assert_eq!(w.control_npc(id), Err(ControlRefusal::NotFollowing));
    assert_eq!(saved(&w), before);

    let mut old = blank(Wave::of_release("0.209.0").unwrap());
    let id = old.spawn_npc("survivor_camper", p(2, 1)).unwrap();
    old.interact_npc(id, NpcAction::Follow).unwrap();
    assert_eq!(old.control_npc(id), Err(ControlRefusal::Unavailable));
}

/// Multi-unit discrete stacks stay completely with the body that carried them:
/// taking control of a companion must not split or leak extra units into the
/// companion's inventory, and returning restores all units to the survivor.
#[test]
fn multi_unit_stack_stays_with_its_owner() {
    let mut w = blank(Wave::CURRENT);
    let rag = data().item_kind("rag").unwrap();
    for _ in 0..3 {
        w.give_starting_item(rag).unwrap();
    }
    let id = w.spawn_npc("survivor_camper", p(2, 1)).unwrap();
    w.interact_npc(id, NpcAction::Follow).unwrap();
    let count_rags = |w: &World<'_>| {
        w.instances()
            .filter(|i| i.position.is_none() && i.kind == rag)
            .map(|i| u32::from(i.count))
            .sum::<u32>()
    };
    assert_eq!(count_rags(&w), 3);

    w.control_npc(id).unwrap();
    assert_eq!(count_rags(&w), 0, "no rag may leak to the companion");
    let left_rags = w
        .npc(id)
        .unwrap()
        .gear
        .as_ref()
        .map_or(0, |g| g.carried.len());
    assert_eq!(left_rags, 3, "all three rags stay on the left body");
    let mut w = resume(&w);

    w.control_npc(id).unwrap();
    assert_eq!(count_rags(&w), 3, "all three rags return to the survivor");
    resume(&w);
}

/// Tampered `stand` and `control` fields (skill level, dexterity, `base_speed`,
/// `given.survivor`, and outfit item IDs) are rejected on snapshot restore.
#[test]
fn tampered_stand_and_control_fields_are_rejected() {
    let (mut w, id) = party();
    w.control_npc(id).unwrap();
    let base: Value = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let idx = (id - 1) as usize;
    let stand_skills = format!("/community/npcs/{idx}/features/stand/skills");
    let stand = format!("/community/npcs/{idx}/features/stand");
    let mutations: [(&str, &str, Value); 6] = [
        (&stand_skills, "cooking", json!(11)),
        (&stand, "dexterity", json!(101)),
        ("/features/control/own", "base_speed", json!(999)),
        ("/features/control/given", "base_speed", json!(999)),
        ("/features/control/given/survivor", "strength", json!(0)),
        ("/features/control/own/outfit", "carried", json!([999_999])),
    ];
    for (path, key, value) in mutations {
        let mut tampered = base.clone();
        tampered
            .pointer_mut(path)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .insert(key.into(), value);
        let mut fresh = blank(Wave::CURRENT);
        let parsed = serde_json::from_value(tampered);
        let ok = parsed.is_ok()
            && fresh
                .restore_snapshot(&parsed.unwrap(), |_| unreachable!())
                .is_ok();
        assert!(!ok, "expected rejection for {path}.{key}");
    }
}

/// Switching directly from companion B to companion C returns through A's
/// slot cleanly when A is alive in the same zone and free.
#[test]
fn switching_between_same_zone_companions_restores_the_first() {
    let (mut w, b) = party();
    let c = w.spawn_npc("survivor_camper", p(1, 2)).unwrap();
    w.interact_npc(c, NpcAction::Follow).unwrap();
    let a_pos = w.player();
    let b_pos = w.npc(b).unwrap().position;
    let c_pos = w.npc(c).unwrap().position;
    let b_name = w.npc(b).unwrap().name.clone();

    w.control_npc(b).unwrap();
    assert_eq!(w.left_body(), Some(b));
    assert_eq!(w.player(), b_pos);

    w.control_npc(c).unwrap();
    assert_eq!(w.left_body(), Some(c));
    assert_eq!(w.player(), c_pos);
    assert_eq!(w.npc(b).unwrap().name, b_name);
    assert_eq!(w.npc(b).unwrap().position, b_pos);
    assert_eq!(w.npc(c).unwrap().position, a_pos);
    resume(&w);
}

/// Visibility caches refresh immediately upon body swap (zero turns elapsed),
/// matching BN `avatar::control_npc` resetting light and map visibility.
#[test]
fn visibility_refreshes_immediately_after_swap() {
    let data = data();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [
            ".......",
            ".......",
            ".......",
            "###.###",
            "......."
        ],
        "fill_ter": "t_grass",
        "terrain": {"#": "t_wall"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), p(2, 4)).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.seed_combat(42);
    let profile = profile();
    w.set_survivor(profile.survivor(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.equip_profile(&profile).unwrap();
    w.enable_training(&profile).unwrap();
    w.enable_martial_arts(2, &[]).unwrap();
    w.enable_mutations(&[]).unwrap();
    w.enable_senses(crt_core::Calendar::new(0, 12, 30).unwrap())
        .unwrap();
    w.enable_community(data.community_catalog().unwrap())
        .unwrap();
    let id = w.spawn_npc("survivor_camper", p(3, 4)).unwrap();
    w.interact_npc(id, NpcAction::Follow).unwrap();
    assert!(w.can_see(p(2, 4)) && !w.can_see(p(3, 0)));

    w.control_npc(id).unwrap();
    assert!(w.can_see(p(3, 0)));

    w.control_npc(id).unwrap();
    assert!(w.can_see(p(2, 4)) && !w.can_see(p(3, 0)));
}

/// With BN `NO_NPC_FOOD`, food, water, fatigue, and sleep debt stay with the
/// controller across swaps while the left body is reset to sated values.
/// Calorie capacity stays with each body's mutations so snapshots restore.
#[test]
fn no_npc_food_keeps_controller_needs_across_swap() {
    let things = Catalog::from_json(
        &json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"EXTERNAL_OPTION","name":"NO_NPC_FOOD","stype":"bool","value":true},
            {"type":"mutation","id":"EATHEALTH","name":{"str":"Hyper-Metabolism"},"description":"more kcal","points":15,"kcal_scale":0.3}
        ])
        .to_string(),
    )
    .unwrap();
    let comm = crt_core::community::CommunityCatalog::from_json(
        &json!([
            {"type":"faction","id":"no_faction","name":"none","likes_u":0,"respects_u":0},
            {"type":"npc_class","id":"NC_PLAIN","name":"plain","job_description":"plain"},
            {"type":"npc","id":"buddy","name_unique":"Buddy","class":"NC_PLAIN","faction":"no_faction"}
        ])
        .to_string(),
    )
    .unwrap();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ["......", "......", "......"],
        "fill_ter": "t_floor"
    }))
    .unwrap();
    let make = || {
        let mut w = World::new(spec.build(&things).unwrap(), p(1, 1)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(&things)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_mutations(&["EATHEALTH"]).unwrap();
        w.enable_community(&comm).unwrap();
        w
    };
    let check_resume = |w: &World<'_>| {
        let text = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
        let mut fresh = make();
        fresh
            .restore_snapshot(&serde_json::from_slice(&text).unwrap(), |_| unreachable!())
            .unwrap();
        fresh
    };
    let mut w = make();
    let id = w.spawn_npc("buddy", p(2, 1)).unwrap();
    w.interact_npc(id, NpcAction::Follow).unwrap();
    let mut snap: Value = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let healthy = snap["needs"]["healthy_kcal"].as_i64().unwrap();
    assert_eq!(healthy, 22_750);
    let stomach = snap["needs"]["stomach_kcal"].as_i64().unwrap();
    let target_kcal = 20_000;
    snap["needs"]["stored_kcal"] = json!(target_kcal);
    snap["needs"]["hunger"] = json!((healthy - target_kcal - stomach).max(0));
    snap["needs"]["thirst"] = json!(350);
    snap["needs"]["fatigue"] = json!(420);
    snap["needs"]["sleep_deprivation"] = json!(180);
    let mut w = make();
    w.restore_snapshot(&serde_json::from_value(snap).unwrap(), |_| unreachable!())
        .unwrap();

    w.control_npc(id).unwrap();
    let mut w = check_resume(&w);
    let needs = w.needs().unwrap();
    assert_eq!(needs.healthy_kcal, 17_500);
    assert_eq!(needs.stored_kcal, 17_500);
    assert_eq!(needs.hunger, 0);
    assert_eq!(needs.thirst, 350);
    assert_eq!(needs.fatigue, 420);
    assert_eq!(needs.sleep_deprivation, 180);
    let left_needs = &w.npc(id).unwrap().needs;
    assert_eq!(left_needs.hunger, 100);
    assert_eq!(left_needs.thirst, 0);
    assert_eq!(left_needs.fatigue, 0);
    assert_eq!(left_needs.sleep_deprivation, 0);

    w.control_npc(id).unwrap();
    let w = check_resume(&w);
    let needs = w.needs().unwrap();
    assert_eq!(needs.healthy_kcal, 22_750);
    assert_eq!(needs.stored_kcal, 17_500);
    assert_eq!(needs.hunger, 5_250);
    assert_eq!(needs.thirst, 350);
    assert_eq!(needs.fatigue, 420);
    assert_eq!(needs.sleep_deprivation, 180);
}

/// A survivor with installed CBMs can hand over control to a companion and
/// return with every implant, power balance, and active toggle intact, while
/// an extended bionic weapon still refuses handover until retracted.
#[test]
fn bionic_survivor_takes_and_returns_body_preserving_implants() {
    static BIONIC_DATA: OnceLock<Catalog> = OnceLock::new();
    let bdata = BIONIC_DATA.get_or_init(|| {
        let mut c =
            Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap();
        c.enable_implant_rules();
        c
    });
    let make_bionic = || {
        let row = ".".repeat(24);
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [row, row, row, row, row],
            "fill_ter": "t_floor"
        }))
        .unwrap();
        let mut w = World::new(spec.build(bdata).unwrap(), p(1, 1)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.seed_combat(42);
        let prof = profile();
        w.set_survivor(prof.survivor(bdata)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_needs().unwrap();
        w.equip_profile(&prof).unwrap();
        w.enable_training(&prof).unwrap();
        w.enable_martial_arts(2, &[]).unwrap();
        w.enable_mutations(&[]).unwrap();
        w.enable_community(bdata.community_catalog().unwrap())
            .unwrap();
        w.enable_environment(crt_core::Calendar::new(0, 12, 14).unwrap(), 42)
            .unwrap();
        w.enable_surgery(
            &["bio_power_storage", "bio_flashlight", "bio_blade"],
            50_000,
            20,
        )
        .unwrap();
        w
    };
    let mut w = make_bionic();
    let b = w.spawn_npc("survivor_camper", p(2, 1)).unwrap();
    w.interact_npc(b, NpcAction::Follow).unwrap();
    let c = w.spawn_npc("survivor_camper", p(1, 2)).unwrap();
    w.interact_npc(c, NpcAction::Follow).unwrap();

    // Extended implant weapon must still be retracted before handover.
    w.set_bionic("bio_blade", true).unwrap();
    assert!(w.implant_weapon().is_some());
    let locked = saved(&w);
    assert_eq!(w.control_npc(b), Err(ControlRefusal::Implants));
    assert_eq!(saved(&w), locked);

    // Retract blade, switch on flashlight, and hand over control cleanly.
    w.set_bionic("bio_blade", false).unwrap();
    w.set_bionic("bio_flashlight", true).unwrap();
    assert!(w.bionic_active("bio_flashlight"));
    let power_before = w.bionic_power_j();
    let cap_before = w.bionic_capacity_j();

    w.control_npc(b).unwrap();
    assert_eq!(w.left_body(), Some(b));
    assert_eq!(w.bionic_capacity_j(), 0);
    assert!(!w.has_bionic("bio_flashlight"));
    assert!(!w.has_bionic("bio_power_storage"));

    // Snapshot round-trip and wait in companion B's body.
    let mut w = resume_into(&w, make_bionic());
    for _ in 0..5 {
        assert!(matches!(w.apply(Action::Wait), Outcome::Waited));
    }

    // Direct jump B -> C preserves A's stored bionics and keeps C clean.
    w.control_npc(c).unwrap();
    assert_eq!(w.left_body(), Some(c));
    assert_eq!(w.bionic_capacity_j(), 0);
    let mut w = resume_into(&w, make_bionic());

    // Return to A restores every implant, power balance, and active toggle.
    w.control_npc(c).unwrap();
    assert_eq!(w.left_body(), None);
    assert!(w.has_bionic("bio_power_storage"));
    assert!(w.has_bionic("bio_flashlight"));
    assert!(w.has_bionic("bio_blade"));
    assert!(w.bionic_active("bio_flashlight"));
    assert_eq!(w.bionic_capacity_j(), cap_before);
    assert_eq!(w.bionic_power_j(), power_before);
    resume_into(&w, make_bionic());
}
