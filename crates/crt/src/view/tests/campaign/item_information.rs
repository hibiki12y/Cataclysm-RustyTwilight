//! The window of an item whose state comes from its place or its contents.
use super::{special_builds::imported, *};
use crate::translate::Tongue;
use serde_json::json;

/// The square west of the survivor of [`imported`].
const WEST: Point = Point { x: 64, y: 65 };

/// The texts of the items on the square west, without the colour marks.
fn told(game: &Session, language: Language) -> Vec<String> {
    let view = View {
        language,
        color: false,
    };
    let items = game.mission.world.ground_instances_at(WEST);
    items
        .map(|it| {
            let sections = view.item_information(&game.mission, it, "Text.");
            let mut text = sections.concat().join("\n");
            while let (Some(from), Some(to)) = (text.find('<'), text.find('>')) {
                text.replace_range(from..=to, "");
            }
            text
        })
        .collect()
}

/// A bottle tells the liquid inside with its portions and its text, as BN
/// `contents_info` does, and an empty one has no such part. The bottles come
/// from a save of BN, because those of a new game are empty.
#[test]
fn a_bottle_tells_the_liquid_inside() {
    let full = json!({"typeid":"bottle_plastic",
        "contents":{"items":[{"typeid":"water_clean","charges":2}]}});
    let game = imported("t_floor", None, &[full]);
    let text = told(&game, Language::En).concat();
    let inside = "Contents of this item:\nclean water ×2\nFresh, clean water.";
    assert!(text.contains(inside), "{text}");
    assert!(text.contains("Price: $1.00  Barter value: $1.10"), "{text}");
    let ko = told(&game, Tongue::bundled_korean()).concat();
    assert!(ko.contains("물건 속 내용물:\n깨끗한 물 ×2\n"), "{ko}");
    let game = imported("t_floor", None, &[json!({"typeid":"bottle_plastic"})]);
    let text = told(&game, Language::En).concat();
    assert!(!text.contains("Contents of this item"), "{text}");
    assert!(text.contains("Price: $0.00  Barter value: $0.10"), "{text}");
}

/// BN tells whether the place of a food protects it from rot. Put the same
/// meat on a floor, in a working fridge, in a freezer and in a root cellar.
/// Cold only slows the rot, and frozen food keeps for ever. The time counts
/// with 2 °C in a fridge and 6 °C in a cellar, also on this freezing day.
#[test]
fn food_tells_how_its_place_keeps_it_fresh() {
    let meat = || json!({"typeid":"meat_cooked","charges":1});
    let at = |terrain, furniture| imported(terrain, furniture, &[meat()]);
    let (open, partly) = (
        "* Current storage conditions do not protect this item from rot.",
        "* Current storage conditions partially protect this item from rot.  \
         It will stay fresh at least ",
    );
    // Two days of 3600 points an hour, at 744 and at 1388 points, where nine
    // days are told as a week.
    let (cold, cool) = (format!("{partly}1 week"), format!("{partly}5 days"));
    let frozen = "* Current storage conditions fully protect this item from rot.";
    for (game, line) in [
        (at("t_floor", None), open),
        (at("t_floor", Some("f_fridge_on")), cold.as_str()),
        (at("t_rootcellar", None), cool.as_str()),
        (at("t_floor", Some("f_freezer_on")), frozen),
    ] {
        let text = told(&game, Language::En).concat();
        assert!(text.contains(line), "{line}: {text}");
        let ko = told(&game, Language::Ko).concat();
        assert_eq!(ko.contains("부분적으로"), line.starts_with(partly), "{ko}");
        assert_eq!(ko.contains("방지하지 못합니다"), line == open, "{ko}");
    }
}

