//! Test the optional spell catalog and ordinary physical items together.
//! Menus are always opened by replay keys and rendered at both supported sizes.

use super::*;
use crate::controls::{PowersMenu, PowersPage, PowersReport};
use crt_core::Action;

fn laboratory(items: &[&str], spells: &[(&str, u8)]) -> Mission<'static> {
    with_rules(items, spells, false)
}

fn with_rules(items: &[&str], spells: &[(&str, u8)], progression: bool) -> Mission<'static> {
    power_lab(items, spells, progression, false)
}

fn power_lab(
    items: &[&str],
    spells: &[(&str, u8)],
    progression: bool,
    extended: bool,
) -> Mission<'static> {
    lab(None, items, spells, progression, extended)
}

fn lab(
    wave: Option<crt_core::Wave>,
    items: &[&str],
    spells: &[(&str, u8)],
    progression: bool,
    extended: bool,
) -> Mission<'static> {
    let mut game = campaign(None).mission;
    static EXTENDED: OnceLock<Catalog> = OnceLock::new();
    static DATA: OnceLock<Catalog> = OnceLock::new();
    static ADVANCED: OnceLock<Catalog> = OnceLock::new();
    let source = if extended {
        &EXTENDED
    } else if progression {
        &ADVANCED
    } else {
        &DATA
    };
    let data = source.get_or_init(|| {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut data = Catalog::load(&root.join("json")).unwrap();
        data.load_spells(&root.join("mods/MagicalNights/Spells"))
            .unwrap();
        if extended {
            data.enable_spell_effects(&root.join("mods/MagicalNights"))
                .unwrap();
        } else if progression {
            data.enable_spell_progression(&root.join("mods/MagicalNights"))
                .unwrap();
        }
        let count = data
            .load_spellbooks(&root.join("mods/MagicalNights/items/spellbooks.json"))
            .unwrap();
        assert!(count > 0);
        assert!(data.item_kind("DEBUG_spellbook").is_none());
        data
    });
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows":vec![".".repeat(24);24],"fill_ter":"t_floor"
    }))
    .unwrap();
    let mut world = World::new(spec.build(data).unwrap(), Point { x: 10, y: 10 }).unwrap();
    if let Some(wave) = wave {
        world.enable_wave(wave).unwrap();
    }
    world.set_survivor(Survivor::new(data)).unwrap();
    world.seed_combat(42);
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world.enable_needs().unwrap();
    world.enable_monster_tactics().unwrap();
    world.enable_lifecycle(42).unwrap();
    world.enable_martial_arts(0, &[]).unwrap();
    world.enable_mutations(&[]).unwrap();
    world
        .enable_bionics(&["bio_power_storage", "bio_batteries"], 1000)
        .unwrap();
    world
        .enable_magic(if extended { 20 } else { 10 }, spells)
        .unwrap();
    for &name in items {
        world
            .give_starting_item(data.item_kind(name).unwrap())
            .unwrap();
    }
    game.world = world;
    game
}

fn state(w: &World) -> serde_json::Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn replayed(initial: Mission<'static>, s: &Session) {
    let mut same = Session::new(initial);
    same.replay(s.commands()).unwrap();
    assert_eq!(state(&same.mission.world), state(&s.mission.world));
}

/// An empty inventory and passive implants must be inspectable without
/// spending time. Malformed selections cannot pass the menu validator.
#[test]
fn every_page_fits_and_rejects_invalid_rows() {
    let mut s = Session::new(laboratory(&[], &[]));
    s.key('0').unwrap();
    let before = state(&s.mission.world);
    for _ in 0..7 {
        screens(&s, |lang, screen| {
            assert!(screen.contains(lang.text("능력 /", "POWERS /")), "{screen}")
        });
        assert!(s.powers.valid(&s.mission, s.mode));
        assert!(s.key('.').is_err());
        screens(&s, |lang, screen| {
            assert!(
                screen.contains(lang.text("사용할 수 없습니다.", "Action unavailable.")),
                "{screen}"
            )
        });
        s.key(']').unwrap();
    }
    assert_eq!(s.powers.page, PowersPage::Mutations);
    let bad = serde_json::from_str::<PowersMenu>(r#"{"page":"books","target":4}"#).unwrap();
    assert!(!bad.valid(&s.mission, s.mode));
    s.key('0').unwrap();
    assert_eq!(s.mode, Mode::Move);
    assert_eq!(s.commands(), "");
    assert_eq!(state(&s.mission.world), before);
}

/// A dose is drawn from a real glass flask. After purification both empty
/// vessels remain carried and the acquired mutation disappears on replay.
#[test]
fn physical_doses_preserve_empty_flasks() {
    let mut initial = laboratory(&[], &[]);
    let w = &mut initial.world;
    let mut vessels = Vec::new();
    for dose in ["mutagen_beast", "purifier"] {
        let id = w
            .place_single_by_id(w.player().neighbor(Direction::East).unwrap(), "flask_glass")
            .unwrap();
        let kind = w.map().catalog().item_kind(dose).unwrap();
        w.place_liquid(id, kind, 1).unwrap();
        assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
        vessels.push(id);
    }
    let mut s = Session::new(initial.clone());
    s.replay("0d").unwrap();
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("유발제", "Mutagen")) && screen.contains("beast mutagen"),
            "{screen}"
        )
    });
    s.key('.').unwrap();
    assert!(s
        .mission
        .world
        .mutations()
        .any(|m| m.category.contains("BEAST")));
    s.replay("0d.").unwrap();
    assert_eq!(s.mission.world.mutations().count(), 0);
    for id in vessels {
        assert!(s.mission.world.instance(id).is_some());
        assert!(s.mission.world.contents(id).is_none());
    }
    replayed(initial, &s);
}

