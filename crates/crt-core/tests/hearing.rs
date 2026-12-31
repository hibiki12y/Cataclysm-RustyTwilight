//! The senses of the body: ear damage and protection, weak eyes, warmth sight,
//! goggles, contact lenses and scent. The numbers are those of BN.

use crt_core::{
    Action, Calendar, Catalog, MapSpec, Outcome, Point, Survivor, UseDenial, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

const HERE: Point = Point { x: 0, y: 0 };
const BESIDE: Point = Point { x: 1, y: 0 };
const NOON: u8 = 12;
const NIGHT: u8 = 1;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    })
}

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}

/// The survivor on the west square of `rows`, with every rule that the senses
/// of the body need. `traits` are mutations.
fn on(rows: &[&str], wave: Wave, hour: u8, traits: &[&str]) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows, "fill_ter": "t_dirt", "terrain": {"#": "t_wall"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HERE).unwrap();
    w.seed_combat(7);
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_needs().unwrap();
    w.enable_disease_progression().unwrap();
    w.enable_parasites().unwrap();
    if !traits.is_empty() {
        w.enable_mutations(traits).unwrap();
    }
    let calendar = Calendar::new(0, hour, 14).unwrap();
    w.enable_environment(calendar, 42).unwrap();
    w.enable_senses(calendar).unwrap();
    w
}

fn yard(hour: u8, traits: &[&str]) -> World<'static> {
    on(&["............"], Wave::CURRENT, hour, traits)
}

fn older() -> Wave {
    Wave::of_release("0.209.0").unwrap()
}

fn give(w: &mut World<'_>, id: &str) -> u64 {
    let item = w.place_single_by_id(BESIDE, id).unwrap();
    let outcome = w.apply(Action::Pickup(item));
    assert!(
        matches!(
            outcome,
            Outcome::PickedUp(_) | Outcome::Wielded(_) | Outcome::Worn(_)
        ),
        "{id}: {outcome:?}"
    );
    item
}

fn wear(w: &mut World<'_>, id: &str) -> u64 {
    let item = give(w, id);
    if !w.worn_armor_ids().any(|worn| worn == item) {
        let outcome = w.apply(Action::ToggleInstance(item));
        assert!(matches!(outcome, Outcome::Worn(_)), "{id}: {outcome:?}");
    }
    item
}

/// Seconds of deafness that are left, and its level.
fn deaf(w: &World<'_>) -> Option<(u32, u16)> {
    w.deafness().map(|d| (d.seconds, d.level))
}

fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// Save, load into `fresh` and check that it saves the same again.
fn reload(w: &World<'static>, mut fresh: World<'static>) -> World<'static> {
    let state = saved(w);
    let read = serde_json::from_value(state.clone()).unwrap();
    fresh
        .restore_snapshot(&read, |_| unreachable!("one zone"))
        .unwrap();
    assert_eq!(saved(&fresh), state);
    fresh
}

/// A glock_19 with 9mm is 159 dB in BN, so a shot with bare ears gives 29 s of
/// deafness and each further one adds to it. Level 3 is total deafness, which
/// keeps every sound from the survivor. The state survives a save.
#[test]
fn loud_sounds_deafen_bare_ears_and_add_up() {
    let mut w = yard(NOON, &[]);
    w.emit_sound(HERE, 100).unwrap();
    assert_eq!(deaf(&w), None, "a quiet sound");
    w.emit_sound(HERE, 159).unwrap();
    assert_eq!(deaf(&w), Some((29, 1)));
    w.emit_sound(HERE, 159).unwrap();
    assert_eq!(deaf(&w), Some((58, 1)));
    assert!(!w.is_deaf());
    assert!(w.sound_at(HERE) > 0);
    for _ in 0..6 {
        w.emit_sound(HERE, 159).unwrap();
    }
    assert_eq!(deaf(&w), Some((232, 3)));
    assert!(w.is_deaf());
    assert_eq!(w.sound_at(HERE), 0);
    let mut copy = reload(&w, yard(NOON, &[]));
    assert!(copy.is_deaf());
    // A deaf survivor hears nothing, but BN still harms the ears.
    copy.emit_sound(HERE, 159).unwrap();
    assert_eq!(deaf(&copy), Some((261, 3)));
}

