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
    let ko = told(&game, Tongue::bundled_korean()).concat();
    assert!(ko.contains("물건 속 내용물:\n깨끗한 물 ×2\n"), "{ko}");
    let game = imported("t_floor", None, &[json!({"typeid":"bottle_plastic"})]);
    let text = told(&game, Language::En).concat();
    assert!(!text.contains("Contents of this item"), "{text}");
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
