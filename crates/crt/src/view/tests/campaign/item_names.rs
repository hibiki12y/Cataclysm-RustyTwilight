//! Items that a BN save tells apart from others of their type.
use super::mobility::leash::{pen_with, reload};
use super::*;
use serde_json::json;

/// A pen without animals and with a survivor who carries a hammer of each
/// sort and a conjured knife.
fn hammers(name: &str) -> Session<'static> {
    hammers_and(name, |_| ())
}

fn hammers_and(name: &str, more: impl FnOnce(&mut serde_json::Value)) -> Session<'static> {
    pen_with(name, Start::default(), |save| {
        save["active_monsters"] = json!([]);
        save["player"]["inv"] = json!([
            {"typeid":"hammer","item_vars":{"item_label":"Ada"}},
            {"typeid":"hammer"},
            {"typeid":"hammer","item_vars":{"item_note":"Lent by Bo"}},
            {"typeid":"knife_combat","item_tags":["ETHEREAL_ITEM"],"item_vars":{"ethereal":"30"}},
        ]);
        more(save);
    })
}

fn id_of(s: &Session, kind: &str, nth: usize) -> u64 {
    let w = &s.mission.world;
    let mut found = w.instances().filter(|it| w.item_id(it.kind) == kind);
    found.nth(nth).unwrap().id
}

/// BN writes a label in place of the name, stars around the name of an item
/// with a note, and the time left behind a conjured one. Open the carried
/// list and the inventory: each sort of hammer must look different, and the
/// note itself stands with the selected item.
#[test]
fn a_label_a_note_and_the_time_left_show_in_the_lists() {
    let mut s = hammers("names");
    let noted = id_of(&s, "hammer", 2);
    s.key(';').unwrap();
    shows(
        &s,
        &[("Ada", "Ada"), ("*hammer*", "*hammer*"), ("(30s)", "(30s)")],
    );
    s.key(';').unwrap();
    s.key('i').unwrap();
    // The smallest screen has no room for the knife here.
    shows(&s, &[("Ada", "Ada"), ("*hammer*", "*hammer*")]);
    s.key('i').unwrap();
    s.replay(&format!(";{noted}")).unwrap();
    shows(&s, &[("메모: Lent by Bo", "Note: Lent by Bo")]);
}

/// A search has to find what the player reads in the list. The labelled
/// hammer shows no other name than "Ada", so search for that in the pack and
/// on the ground. The name of the type still finds it with the others, and
/// the order by name puts it where its label belongs.
#[test]
fn a_search_finds_an_item_by_its_label() {
    let mut s = hammers("search");
    let ada = id_of(&s, "hammer", 0);
    let found = |s: &Session| -> Vec<_> {
        let rows = s.menu.rows(&s.mission.world, s.mode);
        rows.iter().map(|it| it.id).collect()
    };
    s.replay(";/Ada.").unwrap();
    assert_eq!(found(&s), [ada]);
    shows(&s, &[("Ada", "Ada")]);
    s.replay("/hammer.").unwrap();
    assert_eq!(found(&s), [0, 1, 2].map(|nth| id_of(&s, "hammer", nth)));
    s.replay("/.t").unwrap();
    assert_eq!(found(&s)[0], ada);
    s.cancel();
    s.replay(&format!(";{ada}.,/ada.")).unwrap();
    assert_eq!(found(&s), [ada]);
}

/// Put three hammers on the ground and take them back one by one. The report
/// below the map has to tell them apart as the lists do, also after a reload.
#[test]
fn the_report_of_a_pickup_shows_the_label() {
    let mut s = hammers("pickup");
    let ids = [0, 1, 2].map(|nth| id_of(&s, "hammer", nth));
    for id in ids {
        s.replay(&format!(";{id}.")).unwrap();
    }
    for (id, name) in ids.into_iter().zip(["Ada", "hammer", "*hammer*"]) {
        s.replay(&format!(",{id}.")).unwrap();
        let report = format!(" {name} × 1");
        shows(&s, &[(report.as_str(), report.as_str())]);
        s = reload(&s);
        shows(&s, &[(report.as_str(), report.as_str())]);
    }
}