/// Ear plugs take 40 dB off and sharpen the hearing to BN's 1.2649. Switched on
/// earmuffs keep the effect away from even 180 dB, while a
/// survivor who is deaf from birth still takes it.
#[test]
fn ear_protection_takes_the_damage_off() {
    let mut w = yard(NOON, &[]);
    wear(&mut w, "ear_plugs");
    assert_eq!(w.hearing_protection().passive, 40);
    assert!((w.hearing_ability() - 1.264_9).abs() < 1e-3);
    w.emit_sound(HERE, 159).unwrap();
    w.emit_sound(HERE, 160).unwrap();
    assert_eq!(deaf(&w), None);

    let mut w = yard(NOON, &[]);
    w.emit_sound(HERE, 180).unwrap();
    assert_eq!(deaf(&w), Some((50, 1)), "bare ears");

    let mut w = yard(NOON, &[]);
    wear(&mut w, "powered_earmuffs_on");
    assert_eq!(w.hearing_protection().active, 40);
    w.emit_sound(HERE, 180).unwrap();
    assert_eq!(deaf(&w), None);
    assert_eq!(w.hearing_ability(), 1.);

    let mut w = yard(NOON, &["DEAF"]);
    assert!(w.is_deaf());
    w.emit_sound(HERE, 180).unwrap();
    assert_eq!(deaf(&w), Some((50, 1)));
}

/// A shot has the loudness of BN's calc_gun_volume: 159 dB for a glock_19 with
/// 9mm, so it deafens bare ears, and nothing when a suppressor muffles it.
#[test]
fn a_shot_is_as_loud_as_the_gun_and_its_round() {
    let mut carried = Vec::new();
    for muffled in [false, true] {
        let mut w = yard(NOON, &[]);
        w.prepare_gun_mods().unwrap();
        let gun = give(&mut w, "glock_19");
        if !w.instance(gun).unwrap().equipped {
            w.apply(Action::ToggleInstance(gun));
        }
        if muffled {
            let part = give(&mut w, "suppressor");
            let outcome = w.apply(Action::InstallGunMod(part));
            assert!(
                matches!(outcome, Outcome::GunModInstalled(_)),
                "{outcome:?}"
            );
        }
        give(&mut w, "glockmag");
        give(&mut w, "9mm");
        for _ in 0..3 {
            w.apply(Action::Reload);
        }
        assert!(w.wielded_ranged().is_some_and(|gun| gun.rounds > 0));
        assert_eq!(w.apply(Action::Shoot(p(8))), Outcome::Fired);
        carried.push(w.sound_at(p(11)));
        // The time of the shot itself has passed since the dose.
        let left = deaf(&w);
        if muffled {
            assert_eq!(left, None);
        } else {
            assert!(matches!(left, Some((26..=29, 1))), "{left:?}");
        }
    }
    // The monsters listen to the same field, so the muffled shot carries less.
    assert!(carried[1] < carried[0], "{carried:?}");
}

/// Short sight keeps everything past four squares out of view, until glasses or
/// contact lenses correct it.
#[test]
fn short_sight_ends_at_four_squares_without_glasses() {
    let mut w = yard(NOON, &["MYOPIC"]);
    assert!(w.can_see(p(4)) && !w.can_see(p(5)));
    wear(&mut w, "glasses_eye");
    assert!(w.can_see(p(11)));
}

