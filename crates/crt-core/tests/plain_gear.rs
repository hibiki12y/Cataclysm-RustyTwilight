//! Wearing what only BN's general rule wears: holsters, sheaths, quivers,
//! pouches and jewelry (BN `Character::can_wear`).

use std::{path::Path, sync::OnceLock};

use crt_core::{
    Action, BodyPart, Calendar, Catalog, MapSpec, Outcome, Point, Survivor, Wave, WearDenial, World,
};
use serde_json::{json, Value};

const START: Point = Point { x: 0, y: 0 };
const SUPPLIES: Point = Point { x: 1, y: 0 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_for_mission(&root).unwrap()
    })
}

fn blank() -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["......"],"fill_ter":"t_floor"})).unwrap();
    World::new(spec.build(data()).unwrap(), START).unwrap()
}

/// A fighting survivor of `wave`.
fn start(wave: Wave) -> World<'static> {
    let mut w = blank();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.seed_combat(4);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_wave(wave).unwrap();
    w.enable_needs().unwrap();
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
        .unwrap();
    w
}

fn current() -> World<'static> {
    start(Wave::CURRENT)
}

fn earlier() -> Wave {
    Wave::of_release("0.209.0").unwrap()
}

/// Put one `id` on the next square and pick it up.
fn take(w: &mut World, id: &str) -> u64 {
    let item = w.place_single_by_id(SUPPLIES, id).unwrap();
    let outcome = w.apply(Action::Pickup(item));
    assert!(
        w.instance(item).unwrap().position.is_none(),
        "{id}: {outcome:?}"
    );
    item
}

fn wear(w: &mut World, id: &str) -> u64 {
    let item = take(w, id);
    if !w.instance(item).unwrap().equipped {
        let outcome = w.apply(Action::ToggleInstance(item));
        assert!(
            matches!(outcome, Outcome::Worn(_)),
            "{id}: {outcome:?} {:?}",
            w.wear_denial(item)
        );
    }
    item
}

/// Carry `id` and try to put it on.
fn refused(w: &mut World, id: &str) -> Option<WearDenial> {
    let item = take(w, id);
    let worn = w.worn_armor_ids().count();
    let why = w.wear_denial(item);
    if why.is_some() {
        assert_eq!(
            w.apply(Action::ToggleInstance(item)),
            Outcome::Blocked,
            "{id}"
        );
        assert_eq!(w.worn_armor_ids().count(), worn);
    }
    why
}

