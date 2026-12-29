//! Toys, bells, clothes that unpack, the solar backpack and packages: the
//! small uses of BN `iuse.cpp`.
use std::{path::Path, sync::OnceLock};

use crt_core::{
    character::CharacterProfile, Action, Calendar, Catalog, DoseNote, MapSpec, Outcome, Point,
    Survivor, UseDenial, UseNote, UseReport, Wave, World,
};
use serde_json::json;

const HERE: Point = Point { x: 2, y: 2 };
const BESIDE: Point = Point { x: 3, y: 2 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut data =
            Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap();
        data.enable_implant_rules();
        data
    })
}

fn world(bionics: &[&str]) -> World<'static> {
    on_ground("t_floor", bionics)
}

/// A room whose middle square is `ground`.
fn on_ground(ground: &str, bionics: &[&str]) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [".....", ".....", "..~..", ".....", "....."],
        "fill_ter": "t_floor",
        "terrain": { "~": ground }
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HERE).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.seed_combat(5);
    let survivor = Survivor::new(data());
    w.set_survivor(survivor).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_training(&CharacterProfile::valley(survivor, 0))
        .unwrap();
    w.enable_combat().unwrap();
    w.enable_disease_progression().unwrap();
    w.enable_parasites().unwrap();
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 5)
        .unwrap();
    if !bionics.is_empty() {
        w.enable_surgery(bionics, 0, 8).unwrap();
    }
    w
}

fn give(w: &mut World<'static>, id: &str) -> u64 {
    let item = w.place_single_by_id(BESIDE, id).unwrap();
    let picked = w.apply(Action::Pickup(item));
    assert!(matches!(picked, Outcome::PickedUp(_)), "{id}: {picked:?}");
    item
}

fn wear(w: &mut World<'static>, id: u64) {
    let kind = w.instance(id).unwrap().kind;
    assert_eq!(w.apply(Action::ToggleInstance(id)), Outcome::Worn(kind));
}

fn act(w: &mut World<'static>, id: u64, action: &str) -> anyhow::Result<UseReport> {
    let row = w.item_uses().into_iter().find(|u| u.item == id);
    let row = row.filter(|u| u.action.action == action).unwrap();
    w.use_item(id, row.slot)
}

fn denial(w: &World<'_>, id: u64) -> Option<UseDenial> {
    let row = w.item_uses().into_iter().find(|u| u.item == id);
    row.unwrap().denial
}

fn note(w: &World<'_>) -> UseNote {
    match w.dose_notes().last() {
        Some(&DoseNote::Use(note)) => note,
        other => panic!("{other:?}"),
    }
}

/// A coin, a magic 8-ball and a die answer by chance and cost no time. Roll
/// them often: all results must appear, the die must keep the sides of its
/// first roll as in `iuse::rpgdie`, also after loading.
#[test]
fn toys_answer_by_chance() {
    let mut w = world(&[]);
    let coin = give(&mut w, "coin_quarter");
    let ball = give(&mut w, "magic_8_ball");
    let start = w.elapsed_moves();
    let mut faces = [0; 2];
    let mut answers = [0; 20];
    for _ in 0..400 {
        act(&mut w, coin, "COIN_FLIP").unwrap();
        let UseNote::Coin { heads, .. } = note(&w) else {
            panic!()
        };
        faces[usize::from(heads)] += 1;
        act(&mut w, ball, "MAGIC_8_BALL").unwrap();
        let UseNote::Answer { answer, .. } = note(&w) else {
            panic!()
        };
        answers[usize::from(answer)] += 1;
    }
    assert!(faces.iter().all(|&n| n > 120), "{faces:?}");
    assert!(answers.iter().all(|&n| n > 3), "{answers:?}");

    let die = give(&mut w, "RPG_die");
    let clock = w.elapsed_moves();
    let roll = |w: &mut World<'static>| {
        act(w, die, "RPGDIE").unwrap();
        let UseNote::Die { sides, roll, .. } = note(w) else {
            panic!()
        };
        assert!((1..=sides).contains(&roll));
        sides
    };
    let sides = roll(&mut w);
    assert!([4, 6, 8, 10, 12, 20, 50].contains(&sides));
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let mut loaded = world(&[]);
    let saved = serde_json::from_value(saved).unwrap();
    loaded.restore_snapshot(&saved, |_| unreachable!()).unwrap();
    for _ in 0..30 {
        assert_eq!(roll(&mut w), sides);
        assert_eq!(roll(&mut loaded), sides);
    }
    assert_eq!(w.elapsed_moves(), clock);
    assert!(clock > start);
}

