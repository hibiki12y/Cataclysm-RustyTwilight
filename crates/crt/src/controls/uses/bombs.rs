//! The question for the timer of C4, an EMP bomb and a mininuke, as in
//! `iuse_transform::use`.
use super::super::{
    panels::{After, Deed, Step},
    Session,
};
use crate::{messages::Message, view::marks::Tone, view::names::said_name, view::Language};
use anyhow::{bail, Result};

const TIMER: &str = "timer";
/// 65534 seconds are more than 18 hours.
const DIGITS: usize = 5;

pub(super) fn set_timer(game: &mut Session, item: u64, slot: usize, deed: &Deed) -> Result<Step> {
    let turns = match deed {
        Deed::Act('.') => {
            return Ok(Step::Text {
                field: TIMER,
                label: (
                    "타이머를 몇 초로 지정할까요? (0은 취소)",
                    "Set the timer to (0 to cancel)?",
                ),
                text: String::new(),
                limit: DIGITS,
            })
        }
        // BN reads the digits like atoi, so an empty answer is 0 as well.
        Deed::Text { field, text } if field == TIMER => {
            let digits: String = text.chars().filter(char::is_ascii_digit).collect();
            digits.parse::<u32>().unwrap_or(0).min(65_534) as u16
        }
        _ => bail!("no such action"),
    };
    if turns == 0 {
        // BN closes the question and says so.
        game.observe_message(Message::new(
            Tone::Plain,
            "아무것도 하지 않습니다.",
            "Never mind.",
        ));
        return Ok(Step::Close);
    }
    let world = &mut game.mission.world;
    let report = world.use_item_timed(item, slot, turns)?;
    let named = |language: Language| said_name(language, world, report.before).to_owned();
    let (ko, en) = (named(Language::Ko), named(Language::En));
    game.tell(Message::new(
        Tone::Warn,
        &format!("{ko}의 타이머를 {turns}초로 설정합니다."),
        &format!("You set the timer on the {en}'s to {turns}."),
    ));
    Ok(Step::Then(After::Map))
}

#[cfg(test)]
mod tests {
    use super::super::{row, PANEL};
    use super::*;
    use crate::{
        client::tests::{assert_same, checkout, encode, Table},
        controls::{panels::SELECT, Mode},
        mission::{CampaignRules, Start},
        view::View,
    };
    use crt_core::Survivor;
    use serde_json::json;