/// A note shows what is written on it in place of the words for all notes, as
/// BN `item::info` does. The save of BN names the text of the first one. The
/// others have none, like every note in an older save of this game: each gets
/// one from its number, so it must be the same text after a save and in the
/// hand. The saved file must not tell the text, and nothing in it may change
/// because someone read it. How: six notes on the square, two languages.
#[test]
fn a_note_shows_its_own_text_and_keeps_it() {
    let note = || json!({"typeid": "survnote"});
    let known = json!({"typeid": "survnote", "snip_id": "note_1"});
    let mut notes = vec![known];
    notes.extend((0..5).map(|_| note()));
    let game = imported("t_floor", None, &notes);
    let ko = Tongue::bundled_korean();
    let read = |game: &Session, language: Language| -> Vec<(u64, String)> {
        let world = &game.mission.world;
        let ids = world.ground_instances_at(WEST).flat_map(|it| {
            (0..u64::from(it.count)).map(move |n| crt_core::ItemInstance {
                id: it.id + n,
                ..it
            })
        });
        ids.map(|it| {
            let text = language.item_description(&game.mission, world, it);
            (it.id, text.unwrap())
        })
        .collect()
    };
    let before = crate::client::tests::encode(&game);
    let (en, korean) = (read(&game, Language::En), read(&game, ko));
    assert_eq!(en.len(), 6);
    let first = "\"WE WERE RIGHT THE GOVERNMENT DID IT\"";
    assert!(en.iter().any(|(_, text)| text == first), "{en:?}");
    let texts: std::collections::BTreeSet<_> = en.iter().map(|(_, text)| text).collect();
    assert!(texts.len() > 3, "{en:?}");
    for ((_, english), (_, korean)) in en.iter().zip(&korean) {
        assert!(!english.starts_with("A scrap of paper"), "{english}");
        assert!(
            korean.contains(|ch| ('가'..='힣').contains(&ch)),
            "{korean}"
        );
    }
    assert_eq!(crate::client::tests::encode(&game), before);
    let saved = String::from_utf8_lossy(before.as_ref()).into_owned();
    assert!(!saved.contains("THE GOVERNMENT DID IT"));

    let mut game = crate::controls::panels::tests::reload(&game);
    assert_eq!(read(&game, Language::En), en);
    let (id, text) = en.last().unwrap().clone();
    game.mission.world.apply(crt_core::Action::Pickup(id));
    let carried = game.mission.world.instance(id).unwrap();
    assert!(carried.position.is_none());
    let text_in_hand = Language::En.item_description(&game.mission, &game.mission.world, carried);
    assert_eq!(text_in_hand, Some(text));
}

/// The log names an item as the windows do. Its Korean lines are written
/// without a language file, and once had the English name of the data. How:
/// drop a newspaper and read the last line in both languages.
#[test]
fn the_log_names_a_dropped_paper_in_korean() {
    let mut game = imported("t_floor", None, &[json!({"typeid": "years_old_newspaper"})]);
    let world = &mut game.mission.world;
    let id = world.ground_instances_at(WEST).next().unwrap().id;
    world.apply(crt_core::Action::Pickup(id));
    let kind = world.instance(id).unwrap().kind;
    let both = crate::view::messages::both(crate::view::marks::Tone::Plain, |view| {
        Some(view.dropped(&game.mission, kind, None))
    });
    let both = both.unwrap();
    assert!(both.text(Language::Ko).starts_with("신문지(을)를 "));
    assert!(both
        .text(Language::En)
        .starts_with("You drop your newspaper page"));
}

/// The line about a drop has the words of BN `drop_on_map`: the plural for
/// more than one, the drink before its bottle, and "put in" for a square that
/// nobody can walk on. CRT had the bare name and no square beside the
/// survivor. How: pick each item up from a floor and from a locker, drop it
/// there again and read the line in both languages, also after a reload.
#[test]
fn a_drop_is_told_with_the_words_of_bn() {
    let nails = json!({"typeid": "nail", "charges": 100});
    let nail = json!({"typeid": "nail", "charges": 1});
    let bottle = json!({"typeid": "bottle_plastic",
        "contents": {"items": [{"typeid": "water_clean", "charges": 1}]}});
    let bottled = ["clean water (plastic bottle)", "깨끗한 물 (플라스틱 병)"];
    for (item, [en, ko]) in [
        (&nails, ["nails", "못"]),
        (&nail, ["nail", "못"]),
        (&bottle, bottled),
    ] {
        for (furniture, told) in [
            (
                None,
                [
                    format!("You drop your {en} on the wooden floor."),
                    format!("{ko}(을)를 바닥에 버렸습니다."),
                ],
            ),
            (
                Some("f_locker"),
                [
                    format!("You put your {en} in the locker."),
                    format!("{ko}(을)를 사물함에 두었습니다."),
                ],
            ),
        ] {
            let mut game = imported("t_floor", furniture, std::slice::from_ref(item));
            let world = &mut game.mission.world;
            let id = world.ground_instances_at(WEST).next().unwrap().id;
            world.apply(crt_core::Action::Pickup(id));
            let kind = world.instance(id).unwrap().kind;
            assert_eq!(world.instance(id).unwrap().position, None);
            let outcome = world.apply(crt_core::Action::Drop {
                id,
                count: 1,
                position: WEST,
            });
            assert_eq!(outcome, crt_core::Outcome::Dropped(kind));
            let line = |game: &Session| {
                let both = crate::view::messages::both(crate::view::marks::Tone::Plain, |view| {
                    Some(view.dropped(&game.mission, kind, game.mission.world.last_drop()))
                });
                let both = both.unwrap();
                [Language::En, Language::Ko].map(|language| both.text(language).to_owned())
            };
            assert_eq!(line(&game), told);
            let (language, color) = (Language::Ko, false);
            let note = game.mission.world.last_drop();
            let status = View { language, color }.dropped(&game.mission, kind, note);
            assert_eq!(status, told[1], "the status line has the same name");
            let reloaded = crate::controls::panels::tests::reload(&game);
            assert_eq!(line(&reloaded), told, "after a reload");
        }
    }
}