/// What: the character sheet (`@`) trait count, trait list, and shared
/// `survivor_trait_ids` helper reflect acquired and purified mutations (#531).
/// Why: `character.rs` and `snapshot.rs` previously read only `profile.traits`,
/// hiding mutations gained during play and keeping purified ones listed.
/// How: drink `mutagen_beast`, open `@` and the Traits page, assert the
/// acquired mutation appears in both EN and KO, then drink `purifier` and
/// assert it disappears.
#[test]
fn character_sheet_tracks_acquired_and_purified_mutations() {
    let mut initial = laboratory(&[], &[]);
    let profile = initial.character().expect("profile").clone();
    let w = &mut initial.world;
    w.enable_training(&profile).unwrap();
    for dose in ["mutagen_beast", "purifier"] {
        let id = w
            .place_single_by_id(w.player().neighbor(Direction::East).unwrap(), "flask_glass")
            .unwrap();
        let kind = w.map().catalog().item_kind(dose).unwrap();
        w.place_liquid(id, kind, 1).unwrap();
        assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
    }
    let mut s = Session::new(initial);
    s.replay("0d.").unwrap();
    let acquired = s
        .mission
        .world
        .mutations()
        .next()
        .expect("acquired mutation")
        .id
        .clone();
    let profile = s.mission.character().expect("profile");
    assert!(!profile.traits.contains(&acquired));
    assert!(
        crate::view::character::survivor_trait_ids(&s.mission.world, profile)
            .contains(&acquired.as_str())
    );

    s.key('%').unwrap();
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(&format!("{} 1", lang.text("특성", "Traits"))),
            "{screen}"
        );
    });
    s.key('[').unwrap();
    let data = s.mission.world.map().catalog();
    screens(&s, |lang, screen| {
        let name = lang.mutation_name(data, &acquired);
        assert!(screen.contains(name), "{name:?} missing in {screen}");
    });
    s.key('%').unwrap();

    s.replay("0d.").unwrap();
    assert_eq!(s.mission.world.mutations().count(), 0);
    let profile = s.mission.character().expect("profile");
    assert!(crate::view::character::survivor_trait_ids(&s.mission.world, profile).is_empty());
    s.key('%').unwrap();
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(&format!("{} 0", lang.text("특성", "Traits"))),
            "{screen}"
        );
    });
}

/// A physical install consumes only that CBM, a typed transfer drains
/// exactly four cell charges, and the installed lamp becomes switchable.
#[test]
fn install_fuel_and_switch_a_real_cbm() {
    let mut initial = laboratory(&["bio_flashlight", "light_battery_cell"], &[]);
    let w = &mut initial.world;
    let id = w
        .instances()
        .find(|it| w.battery(it.id).is_some())
        .unwrap()
        .id;
    if w.battery(id).unwrap().charges < 4 {
        w.set_charger(w.player()).unwrap();
        assert!(matches!(
            w.apply(Action::Charge { id, amount: 10 }),
            Outcome::Charged(_)
        ));
    }
    let before = w.battery(id).unwrap().charges;
    let mut s = Session::new(initial.clone());
    s.replay("0i").unwrap();
    screens(&s, |lang, screen| {
        assert!(
            screen.contains("Cranial Flashlight")
                && screen.contains(lang.text("설치 시간", "Install time")),
            "{screen}"
        )
    });
    s.key('.').unwrap();
    assert!(s.mission.world.has_bionic("bio_flashlight"));
    assert!(!s
        .mission
        .world
        .instances()
        .any(|it| s.mission.world.item_id(it.kind) == "bio_flashlight"));
    s.replay("0f*41\u{8}").unwrap();
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("* 수량 4", "* amount 4")),
            "{screen}"
        )
    });
    s.key('.').unwrap();
    assert_eq!(s.mission.world.battery(id).unwrap().charges, before - 4);
    assert_eq!(s.mission.world.bionic_power_j(), 5000);
    let row = s
        .mission
        .world
        .installed_bionics()
        .position(|(b, _)| b.id == "bio_flashlight")
        .unwrap()
        + 1;
    s.replay(&format!("0b{row}.")).unwrap();
    assert!(s.mission.world.bionic_active("bio_flashlight"));
    replayed(initial, &s);
}

/// The real introductory spellbook teaches only a supported, unknown
/// spell. A saved acquisition is valid only for the matching book.
#[test]
fn study_from_a_real_book_and_restore() {
    let initial = laboratory(&["wizard_beginner"], &[]);
    let mut s = Session::new(initial.clone());
    s.replay("0m").unwrap();
    screens(&s, |lang, screen| {
        assert!(
            screen.contains("Magic Missile")
                && screen.contains(lang.text("주문 교재", "Spellbooks")),
            "{screen}"
        );
        assert!(!screen.contains("phase_door"));
    });
    s.key('.').unwrap();
    let w = &s.mission.world;
    assert_eq!(w.elapsed_moves(), 60_000);
    assert!(w
        .known_spells()
        .any(|(spell, level)| spell.id == "magic_missile" && level == 0));
    assert!(PowersMenu::lessons(w).is_empty());
    let mut restored = initial.world.clone();
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(state(&restored), state(w));
    let mut forged = state(w);
    forged["magic"]["studied"]["magic_missile"] = "manual_boxing".into();
    let mut fresh = initial.world.clone();
    assert!(fresh
        .restore_snapshot(&serde_json::from_value(forged).unwrap(), |_| unreachable!())
        .is_err());
    replayed(initial, &s);
}

/// Self targeting an attack is rejected for free. Choosing a visible
/// zombie must use the same mana cost and target as the combat preview.
#[test]
fn cast_preview_and_target_survive_replay() {
    let mut initial = laboratory(&[], &[("magic_missile", 2)]);
    let p = Point { x: 14, y: 10 };
    initial.world.spawn_monster(p, "mon_zombie").unwrap();
    let expected = initial.world.preview_spell("magic_missile", p).unwrap();
    let mut s = Session::new(initial.clone());
    s.replay("0s").unwrap();
    assert!(s.key('.').is_err());
    assert_eq!(s.mission.world.elapsed_moves(), 0);
    s.key(';').unwrap();
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("대상 2/2", "Target 2/2"))
                && screen.contains("Magic Missile"),
            "{screen}"
        );
        assert!(
            screen.contains(&format!("{} {}", lang.text("마나", "Mana"), expected.cost)),
            "{screen}"
        );
    });
    s.key('.').unwrap();
    assert_eq!(s.mission.world.elapsed_moves(), u64::from(expected.moves));
    assert_eq!(s.mission.world.mana(), initial.world.mana() - expected.cost);
    assert_eq!(
        s.mission
            .campaign
            .as_ref()
            .unwrap()
            .powers_report
            .as_ref()
            .unwrap()
            .hits,
        1
    );
    replayed(initial, &s);
}

fn check_mana_sidebar(game: &Session<'_>, expected: Option<(u32, u32)>) {
    for lang in [Language::En, Language::Ko] {
        let snapshot = crate::view::snapshot::Snapshot::for_web(game, Default::default(), lang);
        assert_eq!(snapshot.hud.mana.map(|m| (m.value, m.max)), expected);
    }
    screens(game, |lang, screen| {
        let label = lang.text("마나", "Mana");
        if let Some((value, max)) = expected {
            assert!(
                screen.contains(&format!("{label} {value}/{max}")),
                "{screen}"
            );
        } else {
            assert!(!screen.contains(label), "{screen}");
        }
    });
}