/// Set the seconds of every saved span of the effect `id`.
fn shorten(value: &mut Value, id: &str, seconds: u32) {
    match value {
        Value::Object(map) => {
            if map.get("id").and_then(Value::as_str) == Some(id) && map.contains_key("seconds") {
                map.insert("seconds".into(), seconds.into());
            }
            map.values_mut().for_each(|v| shorten(v, id, seconds));
        }
        Value::Array(list) => list.iter_mut().for_each(|v| shorten(v, id, seconds)),
        _ => {}
    }
}

/// Lenses correct the eyes for six to eight days and then wear off. A survivor
/// with good eyes is refused. The effect and its end survive a save.
#[test]
fn contact_lenses_correct_the_eyes_for_about_a_week() {
    let offered = |w: &World<'_>, item| {
        let found = w.item_uses().into_iter().find(|u| u.item == item);
        found.map(|u| (u.slot, u.denial))
    };
    let mut w = yard(NOON, &[]);
    let lenses = give(&mut w, "contacts");
    assert_eq!(offered(&w, lenses).unwrap().1, Some(UseDenial::VisionFine));

    let mut w = yard(NOON, &["MYOPIC"]);
    let lenses = give(&mut w, "contacts");
    let (slot, denial) = offered(&w, lenses).unwrap();
    assert_eq!(denial, None);
    w.use_item(lenses, slot).unwrap();
    assert!(w.can_see(p(11)));
    let left = w.native_modifiers().find(|e| e.id == "contacts").unwrap();
    let days = left.remaining_moves / 100 / 86_400;
    assert!((5..=8).contains(&days), "{days}");
    let w = reload(&w, yard(NOON, &["MYOPIC"]));
    // The survivor cannot live a week without water, so cut the time that is
    // left in the save to a minute.
    let mut state = saved(&w);
    shorten(&mut state, "contacts", 60);
    let mut w = yard(NOON, &["MYOPIC"]);
    w.restore_snapshot(&serde_json::from_value(state).unwrap(), |_| {
        unreachable!("one zone")
    })
    .unwrap();
    assert!(!w.nearsighted());
    w.advance_time(60 * 100).unwrap();
    assert!(!w.native_modifiers().any(|e| e.id == "contacts"));
    assert!(w.nearsighted());
}

/// Far sight keeps a survivor from books until reading glasses are on.
#[test]
fn far_sight_needs_reading_glasses() {
    let mut w = yard(NOON, &["HYPEROPIC"]);
    assert!(w.farsighted() && w.cannot_read_small());
    wear(&mut w, "glasses_reading");
    assert!(!w.farsighted() && !w.cannot_read_small());
}

/// Warm creatures show in the dark to infrared eyes: a zombie, not a security
/// robot. Goggles give it only while they run. The creatures stand beyond the
/// squares that the night vision of the implant shows without their warmth.
#[test]
fn infrared_shows_warm_creatures_in_the_dark() {
    let dark = |traits: &[&str]| {
        let mut w = on(&[".".repeat(26).as_str()], Wave::CURRENT, NIGHT, traits);
        w.spawn_monster(p(25), "mon_zombie").unwrap();
        w.spawn_monster(p(24), "mon_secubot").unwrap();
        w
    };
    let mut w = dark(&[]);
    assert!(!w.can_see(p(25)));
    assert!(w.warmth().is_empty());
    wear(&mut w, "goggles_ir");
    assert!(w.warmth().is_empty(), "switched off");

    let w = dark(&["INFRARED"]);
    assert_eq!(w.warmth(), [p(25)]);

    let mut w = dark(&[]);
    wear(&mut w, "goggles_ir_on");
    assert_eq!(w.warmth(), [p(25)]);

    let mut w = dark(&[]);
    w.enable_bionics(&["bio_power_storage", "bio_night_vision"], 100_000)
        .unwrap();
    assert!(w.warmth().is_empty());
    w.set_bionic("bio_night_vision", true).unwrap();
    assert_eq!(w.warmth(), [p(25)]);
}