/// A blanket and a poncho unpack in 10 s and pack again in 10 s. BN refuses
/// to pack one that is worn, so put it on in between.
#[test]
fn emergency_clothes_unpack_and_pack() {
    for id in ["emer_blanket", "folding_poncho"] {
        let mut w = world(&[]);
        let item = give(&mut w, id);
        let kind = w.instance(item).unwrap().kind;
        let start = w.elapsed_moves();
        act(&mut w, item, "UNPACK_ITEM").unwrap();
        assert_eq!(w.elapsed_moves() - start, 1000);
        assert_eq!(note(&w), UseNote::Unpacked(kind));
        let open = w.instance(item).unwrap().kind;
        assert_eq!(w.item_id(open), format!("{id}_on"));
        let mut worn = w.clone();
        wear(&mut worn, item);
        assert_eq!(denial(&worn, item), Some(UseDenial::StillWorn));
        assert!(act(&mut worn, item, "PACK_ITEM").is_err());
        act(&mut w, item, "PACK_ITEM").unwrap();
        assert_eq!(note(&w), UseNote::Packed(open));
        assert_eq!(w.instance(item).unwrap().kind, kind);
    }
}

/// The solar backpack unfolds only for a survivor with the cable system who
/// wears it, and only one at a time. It folds without that.
#[test]
fn a_solar_backpack_needs_the_cable_system() {
    let mut w = world(&[]);
    let pack = give(&mut w, "solarpack");
    assert_eq!(denial(&w, pack), Some(UseDenial::NoCableSystem));

    let mut w = world(&["bio_cable"]);
    let pack = give(&mut w, "solarpack");
    assert_eq!(denial(&w, pack), Some(UseDenial::NotWorn));
    wear(&mut w, pack);
    act(&mut w, pack, "SOLARPACK").unwrap();
    // The system is off, which BN mentions first.
    let notes = [UseNote::CableIsOff, UseNote::SolarUnfolded].map(DoseNote::Use);
    assert_eq!(w.dose_notes(), notes);
    let kind = w.instance(pack).unwrap().kind;
    assert_eq!(w.item_id(kind), "solarpack_on");
    act(&mut w, pack, "SOLARPACK_OFF").unwrap();
    assert_eq!(note(&w), UseNote::SolarUnplugged);
    let kind = w.instance(pack).unwrap().kind;
    assert_eq!(w.item_id(kind), "solarpack");
}

/// A doll says one of the lines that `speech.jsonc` has for it and spends a
/// charge. A cow bell rings, and the music cheers a little.
#[test]
fn dolls_talk_and_bells_ring() {
    let mut w = world(&[]);
    let cell = w.place_single_by_id(BESIDE, "light_battery_cell").unwrap();
    w.set_initial_charge(cell, 1).unwrap();
    let doll = give(&mut w, "creepy_doll");
    assert_eq!(denial(&w, doll), Some(UseDenial::Empty));
    assert!(matches!(
        w.apply(Action::Pickup(cell)),
        Outcome::PickedUp(_)
    ));
    act(&mut w, doll, "DOLLCHAT").unwrap();
    assert!(!w.speech_line(note(&w)).unwrap().is_empty());
    assert_eq!(denial(&w, doll), Some(UseDenial::Empty));

    let bell = give(&mut w, "cow_bell");
    let before = w.training().unwrap().effective_morale();
    for _ in 0..40 {
        act(&mut w, bell, "BELL").unwrap();
        assert_eq!(note(&w), UseNote::Bell { cow: true });
    }
    assert!(w.training().unwrap().effective_morale() > before);
}

