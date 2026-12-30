//! Weather inspection is free. Active fields, their map glyphs and the
//! wait controller must agree about the survivor's current square.

use super::*;
use crate::{client::status::Status, view::snapshot::Snapshot};
use crt_core::FieldKind;

fn climate() -> Session<'static> {
    let mut game = campaign(None).mission;
    if game.world.weather().is_none() {
        game.world
            .enable_environment(game.calendar().unwrap(), game.seed().unwrap())
            .unwrap();
    }
    Session::new(game)
}

/// A three-hour forecast must agree with the next observed weather. Opening
/// and closing the panel alone may change neither time nor replay history.
#[test]
fn forecast_matches_the_campaign_clock_without_advancing_it() {
    let mut game = climate();
    let initial = frame(&game, Language::En);
    let expected = game.mission.world.map().catalog().weather_at(
        game.mission.calendar().unwrap(),
        game.mission.seed().unwrap(),
        3 * 3600 * 100,
    );
    let exact = game.mission.world.shows_exact_time();
    game.key('#').unwrap();
    screens(&game, |lang, screen| {
        let forecast_time = if exact {
            "+3h   11:00"
        } else {
            lang.text("+3h   한낮", "+3h   Midday")
        };
        for label in [
            lang.text("날씨와 노출", "WEATHER & EXPOSURE"),
            lang.text("체온 37.00°C", "Body 37.00°C"),
            lang.text("최저 상체 37.0°C", "Min Torso 37.0°C"),
            lang.text("보통", "Normal"),
            lang.text("보온", "Warmth"),
            forecast_time,
            lang.text("현 위치", "Here"),
            lang.text("# / Esc 닫기", "# / Esc back"),
        ] {
            assert!(screen.contains(label), "{screen}");
        }
    });
    game.key('#').unwrap();
    assert_eq!(frame(&game, Language::En), initial);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.commands().is_empty());
    game.replay("~3~3~3").unwrap();
    assert_eq!(game.mission.world.weather(), Some(&expected));
}

/// The square beyond the one next to the survivor. The resident of the shelter
/// stands on the first one and is drawn above a field there.
fn past_the_resident(world: &crt_core::World) -> Point {
    let next = world.player().neighbor(Direction::East).unwrap();
    assert!(world.npc_at(next).is_some_and(|npc| !npc.hostile));
    next.neighbor(Direction::East).unwrap()
}

/// An obscured square must not reveal its contents. The player marker
/// stays visible in a fire and waiting stops at the first damaging second.
#[test]
fn field_visibility_and_wait_interruptions_share_the_same_hazards() {
    let mut game = climate();
    // Side shelter curtains are closed at start, so use the flashlight indoors.
    game.key('^').unwrap();
    let world = &mut game.mission.world;
    let here = world.player();
    let plume = past_the_resident(world);
    let beyond = plume.neighbor(Direction::East).unwrap();
    world.add_field(beyond, FieldKind::NuclearGas, 1).unwrap();
    assert!(world.can_see(beyond));
    world.add_field(plume, FieldKind::Smoke, 3).unwrap();
    world.add_field(here, FieldKind::Fire, 3).unwrap();
    assert!(!world.can_see(beyond));
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("# ▲ 화염 3", "# ▲ Fire 3")),
            "{screen}"
        );
        assert!(
            screen.contains("@N≋") || screen.contains("@ N ≋"),
            "{screen}"
        );
        assert!(!screen.contains('☢'), "{screen}");
    });
    game.key('#').unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("현 위치   ▲ 3", "Here   ▲ 3")),
            "{screen}"
        );
    });
    let before = game.mission.world.elapsed_moves();
    game.replay("#~3").unwrap();
    assert_eq!(game.mission.world.elapsed_moves() - before, 100);
    assert!(game.mission.world.damage_taken() > 0);
}