/// Switched on night vision goggles give BN's ten squares in the dark.
#[test]
fn night_vision_goggles_extend_sight_in_the_dark() {
    let mut w = yard(NIGHT, &[]);
    assert!(!w.can_see(p(9)));
    wear(&mut w, "goggles_nv_on");
    assert!(w.can_see(p(9)));
}

/// The strength of the scent follows BN's mutations: the human 500 is CRT's
/// 160, flowers mask 200 of it and a smelly body reaches the cap.
#[test]
fn traits_change_how_strong_the_survivor_smells() {
    for (traits, strength, ugly) in [
        (&[][..], 160, false),
        (&["FLOWERS"][..], 96, false),
        (&["SMELLY"][..], 255, false),
        (&["UGLY"][..], 160, true),
    ] {
        let w = yard(NOON, traits);
        assert_eq!(w.scent_at(HERE), strength, "{traits:?}");
        assert_eq!(w.ugliness() > 0, ugly, "{traits:?}");
        let copy = reload(&w, yard(NOON, traits));
        assert_eq!(copy.scent_at(HERE), strength, "{traits:?}");
    }
    let w = on(&["............"], older(), NOON, &["FLOWERS"]);
    assert_eq!(w.scent_at(HERE), 160);
}

/// A mi-go follows a human scent around a wall and ignores the fetid scent of
/// the feral profession.
#[test]
fn a_monster_follows_only_the_scents_that_it_tracks() {
    for (traits, follows) in [(&[][..], true), (&["PROF_FERAL"][..], false)] {
        let mut w = on(&["...", "##.", "..."], Wave::CURRENT, NIGHT, traits);
        let start = Point { x: 0, y: 2 };
        w.spawn_monster(start, "mon_mi_go").unwrap();
        for _ in 0..3 {
            w.apply(Action::Wait);
        }
        assert_eq!(w.monsters()[0].position != start, follows, "{traits:?}");
    }
}

/// A campaign of a release keeps its rules: no ear damage, weak eyes see as
/// far as others, and ear plugs are no gear.
#[test]
fn an_older_campaign_keeps_its_senses() {
    let mut w = on(&["............"], older(), NOON, &["MYOPIC"]);
    assert!(w.can_see(p(11)));
    w.emit_sound(HERE, 180).unwrap();
    assert_eq!(deaf(&w), None);
    let item = give(&mut w, "ear_plugs");
    assert!(!matches!(
        w.apply(Action::ToggleInstance(item)),
        Outcome::Worn(_)
    ));
}

/// A far-sighted survivor cannot study a book. The refusal says why, costs no
/// time and ends with reading glasses on.
#[test]
fn far_sight_refuses_the_study_of_a_manual() {
    let mut w = yard(NOON, &["HYPEROPIC"]);
    w.enable_martial_arts(0, &[]).unwrap();
    let book = give(&mut w, "manual_karate");
    let start = w.elapsed_moves();
    let refusal = w.study_martial_manual(book).unwrap_err().to_string();
    assert_eq!(refusal, "your eyes won't focus without reading glasses");
    assert_eq!(w.elapsed_moves(), start);
    wear(&mut w, "glasses_reading");
    w.study_martial_manual(book).unwrap();
}

/// Contact lenses are a new use: an earlier campaign does not offer them, so no
/// effect can start there.
#[test]
fn an_older_campaign_does_not_offer_contact_lenses() {
    let mut w = on(&["............"], older(), NOON, &["MYOPIC"]);
    let lenses = give(&mut w, "contacts");
    assert!(w.item_uses().iter().all(|u| u.item != lenses));
}