/// The mod can request mana before the first lesson. Compare a CLI data
/// pack with a magic-enabled start so the readout never grants a pool.
#[test]
fn always_show_mana_uses_the_actual_reserve_even_without_spells() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods");
    let plan = crt_core::mods::ModIndex::discover(&root)
        .unwrap()
        .resolve_existing(&["MagicalNights"])
        .unwrap();
    let (data, maps) = plan.load_with_start_maps().unwrap();
    for enabled in [false, true] {
        let start = Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(Survivor::new(&data)),
            powers: crate::mission::PowerOptions {
                mod_magic: enabled,
                ..Default::default()
            },
            ..Default::default()
        };
        let game = Session::new(start.build(&data, Some(&maps)).unwrap());
        let world = &game.mission.world;
        assert!(world.known_spells().next().is_none());
        let before = state(world);
        let mana = if enabled { 1000 } else { 0 };
        check_mana_sidebar(&game, Some((mana, mana)));
        assert_eq!(world.magic_enabled(), enabled);
        assert_eq!(state(world), before);
    }
}

/// Without an override, BN shows a spent pool or a known mana spell.
/// Compare an empty book, a stamina spell, a mana spell and a partial save.
#[test]
fn mana_sidebar_follows_the_pool_and_the_spells_energy_source() {
    check_mana_sidebar(&campaign(None), None);
    let mut plain = laboratory(&[], &[]);
    let mut played = Session::new(plain.clone());
    check_mana_sidebar(&played, None);
    let stamina = laboratory(&[], &[("whirlwind_blade", 0)]);
    check_mana_sidebar(&Session::new(stamina), None);
    let caster = laboratory(&[], &[("magic_missile", 0)]);
    check_mana_sidebar(&Session::new(caster), Some((1200, 1200)));
    // At turn zero the save must still have the starting reserve.
    played.key('.').unwrap();
    let mut saved = state(&played.mission.world);
    saved["magic"]["mana"] = 613.into();
    plain
        .world
        .restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| unreachable!())
        .unwrap();
    check_mana_sidebar(&Session::new(plain), Some((613, 1200)));
}

/// The ordinary BN campaign has five tabs. Cycle through the live menu in
/// both languages and at both sizes, checking that no magic controls leak in.
#[test]
fn standard_campaign_omits_spellbooks_and_mana() {
    let mut s = campaign(None);
    s.key('0').unwrap();
    for page in [
        PowersPage::Mutations,
        PowersPage::Doses,
        PowersPage::Implants,
        PowersPage::Install,
        PowersPage::Fuel,
    ] {
        assert_eq!(s.powers.page, page);
        screens(&s, |lang, screen| {
            assert!(screen.contains(lang.text("능력 /", "POWERS /")), "{screen}");
            for label in [
                lang.text("마나", "Mana"),
                lang.text("S 주문", "S cast"),
                lang.text("M 교재", "M book"),
            ] {
                assert!(!screen.contains(label), "{screen}");
            }
        });
        s.key(']').unwrap();
    }
    assert_eq!(s.powers.page, PowersPage::Mutations);
    for key in ['m', 's'] {
        assert!(s.key(key).is_err());
    }
    assert_eq!(s.mission.world.elapsed_moves(), 0);
}

/// What: the word beside a mutation that only strikes. Why: the list must not
/// call horns a bare trait when they add attacks, and an earlier campaign,
/// where they add none, must keep the old word. How: open the mutation page
/// with HORNS_CURLED in the newest wave and in the release before it.
#[test]
fn horns_count_as_effective_only_with_the_natural_body() {
    let older = crt_core::Wave::of_release("0.209.0").unwrap();
    for (wave, ko, en) in [
        (crt_core::Wave::CURRENT, "효과 적용", "Effective"),
        (older, "특성", "Trait"),
    ] {
        let mut mission = campaign(None).mission;
        let data = mission.world.map().catalog();
        let spec: MapSpec = serde_json::from_value(serde_json::json!({
            "rows":["....."],"fill_ter":"t_floor"
        }))
        .unwrap();
        let mut world = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        world.enable_wave(wave).unwrap();
        world.set_survivor(Survivor::new(data)).unwrap();
        world.enable_injuries().unwrap();
        world.enable_combat().unwrap();
        world.enable_mutations(&["HORNS_CURLED"]).unwrap();
        world.enable_bionics(&[], 0).unwrap();
        mission.world = world;
        let mut s = Session::new(mission);
        s.key('0').unwrap();
        screens(&s, |lang, screen| {
            let row = format!("Curled Horns   {}", lang.text(ko, en));
            assert!(screen.contains(&row), "{row}: {screen}");
        });
    }
}

/// Exercise the real practice and aim controls at both terminal sizes.
/// The cursor can target empty ground without disclosing a hidden actor.
#[test]
fn practice_and_ground_cursor_are_replayable() {
    let initial = with_rules(&["pyro"], &[("burning_hands", 1)], true);
    let mut s = Session::new(initial.clone());
    s.replay("0m3").unwrap();
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("연습 ", "Practice "))
                && screen.contains("XP ")
                && screen.contains("Burning Hands"),
            "{screen}"
        );
    });
    s.replay(".0slln").unwrap();
    let before = state(&s.mission.world);
    assert_eq!(s.powers.aim, Some(Point { x: 12, y: 11 }));
    assert!(s.powers.valid(&s.mission, s.mode));
    screens(&s, |lang, screen| {
        for needle in [
            "H/L/U/N",
            "(12,11)",
            lang.text("부채꼴", "Cone"),
            lang.text("실패", "Fail"),
        ] {
            assert!(screen.contains(needle), "{needle} missing from {screen}");
        }
    });
    assert_eq!(state(&s.mission.world), before);
    s.key('.').unwrap();
    replayed(initial, &s);
}