    fn game() -> Session<'static> {
        let (data, maps) = checkout();
        let start = Start {
            campaign: true,
            campaign_rules: CampaignRules::default(),
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        };
        Session::new(start.build(data, Some(maps)).unwrap())
    }

    fn give(game: &mut Session, id: &str) -> u64 {
        let world = &mut game.mission.world;
        let kind = world.map().catalog().item_kind(id).unwrap();
        world.give_starting_item(kind).unwrap()
    }

    fn row_of(game: &Session, item: u64) -> u64 {
        let uses = game.mission.world.item_uses();
        row(uses.iter().find(|it| it.item == item).unwrap()).unwrap()
    }

    /// What: C4 asks for its time, 0 and an empty answer cancel for free, and
    /// a number arms it, closes the menu and is told like in BN. Why: BN asks
    /// with `query_int` and CRT refused the use. How: send the commands of a
    /// client, then load the save and compare.
    #[test]
    fn c4_asks_for_its_timer_and_counts_down() {
        let mut game = game();
        let c4 = give(&mut game, "c4");
        let mut table = Table::new(&game);
        let before = game.commands().to_owned();
        game.activate_item(c4).unwrap();
        for answer in ["", "0", "abc"] {
            assert!(game.panel.edit.is_some(), "{answer}");
            game.type_text(answer).unwrap();
            game.key('\n').unwrap();
            assert_eq!(game.mode, Mode::Move, "{answer}");
            assert_eq!(game.commands(), before, "{answer}");
            assert!(!game.mission.world.fuse_burning(c4));
            game.activate_item(c4).unwrap();
        }
        for language in [Language::Ko, Language::En] {
            let view = View {
                language,
                color: false,
            };
            let asked = language.text("0은 취소", "0 to cancel");
            assert!(view.frame(&game, 80, 24).contains(asked));
        }
        game.type_text("12").unwrap();
        game.key('\n').unwrap();
        let world = &game.mission.world;
        assert_eq!(world.charge_stats(c4).unwrap().fuse, 13);
        assert_eq!(world.elapsed_moves(), 0, "BN takes no time for it");
        assert_eq!(game.mode, Mode::Move, "the map shows");
        let told = |(_, it): (u64, &crate::messages::Entry)| {
            it.message.text(Language::En).contains("to 12.")
        };
        assert!(game.history.rows().any(told));
        // One more use says that it is lit, and changes nothing.
        let line = row_of(&game, c4);
        game.open_panel(PANEL.id).unwrap();
        game.pick(PANEL.id, line, SELECT).unwrap();
        let lit = View {
            language: Language::En,
            color: false,
        };
        assert!(lit.frame(&game, 80, 24).contains("You've already set"));
        assert!(game.key('.').is_err());
        table.done(
            serde_json::from_value(json!({"cmd": "back"})).unwrap(),
            &mut game,
        );
        let (data, maps) = checkout();
        let copy = crate::checkpoint::decode_with_maps(&encode(&game), data, maps).unwrap();
        assert_same(&game, &copy, "with a burning fuse");
        assert_eq!(copy.mission.world.charge_stats(c4).unwrap().fuse, 13);
    }

    /// What: a grenade is lit by the one key that chooses it, the menu gives
    /// way to the map, and an unlit one that is thrown stays a grenade. Why:
    /// BN pulls the pin without a second question and a throw arms nothing.
    /// How: activate one of two, then throw the other.
    #[test]
    fn a_pin_is_pulled_at_once_and_a_throw_pulls_none() {
        let mut game = game();
        let (lit, cold) = (give(&mut game, "grenade"), give(&mut game, "grenade"));
        game.activate_item(lit).unwrap();
        let world = &game.mission.world;
        assert_eq!(world.charge_stats(lit).unwrap().fuse, 6);
        assert!(!world.fuse_burning(cold));
        assert_eq!(game.mode, Mode::Move);
        let mut game = self::game();
        let cold = give(&mut game, "grenade");
        let world = &mut game.mission.world;
        let target = [(3, 0), (0, 3), (-3, 0), (0, -3)]
            .into_iter()
            .map(|(x, y)| crt_core::Point {
                x: (i32::from(world.player().x) + x) as u16,
                y: (i32::from(world.player().y) + y) as u16,
            })
            .find(|&at| world.throw_preview(cold, at).is_ok())
            .unwrap();
        world.apply(crt_core::Action::Throw { id: cold, target });
        assert!(world.active_explosives().is_empty());
        let lies = world.instance(cold).unwrap();
        assert_eq!(world.item_id(lies.kind), "grenade");
        assert!(lies.position.is_some());
    }

    /// What: a pin and a lit rag say BN's words in both languages, and a lit
    /// Molotov cocktail that nobody throws goes out with BN's sentence. Why:
    /// the Korean line had an arrow and a type name in English, and nothing
    /// read `revert_msg`. How: light both in a shelter and wait.
    #[test]
    fn a_molotov_is_lit_and_goes_out_in_the_words_of_bn() {
        let mut game = crate::client::tests::shelter();
        let told = |game: &Session, ko: &str, en: &str| {
            let rows = || game.history.rows().map(|(_, it)| &it.message);
            let found = rows().any(|it| it.text(Language::Ko) == ko && it.text(Language::En) == en);
            let all: Vec<_> = rows().map(|it| it.text(Language::Ko).to_owned()).collect();
            assert!(found, "{ko}: {all:?}");
        };
        let lighter = give(&mut game, "lighter");
        let _ = game.mission.world.set_initial_charge(lighter, 25);
        let rag = give(&mut game, "molotov");
        game.activate_item(rag).unwrap();
        if game.mode != Mode::Move {
            game.key('.').unwrap();
        }
        told(
            &game,
            "화염병에 불을 붙였습니다!",
            "You light the Molotov cocktail!",
        );
        for _ in 0..12 {
            game.cancel();
            game.replay(".").unwrap();
        }
        let world = &game.mission.world;
        let kind = world.instance(rag).unwrap().kind;
        assert_eq!(world.item_id(kind), "molotov");
        told(
            &game,
            "화염병의 불이 꺼집니다.",
            "Your lit molotov goes out.",
        );
    }
}
