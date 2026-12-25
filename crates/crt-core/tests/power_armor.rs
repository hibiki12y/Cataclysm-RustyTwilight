//! Power armor (BN `Character::can_wear`, `set_transform_iuse`,
//! `is_wearing_power_armor`) and the clothing order of `armor_layers`.

use std::{path::Path, sync::OnceLock};

use crt_core::{
    Action, BodyPart, Calendar, Catalog, MapSpec, Outcome, Point, RadiationProtection, Survivor,
    Wave, WearDenial, World,
};
use serde_json::{json, Value};

const START: Point = Point { x: 0, y: 0 };
const SUPPLIES: Point = Point { x: 1, y: 0 };
const INTERFACE: &str = "bio_power_armor_interface";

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

/// A fighting survivor of `wave` with `bionics` and `power_j` in the bank.
fn start(wave: Wave, bionics: &[&str], power_j: u64) -> World<'static> {
    let mut w = blank();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.seed_combat(4);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_wave(wave).unwrap();
    w.enable_needs().unwrap();
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
        .unwrap();
    if !bionics.is_empty() {
        w.enable_surgery(bionics, power_j, 20).unwrap();
    }
    w
}

fn current() -> World<'static> {
    start(Wave::CURRENT, &[], 0)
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

fn name<'a>(w: &'a World, item: u64) -> &'a str {
    w.item_definition(w.instance(item).unwrap().kind)
        .unwrap()
        .id
        .as_str()
}

fn switch(w: &mut World, item: u64) -> bool {
    let slot = w
        .item_uses()
        .iter()
        .find(|u| u.item == item)
        .map(|u| u.slot);
    slot.is_some_and(|slot| w.use_item(item, slot).is_ok_and(|r| r.after != r.before))
}