/// Exercise both operation tabs through normal keys. Render prescription,
/// time and risk in both languages before spending any of the shared kit.
#[test]
fn operation_tabs_and_fuel_are_visible_at_minimum_size() {
    let (data, maps) = populated_catalog();
    let start = Start {
        campaign: true,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        powers: crate::mission::PowerOptions {
            surgery_kit: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let initial = start.build(data, Some(maps)).unwrap();
    let mut s = Session::new(initial.clone());
    s.replay("0i").unwrap();
    screens(&s, |lang, screen| {
        for label in [
            "Cranial Flashlight",
            "20%",
            "84 / 3000",
            lang.text("40분", "40m"),
            lang.text("수술대 준비됨", "Autodoc ready"),
            lang.text("X 제거", "X remove"),
        ] {
            assert!(screen.contains(label), "{label}\n{screen}");
        }
    });
    s.key('x').unwrap();
    s.key('3').unwrap();
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("모듈 제거", "Remove CBM")) && screen.contains("40 / 3000"),
            "{screen}"
        );
    });
    s.key('g').unwrap();
    assert!(s.key('.').is_err());
    screens(&s, |lang, screen| {
        assert!(screen.contains(lang.text("충전기", "charger")), "{screen}")
    });
    assert_eq!(s.mission.world.elapsed_moves(), 0);
    s.replay("i.").unwrap();
    assert!(s.mission.world.last_surgery().unwrap().fault.is_some());
    replayed(initial, &s);
}

/// Use the real supplies and replay keys in both languages. The dose panel
/// must explain the syringe and the threshold must appear after exposure.
#[test]
fn serum_and_threshold_fit_at_minimum_size() {
    let (data, maps) = populated_catalog();
    let start = Start {
        campaign: true,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        powers: crate::mission::PowerOptions {
            mutation_kit: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let initial = start.build(data, Some(maps)).unwrap();
    let mut s = Session::new(initial.clone());
    s.replay("0d").unwrap();
    screens(&s, |lang, screen| {
        for value in [
            "alpha serum",
            lang.text("주사기 준비됨", "Syringe ready"),
            lang.text("한 번 주사", "inject one dose"),
            "Alpha 0",
            "-50 kcal",
        ] {
            assert!(screen.contains(value), "{value} missing from {screen}");
        }
    });
    assert_eq!(s.mission.world.elapsed_moves(), 0);
    s.replay(".0d.0d.0d.0d.0d.0v").unwrap();
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("임계점 Alpha", "Threshold Alpha")),
            "{screen}"
        );
    });
    assert_eq!(s.mission.world.mutation_threshold(), Some(("ALPHA", 1)));
    replayed(initial, &s);
}

/// Inspect and try to inject without the tool. The error must be visible
/// on the same row with no mutation, clock advance or consumed charge.
#[test]
fn serum_requires_syringe_on_screen() {
    let mut initial = laboratory(&[], &[]);
    let w = &mut initial.world;
    w.enable_mutation_progression().unwrap();
    w.give_starting_injection(w.map().catalog().item_kind("iv_purifier").unwrap())
        .unwrap();
    let before = state(w);
    let mut s = Session::new(initial);
    s.replay("0d").unwrap();
    assert!(s.key('.').is_err());
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("주사기 필요", "Syringe required")),
            "{screen}"
        );
        assert!(
            screen.contains(lang.text("시간은 흐르지 않았습니다", "No time spent")),
            "{screen}"
        );
    });
    assert_eq!(state(&s.mission.world), before);
}

fn with_active_mutation(id: &str) -> Mission<'static> {
    let (data, maps) = populated_catalog();
    let mut powers = crate::mission::PowerOptions::default();
    powers.active_mutations.add(id).unwrap();
    Start {
        campaign: true,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        powers,
        ..Default::default()
    }
    .build(data, Some(maps))
    .unwrap()
}

/// Inspect costs, toggle the spinnerets, wait and reopen the same page.
/// Both screen sizes must show the remaining interval in both languages.
#[test]
fn active_web_cost_and_maintenance() {
    let initial = with_active_mutation("WEB_WEAVER");
    let mut s = Session::new(initial.clone());
    s.replay("0a").unwrap();
    screens(&s, |lang, screen| {
        for word in [
            "Web Weaver",
            "-48 kcal",
            lang.text("갈증 +8", "Thirst +8"),
            lang.text("유지 주기 1분 40초", "Upkeep every 1m 40s"),
            lang.text(". 켜기 / 끄기 / 사용", ". toggle or use"),
        ] {
            assert!(screen.contains(word), "{word} missing from {screen}");
        }
    });
    assert_eq!(s.mission.world.elapsed_moves(), 0);
    s.replay(".~10a").unwrap();
    screens(&s, |lang, screen| {
        for word in [
            lang.text("켬  Web Weaver", "On  Web Weaver"),
            lang.text("다음 비용 40.00s", "Upkeep in 40.00s"),
            "-69 kcal",
        ] {
            assert!(screen.contains(word), "{word} missing from {screen}");
        }
    });
    s.key('.').unwrap();
    assert!(!s.mission.world.mutation_powered("WEB_WEAVER"));
    assert_eq!(s.mission.world.elapsed_moves(), 6000);
    replayed(initial, &s);
}

/// Unavailable abilities are still inspectable. Trying to vomit on an
/// empty stomach must leave the same entry selected with no clock change.
#[test]
fn active_empty_stomach_is_refused() {
    let initial = with_active_mutation("NAUSEA");
    let before = state(&initial.world);
    let mut s = Session::new(initial);
    s.replay("0a").unwrap();
    assert!(s.key('.').is_err());
    screens(&s, |lang, screen| {
        for word in [
            "Nausea",
            lang.text("현재 사용할 수 없습니다.", "Unavailable in current state."),
            lang.text("시간은 흐르지 않았습니다", "No time spent"),
        ] {
            assert!(screen.contains(word), "{word} missing from {screen}");
        }
    });
    assert_eq!(state(&s.mission.world), before);
}