/// Nobody stands in a harmful field when this wait begins. A vent two tiles
/// away then fills the survivor's square with toxic gas, which first hurts in
/// the fifth second. The wait must stop there and not at the next minute.
#[test]
fn a_wait_stops_when_a_vent_reaches_the_survivor() {
    // An imported pen without creatures. They make every wait check each
    // second, which would hide the fault.
    let mut game = super::mobility::leash::pen_with("vent", Start::default(), |raw| {
        raw["active_monsters"] = serde_json::json!([]);
    });
    let world = &mut game.mission.world;
    assert!(world.monsters().is_empty());
    let vent = Direction::ALL
        .into_iter()
        .find_map(|d| world.player().neighbor(d)?.neighbor(d))
        .unwrap();
    world.place_field(vent, "fd_gas_vent", 3).unwrap();
    assert!(!world.harmful_field(world.player()));
    game.replay("~3").unwrap();
    assert_eq!(game.mission.world.elapsed_moves(), 500);
    assert!(game.mission.world.damage_taken() > 0);
}

/// Show the selected tile's real fields beside the two fire commands.
/// The controls must remain reachable at minimum terminal size.
#[test]
fn fire_and_smoke_are_visible_in_the_site_menu() {
    let mut game = climate();
    game.replay("|3l.~1|3").unwrap();
    // A fire makes no smoke, so put some on the chosen square.
    let world = &mut game.mission.world;
    let target = world.player().neighbor(Direction::SouthEast).unwrap();
    world
        .add_field(target, crt_core::FieldKind::Smoke, 1)
        .unwrap();
    screens(&game, |lang, screen| {
        for label in [
            lang.text("L 점화", "L light fire"),
            lang.text("E 물로 끄기", "E douse with water"),
            lang.text("화염 1", "Fire 1"),
            lang.text("연기 1", "Smoke 1"),
        ] {
            assert!(screen.contains(label), "{screen}");
        }
    });
    game.replay("e.|3").unwrap();
    screens(&game, |lang, screen| {
        assert!(screen.contains(lang.text("연기 1", "Smoke 1")), "{screen}");
        assert!(!screen.contains(lang.text("화염 1", "Fire 1")), "{screen}");
    });
}

/// Keep both meter costs, the last reading and the exit on the smallest
/// screen. Reopen the panel after using the final charge in a real BN cell.
#[test]
fn weather_panel_keeps_the_last_reading_and_exit_visible() {
    let mut game = climate();
    let w = &mut game.mission.world;
    if !w.radiation_enabled() {
        w.enable_radiation(0).unwrap();
    }
    let data = w.map().catalog();
    w.give_starting_item(data.item_kind("geiger_off").unwrap())
        .unwrap();
    let cell = w
        .give_starting_item(data.item_kind("light_battery_cell").unwrap())
        .unwrap();
    w.set_initial_charge(cell, 2).unwrap();
    game.replay("#g").unwrap();
    // The action list offers the scans that the panel names, while there is
    // power for them.
    let scans = |game: &Session| {
        let (current, list) = Language::En.actions(game);
        current.then(|| list.into_iter().map(|(key, _)| key).collect::<String>())
    };
    assert_eq!(scans(&game).as_deref(), Some("gs"));
    screens(&game, |lang, screen| {
        for label in [
            lang.text("G 지면 S 몸", "G ground S body"),
            lang.text("지면 0 mSv/h", "Ground 0 mSv/h"),
            "+3h",
            lang.text("# / Esc 닫기", "# / Esc back"),
        ] {
            assert!(screen.contains(label), "{label}: {screen}");
        }
    });
    game.replay("s##").unwrap();
    assert_eq!(scans(&game), None);
    screens(&game, |lang, screen| {
        for label in [
            lang.text("몸 0 mSv", "Body 0 mSv"),
            lang.text("물품 0 mSv", "Items 0 mSv"),
            lang.text("측정기와 전력 필요", "Need a powered meter"),
        ] {
            assert!(screen.contains(label), "{label}: {screen}");
        }
    });
    assert_eq!(game.commands(), "#g##s#");
    assert_eq!(game.mission.world.elapsed_moves(), 200);
}

/// Follow the ordinary inventory and wait keys on a winter morning. The warm
/// feet must remain visible beside the colder torso at minimum terminal size.
#[test]
fn winter_boots_change_the_extremes_on_the_weather_screen() {
    let (data, maps) = populated_catalog();
    let start = Start {
        campaign: true,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        shelter_item: Some("boots_winter"),
        clock: crate::mission::ClockStart {
            day: Some(95),
            hour: Some(2),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    game.replay("w;12e~2#").unwrap();
    let clock = game.mission.world.elapsed_moves();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("최저 상체 36.0°C", "Min Torso 36.0°C")),
            "{screen}"
        );
        assert!(
            screen.contains(lang.text("최고 오른발 38.0°C", "Max R foot 38.0°C")),
            "{screen}"
        );
    });
    assert_eq!(game.mission.world.elapsed_moves(), clock);
}