/// What: the report of a labelled pack has its label and all its nails. Why:
/// a pack is one object here, so the label would take only one nail from the
/// total and leave the others as plain ones. How: drop a pack of seven with a
/// label, take it back and read the line below the map.
#[test]
fn the_report_of_a_labelled_pack_counts_its_nails() {
    let mut s = hammers_and("nails", |save| {
        let nails = json!({"typeid":"nail","charges":7,"item_vars":{"item_label":"Cy"}});
        save["player"]["inv"].as_array_mut().unwrap().push(nails);
    });
    let id = id_of(&s, "nail", 0);
    s.replay(&format!(";{id}.")).unwrap();
    s.replay(&format!(",{id}.")).unwrap();
    shows(&s, &[(" Cy × 7", " Cy × 7")]);
}

/// The map names the gun in the hands beside its rounds. Wield a labelled
/// shotgun: the label has to stand there and not the type.
#[test]
fn the_map_shows_the_label_of_the_gun_in_the_hands() {
    let mut s = hammers_and("gun", |save| {
        let gun = json!({"typeid":"mossberg_500","item_vars":{"item_label":"Bea"}});
        save["player"]["inv"].as_array_mut().unwrap().push(gun);
    });
    let gun = id_of(&s, "mossberg_500", 0);
    s.replay(&format!(";{gun}e")).unwrap();
    s.key('.').unwrap();
    assert_eq!(s.mission.world.weapon_instance(), Some(gun));
    shows(&s, &[("Bea 0/", "Bea 0/")]);
}

/// The trader refuses more items than one line can name. A small screen must
/// still show the number of each, and the goods below them.
#[test]
fn a_long_list_of_refused_items_is_complete() {
    let mut s = hammers_and("refused", |save| {
        let more = (0..14)
            .map(|n| json!({"typeid":"knife_combat","item_vars":{"item_label":n.to_string()}}));
        save["player"]["inv"].as_array_mut().unwrap().extend(more);
    });
    let w = &mut s.mission.world;
    let east = w.player().neighbor(crt_core::Direction::East).unwrap();
    w.spawn_npc("NPC_homeless_broker", east).unwrap();
    // The first combat knife of the save has no label.
    let knives: Vec<_> = (1..15).map(|nth| id_of(&s, "knife_combat", nth)).collect();
    let plain = id_of(&s, "hammer", 1);
    s.replay("\"s").unwrap();
    screens(&s, |_, screen| {
        let named: Vec<_> = screen.split_whitespace().collect();
        for id in &knives {
            assert!(named.contains(&&*format!("#{id}")), "#{id} {screen}");
        }
        assert!(screen.contains(&format!("#{plain} ×1  hammer")), "{screen}");
    });
}

/// A label can hold signs that turn the direction of writing. One of them
/// would reverse the rest of the row on a terminal, so no screen may hold it.
#[test]
fn a_label_cannot_turn_the_direction_of_a_row() {
    let mut s = hammers_and("direction", |save| {
        save["player"]["inv"][0]["item_vars"]["item_label"] = json!("RTL \u{202e}abc");
    });
    for key in [';', 'i'] {
        s.key(key).unwrap();
        shows(&s, &[("RTL abc", "RTL abc")]);
        s.cancel();
    }
}

/// A neighbor buys the plain hammer only. The list must say which items of
/// the pack it leaves out for their own label or note, and the plain one is
/// not among them.
#[test]
fn the_sale_list_names_the_items_it_refuses() {
    let mut s = hammers("sale");
    let w = &mut s.mission.world;
    let east = w.player().neighbor(crt_core::Direction::East).unwrap();
    w.spawn_npc("NPC_homeless_broker", east).unwrap();
    let ids = [0, 1, 2].map(|nth| id_of(&s, "hammer", nth));
    s.replay("\"s").unwrap();
    screens(&s, |lang, screen| {
        let reason = lang.text("고유 정보가 있어 못 팖", "Not sold, own label or data");
        let row = screen.lines().find(|row| row.contains(reason));
        let row = row.unwrap_or_else(|| panic!("{screen}"));
        let named = ids.map(|id| row.contains(&format!("#{id}")));
        assert_eq!(named, [true, false, true], "{screen}");
        assert!(
            screen.contains(&format!("#{} ×1  hammer", ids[1])),
            "{screen}"
        );
    });
}

