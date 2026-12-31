//! Wearing what only BN's general rule wears: holsters, sheaths, quivers,
//! pouches and jewelry (BN `Character::can_wear`).

use std::{path::Path, sync::OnceLock};

use crt_core::{
    character::CharacterOptions, Action, BodyPart, Calendar, Catalog, DamageType, MapSpec, Outcome,
    Point, Survivor, Wave, WearDenial, World,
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

/// What: one armor plate goes into a worn plate carrier, and the carrier stays
/// on while it holds the plate. Why: BN asks for a free slot, because a plate
/// alone hangs on nothing. How: try a plate without a carrier, a second plate
/// and the carrier, each with its reason, then resume and take both off.
#[test]
fn a_plate_needs_a_free_carrier() {
    let mut w = current();
    let plate = "ceramic_ballistic_plate";
    assert_eq!(refused(&mut w, plate), Some(WearDenial::NoPlateCarrier));
    let bare = w.clone();
    let carrier = wear(&mut w, "ballistic_vest_esapi");
    let bullet = |w: &World<'_>, id| {
        let kind = w.instance(id).unwrap().kind;
        w.armor_profile(kind)
            .unwrap()
            .resistance(DamageType::Bullet, 0)
    };
    let plate = wear(&mut w, plate);
    assert!(bullet(&w, plate) > 0);
    let mut w = resume(&w);
    assert!(w.instance(plate).unwrap().equipped);
    let second = refused(&mut w, "hard_ballistic_plate");
    assert_eq!(second, Some(WearDenial::PlateCarrierFull));
    assert_eq!(w.wear_denial(carrier), Some(WearDenial::PlatesWorn));
    assert_eq!(toggle(&mut w, carrier), Outcome::Blocked);
    assert!(matches!(toggle(&mut w, plate), Outcome::Removed(_)));
    assert!(matches!(toggle(&mut w, carrier), Outcome::Removed(_)));
    assert_eq!(w.worn_armor_ids().count(), bare.worn_armor_ids().count());
}

/// What: a game of 0.219.0 wears no plate, and its carrier comes off freely.
/// Why: old saves must replay as they were. How: put both on in that wave.
#[test]
fn an_older_game_wears_no_plate() {
    let mut w = start(Wave::of_release("0.219.0").unwrap());
    let carrier = wear(&mut w, "ballistic_vest_esapi");
    let plate = take(&mut w, "ceramic_ballistic_plate");
    toggle(&mut w, plate);
    assert!(w.worn_armor_ids().eq([carrier]));
    assert!(matches!(toggle(&mut w, carrier), Outcome::Removed(_)));
}