/// Navigate from a real serum to the second selectable mutation. Both
/// languages must show the prefilled shot, exact cost and refusal after use.
#[test]
fn smart_shot_cost_selection_and_replay() {
    let (data, maps) = populated_catalog();
    let initial = Start {
        campaign: true,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        powers: crate::mission::PowerOptions {
            mutation_kit: true,
            smart_purifier: true,
            ..Default::default()
        },
        ..Default::default()
    }
    .build(data, Some(maps))
    .unwrap();
    let mut s = Session::new(initial.clone());
    let before = state(&s.mission.world);
    s.key('0').unwrap();
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("Y 선택 정화", "Y purify")),
            "{screen}"
        );
        let (_, actions) = lang.actions(&s);
        assert!(actions.contains(&('y', lang.text("선택 정화", "Purify"))));
        assert!(!actions.iter().any(|(key, _)| *key == 'p'));
    });
    s.key('y').unwrap();
    assert!(s.key('.').is_err());
    screens(&s, |lang, screen| {
        for word in [
            lang.text("선택할 대상이 없습니다.", "No eligible entries."),
            lang.text("시간은 흐르지 않았습니다", "No time spent"),
        ] {
            assert!(screen.contains(word), "{word} missing from {screen}");
        }
    });
    s.key('0').unwrap();
    assert_eq!(before, state(&s.mission.world));
    s.replay("0d.0yj").unwrap();
    screens(&s, |lang, screen| {
        for word in [
            "purifier smart shot",
            "Weak Stomach",
            "Quick",
            "2.48s",
            lang.text("선택 2/2", "Selection 2/2"),
            lang.text("빈 주사기 반환", "Returns a syringe"),
            lang.text("고통 +3", "Pain +3"),
            lang.text("건강도 -6", "Health -6"),
            lang.text("자극 -5", "Stim -5"),
            lang.text(". 선택한 변이 하나 정화", ". purify one selected trait"),
        ] {
            assert!(screen.contains(word), "{word} missing from {screen}");
        }
    });
    s.key('.').unwrap();
    assert!(s.mission.world.has_mutation("QUICK"));
    assert_eq!(s.mission.world.last_purified(), Some("WEAKSTOMACH"));
    assert!(s.commands().ends_with("0p2."));
    replayed(initial, &s);
    let after = state(&s.mission.world);
    s.replay("0p").unwrap();
    assert!(s.key('.').is_err());
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("스마트 정화제 필요", "Smart shot required")),
            "{screen}"
        )
    });
    assert_eq!(state(&s.mission.world), after);
}

/// Load one real battery through the quantity prompt, enable its generator
/// and inspect both the tank status and the sterilization key at minimum size.
#[test]
fn generator_and_sterilization_screen() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let (mut data, maps) = Catalog::load_with_maps(&root).unwrap();
    data.enable_implant_rules();
    let initial = Start {
        campaign: true,
        seed: Some(42),
        survivor: Some(Survivor::new(&data)),
        powers: crate::mission::PowerOptions {
            surgery_kit: true,
            implants: true,
            ..Default::default()
        },
        ..Default::default()
    }
    .build(&data, Some(&maps))
    .unwrap();
    let mut s = Session::new(initial.clone());
    s.replay("0f*7.0b....0b").unwrap();
    screens(&s, |lang, screen| {
        for word in [
            "Battery System",
            lang.text("체내 연료 5/2000", "Tank 5/2000"),
            lang.text("발열 0", "Heat 0"),
            lang.text("Z 멸균", "Z sterilize"),
        ] {
            assert!(screen.contains(word), "{word} missing in {screen}");
        }
    });
    s.key('z').unwrap();
    screens(&s, |lang, screen| {
        for word in [
            lang.text("회수 모듈 멸균", "Sterilize CBM"),
            lang.text("응급 3", "First aid 3"),
            lang.text("또는 응급 6", "Or first aid 6"),
        ] {
            assert!(screen.contains(word), "{word} missing in {screen}");
        }
    });
    let mut same = Session::new(initial);
    same.replay(s.commands()).unwrap();
    assert_eq!(state(&same.mission.world), state(&s.mission.world));
}

/// The real spell panel must show both the child's destination and the
/// selected displacement action without drawing any random targets.
#[test]
fn spell_effects_describe_cost_target_and_child() {
    let mut initial = power_lab(&[], &[("blood_suck", 5), ("force_push", 15)], true, true);
    let target = Point { x: 12, y: 10 };
    initial.world.spawn_monster(target, "mon_zombie").unwrap();
    let mut s = Session::new(initial.clone());
    let before = state(&s.mission.world);
    s.replay("0s;").unwrap();
    screens(&s, |lang, screen| {
        for label in [
            lang.text("추가 효과 1", "Follow-ups 1"),
            "Cure Light Wounds",
            lang.text("자신", "self"),
        ] {
            assert!(screen.contains(label), "{label} in {screen}");
        }
    });
    s.replay("2;").unwrap();
    screens(&s, |lang, screen| {
        assert!(screen.contains(lang.text("밀치기", "Push")), "{screen}");
        assert!(screen.contains(lang.text("마나", "Mana")), "{screen}");
    });
    assert_eq!(before, state(&s.mission.world));
    s.key('.').unwrap();
    assert!(s.mission.world.monsters()[0].position.x > target.x);
    replayed(initial, &s);
}

#[cfg(feature = "lua")]
fn rpg_session() -> Session<'static> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods");
    static DATA: OnceLock<(Catalog, crt_core::MapLibrary)> = OnceLock::new();
    let (data, maps) = DATA.get_or_init(|| {
        crt_core::mods::ModIndex::discover(&root)
            .unwrap()
            .resolve_existing(&["rpg_system"])
            .unwrap()
            .load_with_start_maps()
            .unwrap()
    });
    let mut game = Start {
        campaign: true,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    }
    .build(data, Some(maps))
    .unwrap();
    game.world
        .enable_lua(&data.start_lua(&["rpg_system"]).unwrap())
        .unwrap();
    Session::new(game)
}

/// Replay the real mod through the same device control as a live session.
/// The class warning must fit before confirmation, and the recovering
/// character must be able to inspect the remaining time when reopening the menu.
#[cfg(feature = "lua")]
#[test]
fn rpg_abandonment_warns_before_charging_and_shows_the_effect_clock() {
    let mut s = rpg_session();
    s.replay("0u1.1.1.0u1.1.3").unwrap();
    let before = s.mission.world.elapsed_moves();
    assert_eq!(s.mission.world.damaged_soul_remaining(), 0);
    screens(&s, |lang, screen| {
        for text in [
            lang.text("직업 포기", "Abandon class"),
            lang.text("72시간", "72h"),
            lang.text("속도 -25", "25 speed"),
            lang.text("의욕 -20", "Morale -20"),
            lang.text("0 취소", "0 cancel"),
        ] {
            assert!(screen.contains(text), "{text} in {screen}");
        }
    });
    // A typed 3 must still allow the advertised cancellation. No class
    // penalty, move or replay command can be applied until confirmation.
    let commands = s.commands().to_owned();
    s.key('0').unwrap();
    assert_eq!(s.mode, crate::controls::Mode::Move);
    assert_eq!(s.commands(), commands);
    assert_eq!(s.mission.world.damaged_soul_remaining(), 0);
    assert_eq!(s.mission.world.elapsed_moves(), before);
    s.replay("0u1.1.3.0u1.").unwrap();
    assert!(s.mission.world.damaged_soul_remaining() > 0);
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("영혼 손상 회복까지", "Damaged soul heals in")),
            "{screen}"
        );
    });
}

