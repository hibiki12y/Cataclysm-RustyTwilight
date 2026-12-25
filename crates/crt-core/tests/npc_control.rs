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