/// The weather panel shows the current contact and remaining corrosion in
/// both languages. Reopening it cannot apply another second of acid damage.
#[test]
fn weather_explains_acid_and_corrosion_without_advancing_the_clock() {
    let mut game = climate();
    let here = game.mission.world.player();
    game.mission
        .world
        .add_field(here, FieldKind::Acid, 1)
        .unwrap();
    game.replay(".#").unwrap();
    let elapsed = game.mission.world.elapsed_moves();
    let damage = game.mission.world.damage_taken();
    for _ in 0..2 {
        screens(&game, |lang, screen| {
            for label in [
                lang.text("강산 1", "Acid 1"),
                lang.text("부식 2s", "Corrosion 2s"),
                lang.text("# / Esc 닫기", "# / Esc back"),
            ] {
                assert!(screen.contains(label), "{label}: {screen}");
            }
        });
        game.replay("##").unwrap();
    }
    assert_eq!(game.mission.world.elapsed_moves(), elapsed);
    assert_eq!(game.mission.world.damage_taken(), damage);
}

/// Start in the gas through the same hazard option as the CLI. Both
/// languages must identify it before and after reopening the weather panel.
#[test]
fn fungicidal_gas_has_its_own_name_and_symbol_after_reload() {
    let (data, maps) = populated_catalog();
    let start = Start {
        campaign: true,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        hazard: Some((FieldKind::FungicidalGas, 2)),
        ..Default::default()
    };
    let mut run = Session::new(start.build(data, Some(maps)).unwrap());
    for language in [Language::Ko, Language::En] {
        let map = sized_frame(&run, language, 80, 24);
        assert!(
            map.contains(language.text("# 8 살균 가스 2", "# 8 Fungicidal gas 2")),
            "{map}"
        );
    }
    run.key('#').unwrap();
    let bytes = crate::checkpoint::encode(data, &run).unwrap();
    let restored = crate::checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    for game in [&run, &restored] {
        screens(game, |lang, screen| {
            for label in [
                lang.text("현 위치   8 2", "Here   8 2"),
                lang.text("살균 가스", "Fungicidal gas"),
                lang.text("# / Esc 닫기", "# / Esc back"),
            ] {
                assert!(screen.contains(label), "{label}: {screen}");
            }
        });
        assert_eq!(game.mission.world.elapsed_moves(), 0);
    }
}

/// A dense cloud is visible beside the resident. Neither client may
/// reveal the radioactive field behind the cloud through remembered terrain.
#[test]
fn fungicidal_gas_hides_the_field_behind_it() {
    let mut run = climate();
    // Side shelter curtains are closed at start, so use the flashlight indoors.
    run.key('^').unwrap();
    let world = &mut run.mission.world;
    let cloud = past_the_resident(world);
    let behind = cloud.neighbor(Direction::East).unwrap();
    world.add_field(behind, FieldKind::NuclearGas, 1).unwrap();
    assert!(world.can_see(behind));
    world.add_field(cloud, FieldKind::FungicidalGas, 3).unwrap();
    assert!(!world.can_see(behind));
    #[cfg(feature = "graphics")]
    {
        assert_eq!(
            crate::view::graphical::hazard(world, cloud),
            Some((FieldKind::FungicidalGas, 3))
        );
        assert_eq!(crate::view::graphical::hazard(world, behind), None);
    }
    screens(&run, |_, screen| {
        assert!(
            screen.contains("@N8") || screen.contains("@ N 8"),
            "{screen}"
        );
        assert!(!screen.contains('☢'), "{screen}");
    });
}