/// Open the shipped 29-row menu with replay keys, preview its description
/// and the three-day reset warning in both languages before committing.
#[cfg(feature = "lua")]
#[test]
fn rpg_traits_show_the_highlighted_description_and_the_reset_price() {
    let mut s = rpg_session();
    s.replay("0u1.2.8").unwrap();
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("특성 선택  0/1", "Select Trait  0/1")),
            "{screen}"
        );
        assert!(
            screen
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .contains("40% less food"),
            "{screen}"
        );
    });
    assert_eq!(s.mission.world.elapsed_moves(), 0);
    s.replay(".0u1.2.10").unwrap();
    assert_eq!(s.mode, crate::controls::Mode::Powers);
    assert_eq!(s.powers.index, 9);
    let elapsed = s.mission.world.elapsed_moves();
    let commands = s.commands().to_owned();
    s.cancel();
    assert_eq!(s.mode, crate::controls::Mode::Move);
    assert_eq!(s.commands(), commands);
    assert_eq!(s.mission.world.elapsed_moves(), elapsed);
    s.replay("0u1.2.28").unwrap();
    assert_eq!(s.mission.world.damaged_soul_remaining(), 0);
    screens(&s, |lang, screen| {
        for text in [
            lang.text("특성 선택  1/1", "Select Trait  1/1"),
            lang.text("슬롯 유지", "keep slots"),
            lang.text("72시간", "72h"),
            lang.text("Esc 취소", "Esc cancel"),
        ] {
            assert!(screen.contains(text), "{text} in {screen}");
        }
    });
    s.key('.').unwrap();
    assert!(s.mission.world.damaged_soul_remaining() > 0);
}

/// Follow the same keys as a player at both terminal sizes. Check the
/// progress rules, all four paths and the current value after a real change.
#[cfg(feature = "lua")]
#[test]
fn rpg_help_and_scaling_fit_the_live_device_panel() {
    let mut s = rpg_session();
    s.replay("0u1.").unwrap();
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("도움말 및 배율 설정", "Help and level scaling")),
            "{screen}"
        );
    });
    s.replay("3.").unwrap();
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("시스템 안내", "About the System")),
            "{screen}"
        );
        assert!(
            screen.contains(lang.text("현재 배율  100%", "Current scaling  100%")),
            "{screen}"
        );
    });
    s.replay("1.").unwrap();
    screens(&s, |lang, screen| {
        for text in [
            "IB-73758-R",
            "Stats through Kills",
            lang.text("10레벨", "level 10"),
            lang.text("전사 → 광전사", "Warrior → Berserker"),
            lang.text("마법사 → 신비술사", "Mage → Mystic"),
            lang.text("도적 → 곡예사", "Rogue → Acrobat"),
            lang.text("정찰병 → 레인저", "Scout → Ranger"),
            lang.text("← 뒤로", "← Back"),
        ] {
            assert!(screen.contains(text), "{text} in {screen}");
        }
    });
    s.replay("0").unwrap();
    assert_eq!(s.mission.world.elapsed_moves(), 0);
    s.replay("0u1.3.2.").unwrap();
    screens(&s, |lang, screen| {
        for text in [
            lang.text("레벨 스케일링 조정", "Adjust Level Scaling"),
            "✓ 100%",
            "50%",
            "0%",
            lang.text("직접 배분한 능력치", "Assigned stats"),
            lang.text("최소 1 HP", "at least 1 HP"),
        ] {
            assert!(screen.contains(text), "{text} in {screen}");
        }
    });
    s.replay("2.0u1.3.2.").unwrap();
    screens(&s, |_, screen| {
        assert!(screen.contains("✓ 50%"), "{screen}");
        assert!(!screen.contains("✓ 100%"), "{screen}");
    });
    assert_eq!(s.mission.world.lua_rpg().unwrap().level_scaling, Some(50));
    assert_eq!(s.mission.world.elapsed_moves(), 100);
}

/// The laboratory of a new campaign, whose magic follows the rules of wave 1.
fn wave_lab(spells: &[(&str, u8)]) -> Mission<'static> {
    lab(Some(crt_core::Wave::CURRENT), &[], spells, true, true)
}

/// Before a new campaign casts, the spell page counts friends and the caster
/// beside the enemies. The same spell of an earlier campaign names only the
/// enemies, as it always did. The long name of this zombie does not fit the
/// smallest screen, and must not push the warning off the line.
#[test]
fn a_spell_page_warns_about_friends() {
    const TARGET: &str = "mon_zombie_labsecurity";
    let spells = [("gravity_well", 0), ("mirror_image", 15)];
    let start = |new| {
        let mut game = if new {
            wave_lab(&spells)
        } else {
            power_lab(&[], &spells, true, true)
        };
        let w = &mut game.world;
        for _ in 0..20 {
            if w.monsters().is_empty() {
                w.cast_spell("mirror_image", Point { x: 12, y: 10 })
                    .unwrap();
            }
        }
        assert!(!w.monsters().is_empty());
        // The image can stand on one of these squares.
        assert!((12..15).any(|x| w.spawn_monster(Point { x, y: 11 }, TARGET).is_ok()));
        game
    };
    for new in [true, false] {
        let mut s = Session::new(start(new));
        s.replay("0s1").unwrap();
        let targets = PowersMenu::targets(&s.mission.world);
        let zombie = targets
            .iter()
            .position(|&p| {
                let mut all = s.mission.world.monsters().iter();
                all.any(|m| m.position == p && m.kind.id() == TARGET)
            })
            .unwrap();
        while s.powers.target != zombie {
            s.key(';').unwrap();
        }
        let reach = s.mission.world.spell_reach("gravity_well", targets[zombie]);
        let friends = reach.unwrap().friends.len();
        assert_eq!(friends > 0, new);
        screens(&s, |lang, screen| {
            assert!(
                screen.contains(lang.text("가시 적 1", "seen foes 1")),
                "{screen}"
            );
            let warning = if lang.korean() {
                format!("아군 {friends}  자신")
            } else {
                format!("allies {friends}  you")
            };
            assert_eq!(screen.contains(&warning), new, "{screen}");
        });
        let before = s.mission.world.elapsed_moves();
        s.key('.').unwrap();
        assert!(s.mission.world.elapsed_moves() > before);
        replayed(start(new), &s);
    }
}