/// Goggles are switched on from the use menu and burn their cell. When it is
/// empty they switch off by themselves, and the dark comes back.
#[test]
fn night_vision_ends_with_the_battery() {
    let mut w = yard(NIGHT, &[]);
    let cell = w.place_single_by_id(BESIDE, "light_battery_cell").unwrap();
    w.set_initial_charge(cell, 2).unwrap();
    assert!(matches!(
        w.apply(Action::Pickup(cell)),
        Outcome::PickedUp(_)
    ));
    let goggles = wear(&mut w, "goggles_nv");
    w.apply(Action::Reload);
    let name = |w: &World<'_>| w.item_id(w.instance(goggles).unwrap().kind).to_owned();
    assert!(!w.can_see(p(9)));
    let offered = w.item_uses().into_iter().find(|u| u.item == goggles);
    let offered = offered.expect("a use of the goggles");
    assert_eq!(offered.denial, None);
    w.use_item(goggles, offered.slot).unwrap();
    assert_eq!(name(&w), "goggles_nv_on");
    assert!(w.can_see(p(9)));
    w.advance_time(2 * 60 * 60 * 100).unwrap();
    assert_eq!(name(&w), "goggles_nv");
    assert!(!w.can_see(p(9)));
}

/// Sounds from 120 to 129 dB never create a lingering 1-second `deaf` span on
/// healthy ears, while already-deaf ears still shorten and can suffer eardrum
/// ache pain (BN `sounds.cpp:2730-2740`).
#[test]
fn sub_130_db_never_starts_deaf_and_still_aches_deaf_ears() {
    let calendar = Calendar::new(0, NOON, 14).unwrap();
    let world = |seed| {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": ["............"], "fill_ter": "t_dirt", "terrain": {"#": "t_wall"}
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), HERE).unwrap();
        w.seed_combat(7);
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.enable_needs().unwrap();
        w.enable_disease_progression().unwrap();
        w.enable_parasites().unwrap();
        w.enable_environment(calendar, seed).unwrap();
        w.enable_senses(calendar).unwrap();
        w
    };
    for seed in 0..200 {
        for volume in [120, 127, 129] {
            let mut w = world(seed);
            w.emit_sound(HERE, volume).unwrap();
            assert!(!w.native_modifiers().any(|e| e.id == "deaf"));
            assert_eq!(deaf(&w), None);
        }
    }
    let mut shortened = false;
    let mut ached = false;
    for seed in 0..200 {
        let mut w = world(seed);
        w.deafen(250).unwrap();
        assert!(w.is_deaf());
        let before_pain = w.injuries().unwrap().pain();
        let before_left = deaf(&w).unwrap().0;
        w.emit_sound(HERE, 127).unwrap();
        if deaf(&w).unwrap().0 < before_left {
            shortened = true;
            if w.injuries().unwrap().pain() > before_pain {
                ached = true;
            }
        }
    }
    assert!(shortened, "expected 127 dB to shorten deafness");
    assert!(ached, "expected 127 dB to ache already-deaf ears");
}

/// A real flashbang's 180 dB noise flows through the same ear damage and
/// immunity rules: 50 s bare, 10 s with ear plugs, none with PARTIAL_DEAF
/// gear. (`bio_ears` immunity is wired in `conditions.rs` `wards_off("deaf")`
/// and waits on `sm-bionic-senses` to list `bio_ears` as supported.)
#[test]
fn a_flashbang_deafens_through_the_same_ear_rules() {
    use crt_core::BombSource;
    let mut w = yard(NOON, &[]);
    assert!(w.release_bomb("flashbang_act", HERE, BombSource::Survivor));
    assert_eq!(deaf(&w), Some((50, 1)), "bare ears");

    let mut w = yard(NOON, &[]);
    wear(&mut w, "ear_plugs");
    assert!(w.release_bomb("flashbang_act", HERE, BombSource::Survivor));
    assert_eq!(deaf(&w), Some((10, 1)), "ear plugs");

    let mut w = yard(NOON, &[]);
    wear(&mut w, "powered_earmuffs_on");
    assert!(w.release_bomb("flashbang_act", HERE, BombSource::Survivor));
    assert_eq!(deaf(&w), None, "PARTIAL_DEAF gear");
}