fn save(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn resume(source: &World) -> World<'static> {
    // A restore wants a fresh world with the same simulation rules.
    let mut w = start(source.wave().unwrap(), &[], 0);
    w.restore_snapshot(&source.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(save(&w), save(source));
    w
}

fn wait(w: &mut World, turns: u32) {
    for _ in 0..turns {
        w.apply(Action::Wait);
    }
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

/// What: exoskeleton, externals, plating, mods and plain clothes go on only
/// in BN's combinations, and the exoskeleton stays while parts hang on it.
/// Why: these are the rules of BN `can_wear` and `can_takeoff`. How: try each
/// forbidden step and then the allowed one.
#[test]
fn pieces_go_on_only_in_bns_combinations() {
    let mut w = current();
    assert_eq!(
        refused(&mut w, "power_armor_helmet_basic"),
        Some(WearDenial::NeedsExoskeleton)
    );
    let shirt = wear(&mut w, "tshirt");
    assert_eq!(
        refused(&mut w, "power_armor_exo_1"),
        Some(WearDenial::OverGear)
    );
    assert!(matches!(
        w.apply(Action::ToggleInstance(shirt)),
        Outcome::Removed(_)
    ));
    let exo = wear(&mut w, "power_armor_exo_2");
    assert_eq!(
        refused(&mut w, "power_armor_exo_3"),
        Some(WearDenial::SecondExoskeleton)
    );
    assert_eq!(refused(&mut w, "tshirt"), Some(WearDenial::UnderPowerArmor));
    wear(&mut w, "army_top");
    wear(&mut w, "power_armor_plating_1");
    assert_eq!(
        refused(&mut w, "power_armor_plating_2"),
        Some(WearDenial::PlatingOverPlating)
    );
    wear(&mut w, "power_armor_helmet_light");
    assert_eq!(
        refused(&mut w, "power_armor_helmet_heavy"),
        Some(WearDenial::ExternalOverExternal)
    );
    wear(&mut w, "power_armor_frame");
    assert_eq!(
        refused(&mut w, "power_armor_frame"),
        Some(WearDenial::OnlyOne)
    );
    wear(&mut w, "heavy_power_armor_frame");
    assert_eq!(w.wear_denial(exo), Some(WearDenial::ComponentsWorn));
    assert_eq!(w.apply(Action::ToggleInstance(exo)), Outcome::Blocked);
    wear(&mut w, "power_armor_leg_hardpoint");
    wear(&mut w, "power_armor_chest_rig");
    assert_eq!(w.worn_armor_ids().count(), 8);
    resume(&w);
}

/// What: a mod needs an exoskeleton or external under it on each of its
/// parts, and holsters for power armor are wearable. Why: BN's attachment
/// rule. How: try a mod on a bare survivor, then on a suit.
#[test]
fn mods_need_something_to_attach_to() {
    let mut w = current();
    assert_eq!(
        refused(&mut w, "power_armor_frame"),
        Some(WearDenial::NeedsExoskeleton)
    );
    wear(&mut w, "power_armor_exo_1");
    for id in ["power_armor_holster", "power_armor_grenade_pouch"] {
        wear(&mut w, id);
    }
}

/// What: the 26 BN types joined by set_transform and set_transformed switch
/// on and off with their exoskeleton. Why: one switch drives the whole set.
/// How: wear six sets that together hold every pair, switch each on and off.
#[test]
fn every_set_switches_together() {
    let sets = [
        [
            "power_armor_exo_1",
            "power_armor_plating_1",
            "power_armor_helmet_basic",
        ],
        [
            "power_armor_exo_2",
            "power_armor_plating_2",
            "power_armor_helmet_heavy",
        ],
        [
            "power_armor_exo_3",
            "power_armor_plating_3",
            "power_armor_helmet_light",
        ],
        [
            "power_armor_basic",
            "depowered_plating",
            "power_armor_helmet_basic",
        ],
        [
            "power_armor_light",
            "power_armor_plating_1",
            "power_armor_helmet_light",
        ],
        [
            "power_armor_heavy",
            "power_armor_plating_2",
            "power_armor_helmet_heavy",
        ],
    ];
    let mut seen = std::collections::BTreeSet::new();
    for set in sets {
        let mut w = current();
        take(&mut w, "adv_UPS_off");
        let items: Vec<_> = set.iter().map(|id| wear(&mut w, id)).collect();
        assert!(switch(&mut w, items[0]), "{set:?}");
        for (&item, id) in items.iter().zip(set) {
            assert_eq!(name(&w, item), format!("{id}_on"));
            seen.insert(format!("{id}_on"));
            seen.insert(id.to_string());
        }
        assert!(switch(&mut w, items[0]), "{set:?}");
        for (&item, id) in items.iter().zip(set) {
            assert_eq!(name(&w, item), id);
        }
    }
    assert_eq!(seen.len(), 26);
}

/// What: a running suit takes UPS charges, survives a save, and without the
/// UPS goes back to the burden of the switched-off form. Why: BN
/// `process_tool` of power armor. How: run, resume, drop the UPS, wait.
#[test]
fn a_running_suit_draws_from_a_ups_and_stops_without_it() {
    let mut w = current();
    let ups = take(&mut w, "adv_UPS_off");
    let exo = wear(&mut w, "power_armor_exo_1");
    let plating = wear(&mut w, "power_armor_plating_1");
    let off = w.clothing_encumbrance(BodyPart::Torso);
    assert!(switch(&mut w, exo));
    let on = w.clothing_encumbrance(BodyPart::Torso);
    assert!(on < off, "{on} {off}");
    let before = w.available_ups_charges();
    wait(&mut w, 4);
    // 2.25 kW: nine units in four seconds. A charge of an advanced UPS holds
    // two, and BN pays a half charge of an odd draw by chance.
    let spent = before - w.available_ups_charges();
    assert!([8, 10].contains(&spent), "{spent}");
    let mut twin = resume(&w);
    wait(&mut w, 3);
    wait(&mut twin, 3);
    assert_eq!(save(&w), save(&twin));
    let position = w.player();
    w.apply(Action::Drop {
        id: ups,
        count: 1,
        position,
    });
    assert!(w.instance(ups).unwrap().position.is_some());
    wait(&mut w, 2);
    assert_eq!(name(&w, exo), "power_armor_exo_1");
    assert_eq!(name(&w, plating), "power_armor_plating_1");
    assert_eq!(w.clothing_encumbrance(BodyPart::Torso), off);
    assert!(!switch(&mut w, exo), "no power, no start");
}

/// What: with a powered Bionic Power Interface the suit takes bionic power
/// instead of a UPS. Why: BN asks the interface first. How: give only bionic
/// power, run, and drain it.
#[test]
fn the_interface_feeds_the_suit_from_the_bionic_bank() {
    let mut w = start(Wave::CURRENT, &[INTERFACE, "bio_power_storage"], 20_000);
    let exo = wear(&mut w, "power_armor_exo_1");
    assert!(!switch(&mut w, exo), "the interface is off");
    w.set_bionic(INTERFACE, true).unwrap();
    let bank = w.bionic_power_j();
    assert!(switch(&mut w, exo));
    wait(&mut w, 4);
    // Nine charges, two of them for each kilojoule.
    assert_eq!(bank - w.bionic_power_j(), 4500);
    wait(&mut w, 30);
    assert_eq!(name(&w, exo), "power_armor_exo_1");
}

/// What: a power armor helmet makes the wearer immune to radiation, the
/// exoskeleton alone only resists. Why: BN `is_rad_immune`. How: put on one
/// after the other and ask.
#[test]
fn a_power_armor_helmet_keeps_radiation_out() {
    let mut w = current();
    wear(&mut w, "power_armor_exo_1");
    assert_eq!(w.radiation_protection(), RadiationProtection::Resistant);
    wear(&mut w, "power_armor_helmet_basic");
    assert_eq!(w.radiation_protection(), RadiationProtection::Immune);
}

/// What: moving a garment changes which one takes a blow first, the order is
/// saved, and the default order saves nothing. Why: BN `armor_layers` and
/// `armor_absorb`. How: swap a shirt and a jacket, resume, swap back.
#[test]
fn the_chosen_order_is_saved() {
    let mut w = current();
    let shirt = wear(&mut w, "tshirt");
    let jacket = wear(&mut w, "jacket_leather");
    assert_eq!(w.armor_order(), [shirt, jacket]);
    let plain = save(&w);
    assert!(!plain.to_string().contains("layer_order"));
    assert!(!w.move_armor(shirt, false), "already innermost");
    assert!(w.move_armor(shirt, true));
    assert_eq!(w.armor_order(), [jacket, shirt]);
    assert!(save(&w).to_string().contains("layer_order"));
    let resumed = resume(&w);
    assert_eq!(resumed.armor_order(), [jacket, shirt]);
    assert!(w.move_armor(shirt, false));
    assert_eq!(save(&w), plain);
}

/// What: an older campaign keeps power armor as loot and cannot reorder
/// clothes. Why: released saves replay unchanged. How: the same steps with an
/// earlier wave.
#[test]
fn an_older_campaign_does_not_change() {
    let mut w = start(earlier(), &[], 0);
    let exo = take(&mut w, "power_armor_exo_1");
    assert!(w.armor_stats(w.instance(exo).unwrap().kind).is_none());
    assert!(!w.worn_armor_ids().any(|id| id == exo));
    let shirt = wear(&mut w, "jeans");
    wear(&mut w, "jacket_leather");
    assert!(!w.move_armor(shirt, true));
    assert_eq!(w.wear_denial(shirt), None);
    resume(&w);
}

/// What: the three exo-suits go on, switch on, draw a carried UPS while they
/// run and go off without it, over a save. Why: they are no power armor, so
/// the UPS rules carry them. How: wear, switch on, wait, resume, drop the UPS.
#[test]
fn exosuits_run_from_a_ups() {
    for id in ["exosuit_military", "exosuit_survivor", "exosuit_industrial"] {
        let mut w = current();
        let ups = take(&mut w, "adv_UPS_off");
        let charge = w.available_ups_charges();
        let suit = wear(&mut w, id);
        assert!(switch(&mut w, suit), "{id}");
        assert_eq!(name(&w, suit), format!("{id}_on"));
        wait(&mut w, 600);
        assert_eq!(name(&w, suit), format!("{id}_on"));
        let left = w.available_ups_charges();
        assert!(left < charge, "{id}: {left}/{charge}");
        let mut w = resume(&w);
        w.apply(Action::Drop {
            id: ups,
            count: 1,
            position: SUPPLIES,
        });
        w.advance_time(2_100 * 100).unwrap();
        assert_eq!(name(&w, suit), id, "{id} without power");
    }
}

/// What: a suit that covers the feet does not go on over shoes, unless it is
/// made to (`OVERSIZE` and `OUTER`, or `BELTED`). Why: BN `can_wear` refuses a
/// second pair of footwear. How: put boots on and try two exo-suits.
#[test]
fn a_suit_does_not_go_over_shoes() {
    let mut w = current();
    wear(&mut w, "boots");
    assert_eq!(
        refused(&mut w, "exosuit_survivor"),
        Some(WearDenial::Footwear)
    );
    wear(&mut w, "exosuit_military");
    wear(&mut w, "socks");
}

/// What: two items with flag `EXOSUIT` cannot be worn together, whether
/// identical or different, inactive or active, while a closed-gate `0.209.0`
/// campaign skips the power-armor wear denial rule. Why: BN `Character::can_wear`
/// rejects a second `EXOSUIT` so STR/SPEED bonuses cannot stack. How: wear
/// `exosuit_military`, try another `exosuit_military` and `exosuit_industrial`
/// before and after activating it, and check `0.209.0`.
#[test]
fn exosuits_cannot_be_stacked() {
    let mut w = current();
    take(&mut w, "adv_UPS_off");
    let mil = wear(&mut w, "exosuit_military");
    assert_eq!(
        refused(&mut w, "exosuit_military"),
        Some(WearDenial::SecondExoskeleton)
    );
    assert_eq!(
        refused(&mut w, "exosuit_industrial"),
        Some(WearDenial::SecondExoskeleton)
    );
    assert!(switch(&mut w, mil));
    assert_eq!(name(&w, mil), "exosuit_military_on");
    assert_eq!(
        refused(&mut w, "exosuit_industrial"),
        Some(WearDenial::SecondExoskeleton)
    );

    let mut old = start(earlier(), &[], 0);
    let old_mil = take(&mut old, "exosuit_military");
    assert_eq!(old.wear_denial(old_mil), None);
}