/// A list of random spells names its size and the number of draws, and a
/// spell with a chance to hit shows it, both within the smallest screen.
#[test]
fn random_spells_and_accuracy_are_described() {
    let start = || wave_lab(&[("spell_shaman_base", 0), ("spell_trap_tripwire_shock", 0)]);
    let mut s = Session::new(start());
    s.replay("0s").unwrap();
    screens(&s, |lang, screen| {
        for text in [
            lang.text("추첨 1..1", "Draws 1..1"),
            lang.text("무작위 후보 8", "Random from 8"),
        ] {
            assert!(screen.contains(text), "{screen}");
        }
        assert!(
            !screen.contains(lang.text("명중 100%", "Hit 100%")),
            "{screen}"
        );
    });
    s.key('2').unwrap();
    screens(&s, |lang, screen| {
        assert!(
            screen.contains(lang.text("명중 100%", "Hit 100%")),
            "{screen}"
        );
    });
    s.key('.').unwrap();
    assert!(s.mission.world.elapsed_moves() > 0);
    replayed(start(), &s);
}

/// The page of a stunning spell shows every time that the cast can roll, and
/// how long whoever stands on the target stays stunned. Read the page of the
/// trap spell before and after it hits its caster, and then the page of a
/// spell that holds a monster.
#[test]
fn a_stun_shows_its_range_and_the_time_left() {
    let spells = [("spell_trap_tripwire_shock", 0), ("druid_veggrasp", 0)];
    let zombie = Point { x: 12, y: 10 };
    let start = || {
        let mut game = wave_lab(&spells);
        let w = &mut game.world;
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        // Without the skill, the spell of the trap always fails.
        let survivor = w.survivor().unwrap();
        let mut profile = crt_core::character::CharacterProfile::valley(survivor, 15);
        profile.skills.insert("spellcraft".into(), 10);
        w.enable_training(&profile).unwrap();
        w.spawn_monster(zombie, "mon_zombie_hulk").unwrap();
        game
    };
    let mut s = Session::new(start());
    let row = |s: &Session, id| {
        let at = PowersMenu::spells(&s.mission.world).position(|(spell, _)| spell.id == id);
        char::from_digit(at.unwrap() as u32 + 1, 10).unwrap()
    };
    let shows = |s: &Session, (ko, en): (&str, &str), time: &str, left: u32| {
        screens(s, |lang, screen| {
            let status = lang.text(ko, en);
            let text = format!("{status} {time}  {} {left}s", lang.text("남음", "Left"));
            assert!(screen.contains(&text), "{text} in {screen}");
        });
    };
    let open = |s: &mut Session, id, target| {
        s.cancel();
        s.replay("0s").unwrap();
        s.key(row(s, id)).unwrap();
        let targets = PowersMenu::targets(&s.mission.world);
        while targets[s.powers.target] != target {
            s.key(';').unwrap();
        }
    };

    // The tactics page uses the same word for a stun.
    let stun = ("멍함", "Dazed");
    let hold = ("초목의 손아귀", "Vegetative Grasp");
    let trap = spells[0].0;
    let me = s.mission.world.player();
    open(&mut s, trap, me);
    shows(&s, stun, "3..9s", 0);
    let dazed = |s: &Session| {
        let all = s.mission.world.combat_conditions();
        all.get(&crt_core::CombatCondition::Dazed).copied()
    };
    while dazed(&s).is_none() {
        s.key('.').unwrap();
        open(&mut s, trap, me);
    }
    let left = dazed(&s).unwrap().div_ceil(100) as u32;
    assert!((1..=9).contains(&left), "{left}");
    shows(&s, stun, "3..9s", left);

    let vines = spells[1].0;
    open(&mut s, vines, zombie);
    shows(&s, hold, "85s", 0);
    while s.mission.world.monsters()[0].spell_effects().is_empty() {
        s.key('.').unwrap();
        open(&mut s, vines, zombie);
    }
    let left = s.mission.world.monsters()[0].spell_effects()[0].seconds;
    assert_eq!(left, 85);
    // The first cast raised the level, so the next one lasts longer.
    shows(&s, hold, "95s", left);
    replayed(start(), &s);
}

/// After a random spell, the map names the spell that was drawn. Without the
/// name, a draw that hits nobody reads like a cast that did nothing. The world
/// tells which spell it was: vines hold the zombie, a crocodile appears, and
/// otherwise the caster was healed. Spells that fail before the cast move the
/// random numbers on. Do so until each of the three came up, and check the line at both sizes and languages.
#[test]
fn a_random_spell_names_what_it_drew() {
    let list = "spell_shaman_base";
    let zombie = Point { x: 11, y: 10 };
    // It is free, and always fails without the skill.
    let failing = "spell_trap_tripwire_shock";
    let start = |failures| {
        let mut game = wave_lab(&[(list, 0), (failing, 0)]);
        let me = game.world.player();
        for _ in 0..failures {
            assert!(!game.world.cast_spell(failing, me).unwrap().success);
        }
        game.world.spawn_monster(zombie, "mon_zombie_hulk").unwrap();
        game
    };
    let mut seen = std::collections::BTreeSet::new();
    for failures in 0..60 {
        let mut s = Session::new(start(failures));
        s.replay("0s.").unwrap();
        let monsters = s.mission.world.monsters();
        let drawn = if monsters.iter().any(|m| !m.spell_effects().is_empty()) {
            "druid_veggrasp"
        } else if monsters.len() > 1 {
            "spell_summon_crocodile"
        } else {
            "light_healing"
        };
        if !seen.insert(drawn) {
            continue;
        }
        let campaign = s.mission.campaign.as_ref().unwrap();
        let report = campaign.powers_report.as_ref().unwrap();
        assert_eq!(report.drawn, [drawn]);
        // The report is part of a save, so only a spell of the list is valid.
        let saved = serde_json::to_value(report).unwrap();
        assert_eq!(
            &serde_json::from_value::<PowersReport>(saved).unwrap(),
            report
        );
        assert!(report.valid(&s.mission.world));
        let mut forged = report.clone();
        forged.drawn[0] = list.into();
        assert!(!forged.valid(&s.mission.world));
        screens(&s, |lang, screen| {
            let hits = screen.contains(lang.text("명중 1  피해", "Hits 1  Damage"));
            assert_eq!(hits, drawn == "druid_veggrasp", "{screen}");
            let drawn_name = lang.spell_name(s.mission.world.map().catalog(), drawn);
            assert!(screen.contains(drawn_name), "{drawn_name} in {screen}");
            assert!(
                !screen.contains(lang.text("명중 0  피해 0", "Hits 0  Damage 0")),
                "{screen}"
            );
        });
        replayed(start(failures), &s);
    }
    assert_eq!(seen.len(), 3, "{seen:?}");
}