/// The knife ends within one long wait. The line below the map must name it
/// then, also after a reload, and not after the next step.
#[test]
fn a_conjured_item_does_not_vanish_silently() {
    let mut s = hammers("vanished");
    let gone = [("combat knife 사라짐", "combat knife vanished")];
    let silent = |s: &Session| {
        screens(s, |lang, screen| {
            assert!(
                !screen.contains(lang.text("사라짐", "vanished")),
                "{screen}"
            );
        });
    };
    silent(&s);
    s.replay("~1").unwrap();
    shows(&s, &gone);
    let mut s = reload(&s);
    shows(&s, &gone);
    s.key('.').unwrap();
    silent(&s);
}

/// Some actions report in their own words and leave no plain outcome: a wait
/// that an enemy ends, an action of a list, and crafting. Do each in the last
/// second of the knife, the wait with a zombie four squares away. The line
/// below the map must name the knife behind that report, or in place of the
/// key hints when the report stands on the row above. A reload keeps the
/// line, and the next step clears it.
#[test]
fn an_action_with_its_own_report_still_names_a_vanished_item() {
    let gone = ("combat knife 사라짐", "combat knife vanished");
    for (keys, report) in [
        (
            "~#",
            ("대기 중단: 적이 가까이", "Wait stopped: an enemy is"),
        ),
        ("{test-list:0:e}", ("기다렸습니다.", "You wait.")),
        ("+/pointy_stick..", ("제작 완료", "Crafted")),
    ] {
        let mut s = hammers_and("report", |save| {
            let pack = &mut save["player"]["inv"];
            pack[3]["item_vars"]["ethereal"] = json!("1");
            let more = ["knife_butcher", "stick"].map(|id| json!({ "typeid": id }));
            pack.as_array_mut().unwrap().extend(more);
            if keys == "~#" {
                save["active_monsters"] =
                    json!([{"typeid":"mon_zombie","pos_abs":[6,2,0],"hp":80,"friendly":0}]);
            }
        });
        assert!(s.mission.world.faded_items().is_empty(), "{keys}");
        s.replay(keys).unwrap();
        assert_eq!(s.mission.last, None, "{keys}");
        shows(&s, &[gone, report]);
        let mut s = reload(&s);
        shows(&s, &[gone, report]);
        s.cancel();
        s.key('.').unwrap();
        screens(&s, |lang, screen| {
            assert!(
                !screen.contains(lang.text("사라짐", "vanished")),
                "{screen}"
            );
        });
    }
}

/// BN writes "sawn-off" for a short barrel and "pistol" for a short stock
/// before the name of the gun. Import a save with such guns and read the
/// carried list and the inventory: a label replaces the name of the type, and
/// the two words stay before it.
#[test]
fn a_sawn_gun_is_named_as_bn_does() {
    let mut s = hammers_and("sawn", |save| {
        let gun = |parts: &[&str], vars| {
            let parts: Vec<_> = parts.iter().map(|id| json!({"typeid": id})).collect();
            json!({"typeid":"shotgun_d","contents":{"items":parts},"item_vars":vars})
        };
        save["player"]["inv"] = json!([
            gun(&["stock_small", "barrel_small"], json!({})),
            gun(&["barrel_small"], json!({"item_label":"Bess"})),
        ]);
    });
    let id = id_of(&s, "shotgun_d", 0);
    for (language, name) in [
        (Language::Ko, "총열 자른 개머리 자른 총"),
        (Language::En, "sawn-off pistol gun"),
    ] {
        let view = View {
            language,
            color: false,
        };
        let item = view.own_name(&s.mission.world, id, language.text("총", "gun"));
        assert_eq!(item.fit(80), name);
    }
    let labelled = id_of(&s, "shotgun_d", 1);
    let view = View {
        language: Language::En,
        color: false,
    };
    let item = view.own_name(&s.mission.world, labelled, "gun");
    assert_eq!(item.fit(80), "sawn-off Bess");
    // The smallest screen cuts the long name after the first words.
    s.key(';').unwrap();
    shows(&s, &[("총열 자른 ", "sawn-off "), ("Bess", "Bess")]);
    s.key(';').unwrap();
    s.key('i').unwrap();
    shows(&s, &[("총열 자른 ", "sawn-off ")]);
}