/// Load the same BN outfit on both sides of the campaign upgrade.
/// The weather panel must report the actual exposure after reopening the save.
#[test]
fn fungal_import_preserves_the_campaign_respirator_rules_on_reload() {
    use crate::{checkpoint, mission::CampaignRules};

    let (data, maps) = populated_catalog();
    let raw = serde_json::json!({"turn":43200,"player":{
        "name":"Ara","str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,
        "worn":[{"typeid":"rebreather_on","charges":60},{"typeid":"hazmat_suit"}]
    }});
    let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
    for (rules, blocked) in [
        (CampaignRules::BookPractice, false),
        (CampaignRules::FungalInfection, true),
    ] {
        let mut game = imported_campaign(
            save.clone(),
            Start {
                campaign_rules: rules,
                hazard: Some((FieldKind::FungalHaze, 1)),
                ..Default::default()
            },
        );
        game.key('#').unwrap();
        let bytes = checkpoint::encode(data, &game).unwrap();
        let copy = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
        for run in [&game, &copy] {
            let w = &run.mission.world;
            assert_eq!(w.elapsed_moves(), 0);
            assert_eq!(w.field_exposure(FieldKind::FungalHaze), u8::from(!blocked));
            assert_eq!(w.worn_armor_ids().count(), if blocked { 2 } else { 1 });
            screens(run, |lang, screen| {
                let exposure = if blocked {
                    lang.text("균류 안개 차단", "Fungal haze blocked")
                } else {
                    lang.text("균류 안개 1", "Fungal haze 1")
                };
                assert!(screen.contains(exposure), "{screen}");
            });
        }
    }
}

/// The kinds of rule wave 1 on the smallest and on the usual screen. A gas
/// and a stain have a name in both languages, but only the gas is a warning.
/// The stain also never covers the thing that lies in it.
#[test]
fn new_fields_are_named_and_a_stain_hides_nothing() {
    let mut game = climate();
    // Side shelter curtains are closed at start, so use the flashlight indoors.
    game.key('^').unwrap();
    let world = &mut game.mission.world;
    let here = world.player();
    let bare = |world: &crt_core::World, p: Point| {
        world.can_see(p)
            && world.items_at(p).is_empty()
            && world.known_trap(p).is_none()
            && world
                .map()
                .at(p)
                .is_some_and(|cell| cell.terrain.symbol == '.' && cell.furniture.is_none())
    };
    let floor = Direction::ALL
        .into_iter()
        .filter_map(|dir| here.neighbor(dir))
        .find(|&p| bare(world, p))
        .expect("free floor beside the survivor");
    world.place_field(floor, "fd_blood", 1).unwrap();
    world.place_field(here, "fd_blood", 2).unwrap();
    let view = View {
        color: false,
        language: Language::En,
    };
    let mark = |world: &crt_core::World| view.field_marker(world, floor, true);
    assert_eq!(mark(world).as_deref(), Some("%"));
    assert_eq!(view.field_marker(world, floor, false), None);
    world.place_item_by_id(floor, "rock", 1).unwrap();
    assert_eq!(mark(world), None, "blood covers an item");
    screens(&game, |lang, screen| {
        assert!(!screen.contains(lang.text("핏자국", "Blood")), "{screen}");
    });
    game.key('#').unwrap();
    screens(&game, |lang, screen| {
        let label = lang.text("현 위치   % 핏자국 2", "Here   % Blood 2");
        assert!(screen.contains(label), "{screen}");
    });
    game.key('#').unwrap();
    let world = &mut game.mission.world;
    world.place_field(here, "fd_tear_gas", 2).unwrap();
    world.place_field(floor, "fd_tear_gas", 1).unwrap();
    assert_eq!(mark(world).as_deref(), Some("8"));
    screens(&game, |lang, screen| {
        let label = lang.text("# 8 최루 가스 2", "# 8 Tear gas 2");
        assert!(screen.contains(label), "{screen}");
    });
    // The same facts without a screen, for a client that sends commands only.
    let shown = Snapshot::new(&game, Status::default(), Language::En);
    let hud = serde_json::to_string(&shown).unwrap();
    assert!(hud.contains("fd_tear_gas"));
}

const THUNDER: (&str, &str) = (
    "멀리서 천둥소리가 들립니다.",
    "You hear a distant rumble of thunder.",
);
const LIGHTNING: (&str, &str) = (
    "번개가 번쩍이며 주위를 밝힙니다!",
    "A flash of lightning illuminates your surroundings!",
);