/// What: a new soldier starts with the plate in the vest. Why: BN puts it on,
/// and CRT left it in the bag. How: dress the profession now and in 0.219.0.
#[test]
fn a_soldier_starts_with_the_plate_on() {
    let options = CharacterOptions {
        scenario: "evacuee".to_owned(),
        profession: "soldier".to_owned(),
        freeform: true,
        ..Default::default()
    };
    let characters = data().character_catalog().unwrap();
    let profile = characters.create(data(), &options, 42).unwrap();
    for (wave, worn) in [
        (Wave::CURRENT, true),
        (Wave::of_release("0.219.0").unwrap(), false),
    ] {
        let mut w = blank();
        w.set_survivor(profile.survivor(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_wave(wave).unwrap();
        w.equip_profile(&profile).unwrap();
        let plates: Vec<_> = w
            .instances()
            .filter(|it| {
                let def = data().definition_for_item(it.kind).unwrap();
                def.flags.contains("ARMOR_PLATE")
            })
            .collect();
        assert_eq!(plates.len(), 1);
        assert_eq!(plates[0].equipped, worn);
    }
}

/// Put `id` on with the action that the item page offers for it.
fn put_on(w: &mut World, item: u64) -> Outcome {
    w.apply(w.dressing(item))
}

/// What: everything that BN gives `armor_data` goes on the body and comes off
/// again, and a save keeps it there. Why: canteens, ropes, belts and bows are
/// no clothes by their type, so CRT left them in the bag. How: wear each one
/// alone, but a part of power armor only on its frame.
#[test]
fn supplies_with_armor_data_are_worn() {
    let supplies = [
        "2lcanteen",
        "LAW_Packed",
        "belt223",
        "camelbak",
        "canteen",
        "canteen_wood",
        "compositebow",
        "flask_hip",
        "hide_bag",
        "longbow",
        "rope_30",
        "rope_6",
        "seatbelt",
        "shotbelt_20",
        "vine_30",
        "waterskin",
        "waterskin3",
        "briefcase_smg",
    ];
    for id in supplies {
        let mut w = current();
        let item = take(&mut w, id);
        if w.instance(item).unwrap().equipped {
            w.apply(w.dressing(item));
        }
        assert!(!w.worn_armor_ids().any(|worn| worn == item), "{id}");
        let on = put_on(&mut w, item);
        assert!(matches!(on, Outcome::Worn(_)), "{id}: {on:?}");
        let mut w = resume(&w);
        assert!(w.worn_armor_ids().eq([item]), "{id}");
        let off = put_on(&mut w, item);
        assert!(matches!(off, Outcome::Removed(_)), "{id}: {off:?}");
    }
    let mut w = current();
    let canteen = refused(&mut w, "power_armor_canteen");
    assert_eq!(canteen, Some(WearDenial::NeedsExoskeleton));
}

/// What: a child item changes single members of the `armor_data` of its parent,
/// and the pockets of a worn water pack count. Why: BN reads the slot that way.
/// How: compare the short and the long rope, and the room with a camelbak on.
#[test]
fn a_child_overrides_single_members_of_armor_data() {
    let w = current();
    let stats = |id| w.armor_stats(data().item_kind(id).unwrap()).unwrap();
    let ropes = [stats("rope_6"), stats("rope_30")];
    assert_eq!(ropes.map(|r| r.encumbrance), [3, 12]);
    assert!(ropes.iter().all(|r| r.covers(BodyPart::Torso)));
    assert_eq!(stats("canteen").encumbrance, 2);
    assert_eq!(stats("power_armor_canteen").encumbrance, 4);
    assert!(stats("power_armor_canteen").covers(BodyPart::LegL));
    let mut w = w;
    let before = w.load().storage_ml;
    let pack = take(&mut w, "camelbak");
    put_on(&mut w, pack);
    assert_eq!(w.load().storage_ml, before + 1000);
}

/// What: a new camper starts with the canteen on the leg and drinks from it
/// there. Why: BN wears it at the start (`newcharacter.cpp`), and a worn vessel
/// must stay as useful as one of the bag. How: dress the profession now and in
/// 0.219.0, fill the canteen, resume and drink.
#[test]
fn a_camper_starts_with_the_canteen_on() {
    let options = CharacterOptions {
        scenario: "evacuee".to_owned(),
        profession: "camper".to_owned(),
        freeform: true,
        ..Default::default()
    };
    let characters = data().character_catalog().unwrap();
    let profile = characters.create(data(), &options, 42).unwrap();
    let kind = data().item_kind("canteen").unwrap();
    for (wave, worn) in [
        (Wave::CURRENT, true),
        (Wave::of_release("0.219.0").unwrap(), false),
    ] {
        let mut w = blank();
        w.set_survivor(profile.survivor(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_wave(wave).unwrap();
        w.equip_profile(&profile).unwrap();
        let canteen = w.instances().find(|it| it.kind == kind).unwrap();
        assert_eq!(canteen.equipped, worn);
    }
    let mut w = current();
    let canteen = w.place_single_by_id(SUPPLIES, "canteen").unwrap();
    let water = data().item_kind("water_clean").unwrap();
    w.place_liquid(canteen, water, 2).unwrap();
    w.apply(Action::Pickup(canteen));
    if !w.instance(canteen).unwrap().equipped {
        put_on(&mut w, canteen);
    }
    let mut w = resume(&w);
    let drunk = w.apply(Action::ConsumeAnyway(canteen));
    assert!(matches!(drunk, Outcome::Consumed(_)), "{drunk:?}");
    assert_eq!(w.contents(canteen).unwrap().charges, 1);
    assert!(w.instance(canteen).unwrap().equipped);
}

/// What: a game of 0.219.0 wears none of them, and its saves open. Why: old
/// saves must replay as they were. How: try a canteen, a bow and a water pack
/// there, and resume.
#[test]
fn an_older_game_wears_no_supplies() {
    let mut w = start(Wave::of_release("0.219.0").unwrap());
    for id in ["canteen", "camelbak", "longbow", "rope_6"] {
        let item = take(&mut w, id);
        assert!(w.armor_instance_stats(item).is_none(), "{id}");
        assert_eq!(w.wear_change(item), Outcome::Blocked, "{id}");
    }
    assert_eq!(w.worn_armor_ids().count(), 0);
    resume(&w);
}

/// What: a worn bow comes into the hands, and a hide bag keeps two-handed
/// weapons out of them. Why: BN wields worn things, and `RESTRICT_HANDS` leaves
/// one hand free. How: change the bow over, then try a pike with the bag on and
/// the bag with the pike in the hands.
#[test]
fn a_hide_bag_takes_one_hand() {
    let mut w = current();
    let bow = take(&mut w, "longbow");
    assert!(matches!(put_on(&mut w, bow), Outcome::Worn(_)));
    let mut armed = w.clone();
    let held = armed.apply(Action::Wield(bow));
    assert!(matches!(held, Outcome::Wielded(_)));
    assert_eq!(armed.worn_armor_ids().count(), 0);

    let mut bagged = w.clone();
    let bag = take(&mut bagged, "hide_bag");
    assert!(matches!(put_on(&mut bagged, bag), Outcome::Worn(_)));
    let second = refused(&mut bagged, "hide_tainted_bag");
    assert_eq!(second, Some(WearDenial::HandsTaken));
    let pike = bagged.place_single_by_id(SUPPLIES, "pike").unwrap();
    bagged.apply(Action::Pickup(pike));
    bagged.apply(Action::Wield(pike));
    assert_ne!(bagged.weapon_instance(), Some(pike));

    let pike = w.place_single_by_id(SUPPLIES, "pike").unwrap();
    w.apply(Action::Pickup(pike));
    if w.weapon_instance() != Some(pike) {
        w.apply(Action::Wield(pike));
    }
    assert_eq!(w.weapon_instance(), Some(pike));
    let bag = refused(&mut w, "hide_bag");
    assert_eq!(bag, Some(WearDenial::HandsTaken));
}

/// What: a gun takes the ammunition belt that the survivor wears. Why: BN
/// searches the worn things for ammunition too. How: reload with nothing but
/// a loaded belt around the body.
#[test]
fn a_worn_belt_reloads_the_gun() {
    let mut w = current();
    w.enable_ranged().unwrap();
    let gun = take(&mut w, "m249");
    let belt = take(&mut w, "belt223");
    let loose = take(&mut w, "223");
    w.reload_selected(belt, loose, None).unwrap();
    assert!(matches!(put_on(&mut w, belt), Outcome::Worn(_)));
    if w.weapon_instance() != Some(gun) {
        w.apply(Action::Wield(gun));
    }
    let offers = w.reload_offers(gun);
    assert!(offers.iter().any(|o| o.source.id == belt), "{offers:?}");
    w.reload_selected(gun, belt, None).unwrap();
    assert!(w.instance(belt).is_none());
    assert_eq!(w.worn_armor_ids().count(), 0);
    w.snapshot().unwrap();
}