/// BN puts what fire has done before the name of an item: "badly burnt" from
/// one point for each 125 ml of a large thing, "burnt" for less and for small
/// things. Import damaged items and read the pack in both languages, also
/// after a reload.
#[test]
fn a_burnt_item_says_so_before_its_name() {
    let mut s = hammers_and("burnt", |save| {
        save["player"]["inv"] = json!([
            {"typeid":"hammer","burnt":99,"item_vars":{"item_label":"Ada"}},
            {"typeid":"2x4","burnt":35},
            {"typeid":"2x4","burnt":36},
        ]);
    });
    for _ in 0..2 {
        s.key(';').unwrap();
        shows(
            &s,
            &[
                ("탄 Ada", "burnt Ada"),
                ("탄 plank", "burnt plank"),
                ("심하게 탄 plank", "badly burnt plank"),
            ],
        );
        s.key(';').unwrap();
        s = reload(&s);
    }
}

/// BN lists the recipes of a file only for a reader that has power and is in
/// reach. Carry a charged and a flat e-ink tablet with one file each: only the
/// recipe of the charged one is in the craft list, before and after a reload.
/// Put that tablet down and walk away, and the recipe leaves the list.
#[test]
fn the_craft_list_follows_the_reader_of_a_recipe() {
    let tablet = |charges: u32, recipe: &str| {
        let list = format!(r#"[{{"id":"{recipe}","skill_level":0}}]"#);
        json!({"typeid":"eink_tablet_pc","charges":charges,"contents":{"items":[
            {"typeid":"digital_3d_printing_guide","item_vars":{"DIGITAL_RECIPES":list}}]}})
    };
    let mut s = hammers_and("reader", |save| {
        let pack = save["player"]["inv"].as_array_mut().unwrap();
        pack.push(tablet(100, "3d_printer_basic"));
        pack.push(tablet(0, "alloy_plate"));
    });
    let listed = |s: &Session, id: &str| {
        let rows = s.crafting.rows(&s.mission);
        rows.iter().any(|r| r.id == id)
    };
    assert!(listed(&s, "3d_printer_basic") && !listed(&s, "alloy_plate"));
    s.replay("+/3d_printer_basic.").unwrap();
    shows(&s, &[("[책] 3D printer", "[B] 3D printer")]);
    s.cancel();
    s = reload(&s);
    assert!(listed(&s, "3d_printer_basic"));
    let reader = id_of(&s, "eink_tablet_pc", 0);
    s.replay(&format!(";{reader}.")).unwrap();
    assert!(
        listed(&s, "3d_printer_basic"),
        "BN counts a reader underfoot"
    );
    for _ in 0..3 {
        s.mission
            .world
            .apply(crt_core::Action::Step(Direction::South));
    }
    assert!(!listed(&s, "3d_printer_basic"));
}

/// A set trap tells how long it still waits, in hours and minutes rounded up.
/// How: set one into the water beside the survivor of an imported game, open
/// the list of the ground, wait until the last second and then to the end.
#[test]
fn a_set_fish_trap_shows_the_time_it_has_left() {
    let (data, _) = populated_catalog();
    let dir = std::env::temp_dir().join(format!("crt-trap-{}", std::process::id()));
    let maps = dir.join("maps/0.0.0");
    std::fs::create_dir_all(&maps).unwrap();
    let path = dir.join("test.sav");
    let save = json!({"turn":43200,"player":{
        "name":"Explorer","abs_pos":[2,2,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
        "stamina":8000,"worn":[{"typeid":"backpack"}],
        "inv":[{"typeid":"fish_trap","charges":20}]},
        "active_monsters":[]});
    std::fs::write(&path, format!("# version 30\n{save}")).unwrap();
    let map = json!([{"version":30,"coordinates":[0,0,0],
        "terrain":[["t_floor",36],["t_water_dp",108]]}]);
    std::fs::write(maps.join("0.0.0.map"), map.to_string()).unwrap();
    let input = crt_core::BnSave::load_world(&path, data);
    std::fs::remove_dir_all(dir).unwrap();
    let mut s = imported_campaign(input.unwrap(), Start::default());
    let trap = id_of(&s, "fish_trap", 0);
    let world = &mut s.mission.world;
    let offer = world
        .nearby_offers()
        .into_iter()
        .find(|offer| offer.job.id == "set_fish_trap" && offer.plan.is_ok())
        .unwrap();
    let order = crt_core::work::Order {
        answer: crt_core::work::Answer::Amount(20),
        ..offer.order
    };
    world.start_work("set_fish_trap", order, 100_000).unwrap();
    assert!(world.fish_trap_left(trap).is_some());
    s.key(',').unwrap();
    shows(&s, &[("(3:01)", "(3:01)")]);
    let left = s.mission.world.fish_trap_left(trap).unwrap();
    s.mission.world.advance_time(left as u32 - 100).unwrap();
    shows(&s, &[("(0:01)", "(0:01)")]);
    s.mission.world.advance_time(100).unwrap();
    screens(&s, |_, screen| {
        assert!(!screen.contains("(0:0"), "{screen}")
    });
}

/// A canvas sack with a hammer, a zipper bag around a screwdriver and a
/// bottle of water, built on the floor at `at`: 1654 g and 1900 ml.
pub(super) fn filled_sack(w: &mut crt_core::World, at: crt_core::Point) -> u64 {
    let [sack, hammer, zipper, driver, bottle] = [
        "bag_canvas",
        "hammer",
        "bag_zipper",
        "screwdriver",
        "bottle_plastic",
    ]
    .map(|id| w.place_single_by_id(at, id).unwrap());
    let (data, _) = populated_catalog();
    let water = data.item_kind("water_clean").unwrap();
    w.place_liquid(bottle, water, 2).unwrap();
    w.put_in(driver, zipper).unwrap();
    for child in [hammer, zipper, bottle] {
        w.put_in(child, sack).unwrap();
    }
    sack
}

/// A filled sack cannot be sold. The list says so on a line of its own that
/// names the sack alone, beside the line for labelled items, and the plain
/// hammer is still a row on the smallest screen.
#[test]
fn the_sale_list_says_which_items_still_hold_something() {
    let mut s = hammers("contents");
    let w = &mut s.mission.world;
    let east = w.player().neighbor(crt_core::Direction::East).unwrap();
    w.spawn_npc("NPC_homeless_broker", east).unwrap();
    let south = w.player().neighbor(crt_core::Direction::South).unwrap();
    let sack = filled_sack(w, south);
    w.apply(crt_core::Action::Pickup(sack));
    assert_eq!(w.instance(sack).unwrap().position, None);
    let ids = [0, 1, 2].map(|nth| id_of(&s, "hammer", nth));
    s.replay("\"s").unwrap();
    screens(&s, |lang, screen| {
        let line = |reason: &str| {
            let row = screen.lines().find(|row| row.contains(reason));
            row.unwrap_or_else(|| panic!("{screen}")).to_owned()
        };
        let own = line(lang.text("고유 정보가 있어 못 팖", "Not sold, own label or data"));
        let named = [ids[0], ids[1], ids[2], sack].map(|id| own.contains(&format!("#{id}")));
        assert_eq!(named, [true, false, true, false], "{screen}");
        assert!(
            screen.contains(&format!("#{} ×1  hammer", ids[1])),
            "{screen}"
        );
        // Under items-nested-storage-use, a filled sack is sold with its contents.
        let sack_row = screen
            .lines()
            .find(|row| row.contains(&format!("#{sack} ×1")))
            .unwrap_or_else(|| panic!("{screen}"));
        assert!(
            sack_row.contains(lang.text("내용물 4개", "4 items")),
            "{screen}"
        );
    });
}

/// A sack that is sold with its contents is a row of the sale list, and the
/// row says how many items go with it.
#[test]
fn the_sale_row_of_a_filled_sack_says_what_goes_with_it() {
    let mut s = hammers("sale-row");
    let w = &mut s.mission.world;
    let east = w.player().neighbor(crt_core::Direction::East).unwrap();
    w.spawn_npc("NPC_homeless_broker", east).unwrap();
    let south = w.player().neighbor(crt_core::Direction::South).unwrap();
    let sack = w.place_single_by_id(south, "bag_canvas").unwrap();
    let hammer = w.place_single_by_id(south, "hammer").unwrap();
    w.put_in(hammer, sack).unwrap();
    w.apply(crt_core::Action::Pickup(sack));
    s.replay("\"s").unwrap();
    screens(&s, |lang, screen| {
        let row = screen
            .lines()
            .find(|row| row.contains(&format!("#{sack} ×1")));
        let row = row.unwrap_or_else(|| panic!("{screen}"));
        assert!(row.contains(lang.text("내용물 1개", "1 items")), "{screen}");
    });
}

/// What: the lines about an item name it in Korean. Why: the log keeps its
/// Korean text, and these lines had the English name for a player without
/// language files. How: let each function that writes such a line speak about
/// a hammer or a canvas sack and read the Korean text.
#[test]
fn every_line_about_an_item_has_its_korean_name() {
    use crate::view::{artifacts, bombs, containers, devices, needs, toolmods, unfinished, uses};
    use crt_core::{character::UnfinishedCraft, DoseDenial, DoseNote, Item};

    // The flashlight only lends its use to the line about a lit bomb.
    let mut s = hammers_and("korean-lines", |save| {
        let carried = save["player"]["inv"].as_array_mut().unwrap();
        carried.push(json!({"typeid": "flashlight"}));
    });
    let world = &mut s.mission.world;
    let south = world.player().neighbor(crt_core::Direction::South).unwrap();
    let sack = world.place_single_by_id(south, "bag_canvas").unwrap();
    let hammer = id_of(&s, "hammer", 1);
    let world = &s.mission.world;
    let kind: Item = world.instance(hammer).unwrap().kind;
    let ko = Language::Ko;
    let nest = |floor| crt_core::NestReport {
        container: sack,
        items: vec![(hammer, kind, floor)],
        moves: 100,
    };
    let unfinished = UnfinishedCraft {
        recipe: "hammer".into(),
        batch: 1,
        counter: 0,
        failure: None,
        needed: Default::default(),
        parts: Vec::new(),
        tools: Vec::new(),
        prepaid: false,
    };
    let toolmod = crt_core::ToolModReport {
        tool: kind,
        part: kind,
        job: crt_core::ToolModJob::Remove,
        lost_charge: 0,
        dropped: true,
    };
    let artifact = crt_core::ArtifactNote {
        ko: "{}",
        en: "{}",
        item: Some(kind),
    };
    let lit = crt_core::ItemUse {
        kind,
        ..world.item_uses().remove(0)
    };
    let message = |it: crate::messages::Message| it.text(ko).to_owned();
    let lines = [
        message(containers::stowed(world, &nest(false))),
        message(containers::taken(world, &nest(false), false)),
        message(containers::taken(world, &nest(true), false)),
        message(toolmods::done(world, &toolmod)),
        message(unfinished::taken_apart(world, &unfinished)),
        devices::refused(world, hammer, crt_core::DeviceDenial::NoRoom).0,
        needs::dose_denial_words(ko, world, kind, DoseDenial::Tool(kind)),
        uses::note_words(ko, world, DoseNote::FinishedSmoke(kind)),
        artifacts::note_words(ko, world, artifact),
        bombs::ticking(world, &lit),
    ];
    let named = |line: &String| line.contains("망치") && !line.contains("hammer");
    let wrong: Vec<_> = lines.iter().filter(|line| !named(line)).collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
    let emptied = message(containers::taken(world, &nest(false), true));
    assert!(emptied.contains("마대자루"), "{emptied}");
}

/// What: the lines about a creature name it in Korean. Why: only twelve
/// species had a Korean name for a player without language files. How: let the
/// functions that write such a line speak about a species that is not one of
/// them and read the Korean text.
#[test]
fn every_line_about_a_creature_has_its_korean_name() {
    use crt_core::{CarrierOutcome, CarrierReport, DeviceLine, FriendMove, FriendNews, WorldNews};

    let s = hammers("korean-creatures");
    let world = &s.mission.world;
    let data = world.map().catalog();
    let id = "mon_zombie_child".to_owned();
    let en = Language::En.monster_name_by_id(data, &id);
    let ko = crate::translate::Tongue::bundled_korean().monster_name_by_id(data, &id);
    assert_ne!(en, ko);
    let friend = FriendNews {
        id: id.clone(),
        name: None,
        how: FriendMove::Displaced,
    };
    let caught = CarrierReport {
        outcome: CarrierOutcome::Caught,
        item: id_of(&s, "hammer", 1),
        creature: en.to_owned(),
        moves: 100,
    };
    let lines = [
        crate::view::news::line(data, &WorldNews::PhantomHit(id.clone()), &str::to_owned),
        crate::view::news::line(data, &WorldNews::Friend(friend), &str::to_owned),
        crate::view::devices::acted(world, &[DeviceLine::GooTakes(id.clone())]),
        Some(crate::view::uses::carried(world, &caught)),
    ];
    for line in lines {
        let line = line.unwrap();
        let text = line.text(Language::Ko);
        assert!(text.contains(ko) && !text.contains(en), "{text}");
        assert!(line.text(Language::En).contains(en));
    }
}

/// One-sided worn armor displays its side (`(left)`/`(right)`, `(왼쪽)`/`(오른쪽)`)
/// in `own_name`, `Inventory`, `Multidrop`, and `Sort Armor`, while unworn copies
/// of the same type do not.
#[test]
fn one_sided_worn_items_show_their_side_in_lists() {
    let mut s = hammers_and("worn-side", |save| {
        save["player"]["worn"] = json!([
            {"typeid":"wristwatch"},
            {"typeid":"shield_buckler","item_vars":{"lateral":"2"}},
        ]);
        save["player"]["inv"] = json!([
            {"typeid":"wristwatch"},
        ]);
    });
    let worn_watch = s
        .mission
        .world
        .worn_armor_ids()
        .find(|&id| {
            s.mission
                .world
                .instance(id)
                .is_some_and(|it| s.mission.world.item_id(it.kind) == "wristwatch")
        })
        .expect("worn wristwatch");
    let bag_watch = s
        .mission
        .world
        .instances()
        .find(|it| s.mission.world.item_id(it.kind) == "wristwatch" && it.id != worn_watch)
        .expect("carried wristwatch")
        .id;
    let worn_shield = s.mission.world.shield_instance().expect("worn buckler");
    for (lang, left, right) in [
        (Language::Ko, " (왼쪽)", " (오른쪽)"),
        (Language::En, " (left)", " (right)"),
    ] {
        let view = View {
            language: lang,
            color: false,
        };
        let worn_name = view
            .own_name(&s.mission.world, worn_watch, "watch")
            .to_string();
        let bag_name = view
            .own_name(&s.mission.world, bag_watch, "watch")
            .to_string();
        let shield_name = view
            .own_name(&s.mission.world, worn_shield, "buckler")
            .to_string();
        assert!(worn_name.ends_with(left), "{worn_name}");
        assert!(
            !bag_name.contains(left) && !bag_name.contains(right),
            "{bag_name}"
        );
        assert!(shield_name.ends_with(right), "{shield_name}");

        let sorted = crate::view::layers::sort::garments(
            &s.mission.world,
            "sort",
            None,
            None,
            Some(worn_watch),
            None,
            lang,
        );
        let sort_row = sorted
            .rows
            .iter()
            .find(|r| r.id == worn_watch)
            .expect("watch in Sort Armor");
        assert!(
            sort_row.cells.iter().any(|c| c.contains(left)),
            "{:?}",
            sort_row.cells
        );
        let shield_row = sorted
            .rows
            .iter()
            .find(|r| r.id == worn_shield)
            .expect("buckler in Sort Armor");
        assert!(
            shield_row.cells.iter().any(|c| c.contains(right)),
            "{:?}",
            shield_row.cells
        );

        let layered = crate::view::layers::armor_list(&s.mission.world, "layers", lang);
        assert!(
            layered
                .rows
                .iter()
                .find(|r| r.id == worn_watch)
                .is_some_and(|r| r.cells.iter().any(|c| c.contains(left))),
            "{:?}",
            layered.rows
        );
    }
    s.key(';').unwrap();
    shows(&s, &[(" (왼쪽)", " (left)"), (" (오른쪽)", " (right)")]);
    s.key(';').unwrap();
    s.key('i').unwrap();
    shows(&s, &[(" (왼쪽)", " (left)"), (" (오른쪽)", " (right)")]);
}