/// Several draws of one cast are counted by name, and the numbers behind the
/// names stay on the smallest screen. The names lose their label first and
/// then their end. A cast without a random list keeps its old report, also in
/// a save.
#[test]
fn many_draws_leave_room_for_the_numbers() {
    let mut game = wave_lab(&[("AEA_STORM", 0)]);
    // A report cannot tell of more time than the world has seen.
    game.world.advance_time(100).unwrap();
    let bolt = || "AEA_STORM_bolt".to_owned();
    let mut report = PowersReport {
        action: PowersPage::Spells,
        moves: 100,
        complete: true,
        units: 0,
        hits: 0,
        healed: 0,
        experience: Some(0),
        self_damage: None,
        fuel_j: None,
        drawn: vec![],
    };
    let line_at = |report: &PowersReport, width: usize| {
        let mut game = game.clone();
        assert!(report.valid(&game.world));
        game.campaign.as_mut().unwrap().powers_report = Some(report.clone());
        let view = View {
            language: Language::En,
            color: false,
        };
        view.powers_feedback(&game, width).unwrap()
    };
    let line = |report: &PowersReport| line_at(report, 54);
    assert_eq!(line(&report), "Hits 0  Damage 0  +0 XP  1.00s");
    assert!(serde_json::to_value(&report)
        .unwrap()
        .get("drawn")
        .is_none());
    report.drawn = vec![bolt(), bolt(), bolt()];
    assert_eq!(line(&report), "Drew Bolt ×3  +0 XP  1.00s");
    (report.hits, report.units) = (2, 34);
    assert_eq!(
        line(&report),
        "Drew Bolt ×3  Hits 2  Damage 34  +0 XP  1.00s"
    );
    report.experience = Some(4281);
    report.self_damage = Some(12);
    let long = line_at(&report, 47);
    assert!(long.starts_with("Bo"), "{long}");
    assert!(
        long.ends_with("…  Hits 2  Damage 34  -12 HP  +4281 XP  1.00s"),
        "{long}"
    );
}

/// A Korean spell page must not show the id of a status. Open the page of
/// every spell of a new campaign that causes one, so that a later spell with
/// a new status fails here until the status has a name.
#[test]
fn every_status_of_a_spell_has_a_korean_name() {
    let mut names = std::collections::BTreeMap::new();
    let game = wave_lab(&[]);
    for spell in game.world.playable_spells() {
        let status = spell.rules.as_ref().and_then(|r| r.status.as_deref());
        if let Some(id) = status {
            names.insert(id, Language::Ko.spell_status(id));
            assert_ne!(Language::En.spell_status(id), id);
        }
    }
    assert!(names.len() > 20, "{names:?}");
    for (id, name) in names {
        assert!(!name.is_ascii(), "{id}: {name}");
    }
}

/// Targeting a tile containing a camouflaged monster hidden by
/// `can_see_monster` must show "Ground"/"지면" rather than the creature name.
#[test]
fn spell_and_barb_details_hide_camouflaged_monster() {
    let mut mission = lab(
        Some(crt_core::Wave::CURRENT),
        &[],
        &[("magic_missile", 1)],
        true,
        false,
    );
    let data = mission.world.map().catalog();
    let base = Survivor::new(data);
    let mut profile = crt_core::character::CharacterProfile::valley(base, 15);
    profile.stats.perception = 1;
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows": vec![".".repeat(24); 24],
        "fill_ter": "t_pavement"
    }))
    .unwrap();
    let mut spell_world = World::new(spec.build(data).unwrap(), Point { x: 10, y: 10 }).unwrap();
    spell_world.enable_wave(crt_core::Wave::CURRENT).unwrap();
    spell_world.set_survivor(base).unwrap();
    spell_world.enable_training(&profile).unwrap();
    spell_world.enable_injuries().unwrap();
    spell_world.enable_combat().unwrap();
    spell_world.enable_needs().unwrap();
    spell_world.enable_lifecycle(42).unwrap();
    spell_world
        .enable_magic(20, &[("magic_missile", 1)])
        .unwrap();
    spell_world
        .enable_senses(crt_core::Calendar::new(0, 12, 14).unwrap())
        .unwrap();
    let target = Point { x: 13, y: 10 };
    spell_world
        .spawn_monster(target, "mon_zombie_soldier_camo_2")
        .unwrap();
    assert!(spell_world.can_see(target));
    assert!(!spell_world.can_see_monster(&spell_world.monsters()[0]));
    mission.world = spell_world;
    let mut s = Session::new(mission);
    let view = View {
        language: Language::En,
        color: false,
    };
    s.powers.page = PowersPage::Spells;
    s.powers.aim = Some(target);
    let spells_screen = view.powers_panel(&s, 80, 24).join("\n");
    assert!(
        !spells_screen.contains("camouflaged hunter zombie"),
        "{spells_screen}"
    );
    assert!(spells_screen.contains("Ground"), "{spells_screen}");
    let mut barb_world = World::new(spec.build(data).unwrap(), Point { x: 10, y: 10 }).unwrap();
    barb_world.enable_wave(crt_core::Wave::CURRENT).unwrap();
    barb_world.set_survivor(base).unwrap();
    barb_world.enable_training(&profile).unwrap();
    barb_world.enable_injuries().unwrap();
    barb_world.enable_combat().unwrap();
    barb_world.enable_needs().unwrap();
    barb_world.enable_lifecycle(42).unwrap();
    barb_world.enable_mutations(&["BARBS"]).unwrap();
    barb_world.enable_mutation_progression().unwrap();
    barb_world.enable_mutation_powers().unwrap();
    barb_world
        .enable_senses(crt_core::Calendar::new(0, 12, 14).unwrap())
        .unwrap();
    barb_world
        .spawn_monster(target, "mon_zombie_soldier_camo_2")
        .unwrap();
    assert!(barb_world.can_see(target));
    assert!(!barb_world.can_see_monster(&barb_world.monsters()[0]));
    assert!(barb_world.split_powers().any(|id| id == "BARBS"));
    s.mission.world = barb_world;
    s.powers.page = PowersPage::Abilities;
    s.powers.index = 0;
    s.powers.aim = Some(target);
    let body_screen = view.powers_panel(&s, 80, 24).join("\n");
    assert!(
        !body_screen.contains("camouflaged hunter zombie"),
        "{body_screen}"
    );
    assert!(body_screen.contains("Ground"), "{body_screen}");
}