/// Crafting and lists report in their own words and leave no plain outcome.
/// In the storm of seed 42, repeat each until it thunders or flashes. The row
/// under the map must still tell of it: behind the report when that uses the
/// same row, else in full. A reload keeps the row, and an action that takes no
/// time clears it. A zombie that walks into view far away stops the craft, as in
/// BN `game::mon_info_update`: go on with it, for only the storm matters here.
#[test]
fn an_action_with_its_own_report_still_tells_of_the_storm() {
    let event = |game: &Session, lang| {
        let data = serde_json::to_value(Snapshot::new(game, Status::default(), lang)).unwrap();
        data["hud"]["event"].as_str().unwrap().trim().to_owned()
    };
    let mut storm = campaign(None);
    storm.replay("~3~3~3~1").unwrap();
    for (keys, shares_row) in [("+/pointy_stick.*13.", true), ("{test-list:0:e}", false)] {
        let mut game = Session::new(storm.mission.clone());
        let before = game.mission.world.storm_report().unwrap();
        let mut after = before;
        for _ in 0..300 {
            let paused = game.mission.world.current_craft().is_some();
            game.replay(if paused { "+>" } else { keys }).unwrap();
            after = game.mission.world.storm_report().unwrap();
            if after != before {
                break;
            }
        }
        assert_ne!(after, before, "{keys}");
        assert_eq!(game.mission.last, None, "{keys}");
        let (line, note) = if after.lightning != before.lightning {
            (LIGHTNING, ("번개!", "Lightning!"))
        } else {
            (THUNDER, ("천둥!", "Thunder!"))
        };
        let told = if shares_row { note } else { line };
        shows(&game, &[told]);
        for lang in [Language::Ko, Language::En] {
            let text = event(&game, lang);
            let told = lang.text(told.0, told.1);
            assert!(text.ends_with(told), "{keys}: {text}");
            assert_eq!(text != told, shares_row, "{keys}: {text}");
        }
        let (data, maps) = populated_catalog();
        let bytes = crate::checkpoint::encode(data, &game).unwrap();
        let loaded = crate::checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
        for lang in [Language::Ko, Language::En] {
            assert_eq!(event(&loaded, lang), event(&game, lang), "{keys}");
        }
        game.replay("{test-list:0:t}").unwrap();
        for lang in [Language::Ko, Language::En] {
            let text = event(&game, lang);
            for (ko, en) in [line, note] {
                assert!(!text.contains(lang.text(ko, en)), "{keys}: {text}");
            }
        }
    }
}

/// Pour six liquids under the survivor and on the tile to the north. Their
/// names fill more than one row of the small screen. Every name must be there
/// in full in the weather panel and in the site menu, and the way out of both
/// must stay visible. With more kinds than fit, the last row must count the
/// missing ones.
#[test]
fn many_fields_on_one_square_are_all_accounted_for() {
    const LIQUIDS: [FieldKind; 6] = [
        FieldKind::Alcohol,
        FieldKind::AlcoholStrong,
        FieldKind::Oil,
        FieldKind::CookingOil,
        FieldKind::Chemical,
        FieldKind::Condiment,
    ];
    let mut game = climate();
    let here = game.mission.world.player();
    let north = here.neighbor(Direction::North).unwrap();
    let pour = |game: &mut Session, kinds: &[FieldKind]| {
        for (kind, at) in kinds.iter().flat_map(|k| [(k, here), (k, north)]) {
            let world = &mut game.mission.world;
            world.place_field(at, kind.id(), 1).unwrap();
        }
    };
    let panels = [
        ("#", ("# / Esc 닫기", "# / Esc back")),
        ("|8", ("| / Esc 닫기", "| / Esc back")),
    ];
    pour(&mut game, &LIQUIDS);
    for (open, exit) in panels {
        game.replay(open).unwrap();
        screens(&game, |lang, screen| {
            for kind in LIQUIDS {
                let name = format!("{} 1", lang.field_name(kind));
                assert!(screen.contains(&name), "{name}: {screen}");
            }
            assert!(screen.contains(lang.text(exit.0, exit.1)), "{screen}");
        });
        game.replay(&open[..1]).unwrap();
    }
    let spills: Vec<_> = FieldKind::ALL
        .iter()
        .copied()
        .filter(|kind| !kind.classic())
        .collect();
    pour(&mut game, &spills);
    for (open, exit) in panels {
        game.replay(open).unwrap();
        screens(&game, |lang, screen| {
            let named = |kind: &&FieldKind| {
                let name = format!(" {} 1", lang.field_name(**kind));
                screen.contains(&name)
            };
            let shown = spills.iter().filter(named).count();
            let rest = format!("  +{}", spills.len() - shown);
            assert!(shown > 1 && screen.contains(&rest), "{rest}: {screen}");
            assert!(!screen.contains('…'), "{screen}");
            assert!(screen.contains(lang.text(exit.0, exit.1)), "{screen}");
        });
        game.replay(&open[..1]).unwrap();
    }
}