/// The hologram of a cloak draws attention away, as in
/// `iuse::directional_hologram`: it needs a worn cloak and 25 charges, walks
/// off in the chosen direction and is gone after a minute. Cast it to the
/// east, load in between, and wait.
#[test]
fn a_hologram_walks_away_for_a_minute() {
    let mut w = world(&[]);
    let cloak = give(&mut w, "holo_cloak");
    assert_eq!(denial(&w, cloak), Some(UseDenial::NotWorn));
    wear(&mut w, cloak);
    assert_eq!(denial(&w, cloak), None);
    let slot = w.item_uses().iter().find(|u| u.item == cloak).unwrap().slot;
    let before = w.tool_charges(cloak).unwrap();
    assert!(w.cast_hologram(cloak, slot, BESIDE).unwrap());
    assert_eq!(w.tool_charges(cloak), Some(before - 25));
    let place = |w: &World<'_>| {
        let mut images = w
            .monsters()
            .iter()
            .filter(|m| m.kind.id() == "mon_hologram");
        images.next().map(|m| m.position)
    };
    let first = place(&w).unwrap();
    assert!(first.x > HERE.x, "{first:?}");

    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let saved = serde_json::from_value(saved).unwrap();
    let mut w = world(&[]);
    w.restore_snapshot(&saved, |_| unreachable!()).unwrap();
    assert_eq!(place(&w), Some(first));
    for _ in 0..61 {
        w.apply(Action::Wait);
    }
    assert_eq!(place(&w), None);
}

/// Fetid goop covers the own smell for an hour and sickens, as
/// `change_scent_iuse` does. It is not used up. Water takes it off again.
#[test]
fn fetid_goop_masks_the_scent() {
    let mut w = world(&[]);
    w.enable_senses(Calendar::new(0, 12, 14).unwrap()).unwrap();
    let goop = give(&mut w, "fetid_goop");
    let start = w.elapsed_moves();
    act(&mut w, goop, "change_scent").unwrap();
    assert!(w.elapsed_moves() >= start + 200);
    assert!(matches!(note(&w), UseNote::MaskedScent(_)));
    assert!(w.instance(goop).is_some());
    let masked = |w: &World<'_>| w.native_modifier_active("masked_scent");
    assert!(masked(&w) && w.native_modifier_active("fetid_goop"));

    let mut w = on_ground("t_water_dp", &[]);
    w.enable_thermoregulation().unwrap();
    w.enable_senses(Calendar::new(0, 12, 14).unwrap()).unwrap();
    let goop = give(&mut w, "fetid_goop");
    act(&mut w, goop, "change_scent").unwrap();
    for _ in 0..60 {
        w.apply(Action::Wait);
    }
    assert!(!masked(&w) && w.native_modifier_active("fetid_goop"));
}

/// A flammable arrow becomes one flaming arrow, which a bow then shoots. Why:
/// the crafted arrow had no use at all. How: light it without a fire, then
/// with a lighter, whose charge is spent, and with the last arrow of a pair.
#[test]
fn a_flammable_arrow_needs_a_flame() {
    let mut w = world(&[]);
    let arrow = give(&mut w, "flamable_arrow");
    assert_eq!(denial(&w, arrow), Some(UseDenial::NoFire));
    assert!(act(&mut w, arrow, "ARROW_FLAMABLE").is_err());
    // Only a world that has not begun takes a charge for the lighter.
    let mut w = world(&[]);
    let lighter = w.place_single_by_id(BESIDE, "lighter").unwrap();
    w.set_initial_charge(lighter, 5).unwrap();
    w.apply(Action::Pickup(lighter));
    let arrow = give(&mut w, "flamable_arrow");
    let rounds = |w: &World<'_>| -> u32 {
        let lit = data().item_kind("arrow_flamming").unwrap();
        // Without a pocket it lies at the feet.
        w.instances()
            .filter(|it| it.kind == lit)
            .map(|it| u32::from(it.count))
            .sum()
    };
    let start = w.elapsed_moves();
    act(&mut w, arrow, "ARROW_FLAMABLE").unwrap();
    assert_eq!(w.elapsed_moves() - start, 100);
    assert_eq!(note(&w), UseNote::ArrowLit);
    assert_eq!(w.tool_charges(lighter), Some(4));
    assert_eq!((w.instance(arrow), rounds(&w)), (None, 1));
    let second = give(&mut w, "flamable_arrow");
    act(&mut w, second, "ARROW_FLAMABLE").unwrap();
    assert_eq!(rounds(&w), 2);
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let mut loaded = world(&[]);
    let saved = serde_json::from_value(saved).unwrap();
    loaded.restore_snapshot(&saved, |_| unreachable!()).unwrap();
    assert_eq!(rounds(&loaded), 2);
}