fn save(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn resume(source: &World) -> World<'static> {
    // A restore wants a fresh world with the same simulation rules.
    let mut w = start(source.wave().unwrap());
    w.restore_snapshot(&source.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(save(&w), save(source));
    w
}

fn toggle(w: &mut World, item: u64) -> Outcome {
    w.apply(Action::ToggleInstance(item))
}

/// What: every holster, sheath, quiver, pouch and bandolier of BN's data can
/// be worn. Why: their `covers` name "either" leg, a hand or nothing that the
/// older readers accept. How: put each on a bare survivor and take it off.
#[test]
fn every_holster_and_bandolier_can_be_worn() {
    let gear: Vec<&str> = data()
        .item_ids()
        .filter(|&id| {
            let kind = data().item_kind(id).unwrap();
            let def = data().definition_for_item(kind).unwrap();
            matches!(def.kind.as_str(), "ARMOR" | "TOOL_ARMOR")
                && !def.flags.iter().any(|f| f.starts_with("POWERARMOR_"))
        })
        .collect();
    let w = current();
    let holds: Vec<&str> = gear
        .iter()
        .copied()
        .filter(|id| {
            let mut w = w.clone();
            let item = w.place_single_by_id(SUPPLIES, id).unwrap();
            w.holster_spec(item).is_some() || w.bandolier_spec(item).is_some()
        })
        .collect();
    assert!(holds.len() > 60, "{}", holds.len());
    let mut refused = Vec::new();
    for id in holds {
        let mut w = w.clone();
        let item = w.place_single_by_id(SUPPLIES, id).unwrap();
        w.apply(Action::Pickup(item));
        if !w.instance(item).unwrap().equipped && !matches!(toggle(&mut w, item), Outcome::Worn(_))
        {
            refused.push(id);
        }
    }
    assert_eq!(refused, Vec::<&str>::new());
}

/// What: a sheath, a quiver and a leg holster are worn together, hold their
/// things, keep them over a save and can be taken off. Why: BN refuses no
/// layer, so one of these must not push another off. How: wear all on one
/// leg, fill two, resume, draw.
#[test]
fn leg_gear_stacks_and_keeps_its_contents() {
    let mut w = current();
    let sheath = wear(&mut w, "sheath");
    let quiver = wear(&mut w, "quiver");
    let scabbard = wear(&mut w, "scabbard");
    let knife = take(&mut w, "knife_combat");
    let arrow = take(&mut w, "arrow_wood");
    w.holster_item(sheath, knife).unwrap();
    w.load_bandolier(quiver, arrow, 1).unwrap();
    assert_eq!(w.worn_armor_ids().count(), 3);
    let mut w = resume(&w);
    assert_eq!(w.worn_armor_ids().count(), 3);
    w.draw_holstered(sheath, knife).unwrap();
    assert!(w.weapon_instance() == Some(knife));
    assert!(matches!(toggle(&mut w, scabbard), Outcome::Removed(_)));
}

/// What: the legs carry the burden of worn leg gear. Why: a worn piece has
/// its own encumbrance, not only a place to hold things. How: compare before
/// and after.
#[test]
fn worn_leg_gear_burdens_the_leg() {
    let mut w = current();
    let kind = data().item_kind("quiver").unwrap();
    let burden = w.armor_stats(kind).unwrap().encumbrance_on(BodyPart::LegL);
    assert!(burden > 0);
    let quiver = wear(&mut w, "quiver");
    assert_eq!(
        w.armor_instance_stats(quiver)
            .unwrap()
            .encumbrance_on(BodyPart::LegL),
        burden
    );
}

/// What: at most two of one type, as BN `MAX_WORN_PER_TYPE`. Why: nothing
/// else limits pieces that never push each other off. How: a third is refused
/// with a reason.
#[test]
fn a_third_of_a_type_is_refused() {
    let mut w = current();
    wear(&mut w, "sheath");
    wear(&mut w, "sheath");
    assert_eq!(refused(&mut w, "sheath"), Some(WearDenial::OnlyOne));
}

/// What: a ring covers nothing and is still worn. Why: BN wears it. How: put
/// it on and resume.
#[test]
fn jewelry_that_covers_nothing_is_worn() {
    let mut w = current();
    let ring = wear(&mut w, "diamond_ring");
    wear(&mut w, "hairpin");
    let w = resume(&w);
    assert!(w.instance(ring).unwrap().equipped);
}

/// What: a release before this rule wears none of them. Why: old saves must
/// replay as they were. How: try a sheath in an older wave.
#[test]
fn an_older_game_wears_no_sheath() {
    let mut w = start(earlier());
    let sheath = take(&mut w, "sheath");
    assert_eq!(toggle(&mut w, sheath), Outcome::Blocked);
    assert!(!w.instance(sheath).unwrap().equipped);
}

/// What: putting a diving tank on and taking it off takes its time. Why: a
/// diver changes to a full tank under water (BN `item_wear_cost`, and 250
/// moves to take off). How: time both changes of a small tank.
#[test]
fn changing_a_diving_tank_takes_time() {
    let mut w = current();
    let tank = take(&mut w, "small_scuba_tank");
    let start = w.elapsed_moves();
    assert!(matches!(toggle(&mut w, tank), Outcome::Worn(_)));
    let on = w.elapsed_moves() - start;
    assert!(on >= 300, "{on}");
    assert!(matches!(toggle(&mut w, tank), Outcome::Removed(_)));
    let off = w.elapsed_moves() - start - on;
    assert!(off >= 250, "{off}");
}