/// Rows break between names. The last row counts what does not fit, and one
/// row is the least. A single name that is too wide is left to the caller.
#[test]
fn field_rows_never_cut_a_name() {
    use crate::view::weather::field_rows;
    let names: Vec<_> = ["~ Oil 3", "~ Fuel 1", "~ Sewage 2", "~ Tea 1"]
        .map(str::to_owned)
        .into();
    let rows = |width, limit| field_rows("Here   ", &names, width, limit);
    assert_eq!(
        rows(80, 3),
        ["Here   ~ Oil 3  ~ Fuel 1  ~ Sewage 2  ~ Tea 1"]
    );
    assert_eq!(
        rows(26, 3),
        ["Here   ~ Oil 3  ~ Fuel 1", "       ~ Sewage 2  ~ Tea 1"]
    );
    for limit in [0, 1] {
        assert_eq!(rows(28, limit), ["Here   ~ Oil 3  ~ Fuel 1  +2"]);
        assert_eq!(rows(27, limit), ["Here   ~ Oil 3  +3"]);
    }
    assert_eq!(rows(20, 2), ["Here   ~ Oil 3", "       ~ Fuel 1  +2"]);
    assert_eq!(field_rows("", &names[..1], 3, 1), ["~ Oil 3"]);
}

/// The seed 42 valley has a thunderstorm nine hours after the start. Wait for
/// a rumble, then for a flash. The line under the map must name the later one
/// at both sizes, reach a client that reads only data, and go with the next
/// action. A campaign of an earlier release stays silent.
#[test]
fn the_action_line_tells_of_thunder_and_lightning() {
    let silent = |game: &Session| {
        screens(game, |lang, screen| {
            for (ko, en) in [THUNDER, LIGHTNING] {
                assert!(!screen.contains(lang.text(ko, en)), "{screen}");
            }
        });
    };
    let told = |game: &Session, (ko, en): (&str, &str)| {
        shows(game, &[(ko, en)]);
        for lang in [Language::Ko, Language::En] {
            let data = serde_json::to_value(Snapshot::new(game, Status::default(), lang)).unwrap();
            let event = data["hud"]["event"].as_str().unwrap();
            assert_eq!(event.trim(), lang.text(ko, en));
        }
    };
    let mut game = campaign(None);
    silent(&game);
    game.replay("~3~3~3~1").unwrap();
    told(&game, THUNDER);
    game.replay("~3").unwrap();
    told(&game, LIGHTNING);
    game.replay(".").unwrap();
    silent(&game);

    let (data, maps) = populated_catalog();
    for rules in [
        CampaignRules::DeathBlasts,
        CampaignRules::Wave(crt_core::Wave::of_release("0.207.0").unwrap()),
    ] {
        let start = Start {
            campaign: true,
            campaign_rules: rules,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        };
        let mut old = Session::new(start.build(data, Some(maps)).unwrap());
        old.replay("~3~3~3~1").unwrap();
        assert_eq!(old.mission.world.weather().unwrap().id, "lightning");
        assert_eq!(old.mission.world.storm_report(), None);
        silent(&old);
    }
}

/// Walk out of the shelter into a snowstorm. The weather screen shows how wet
/// the survivor got, at the minimum size and in both languages.
#[test]
fn a_snowstorm_shows_on_the_weather_screen() {
    let (data, maps) = populated_catalog();
    let start = Start {
        campaign: true,
        campaign_rules: crate::mission::CampaignRules::pinned(),
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        clock: crate::mission::ClockStart {
            day: Some(90),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    game.replay("g>>~1#").unwrap();
    shows(&game, &[("눈보라", "Snowstorm"), ("젖음 0%", "Wet 0%")]);
    game.replay("#~1#").unwrap();
    shows(&game, &[("눈보라", "Snowstorm"), ("젖음 29%", "Wet 29%")]);
}
