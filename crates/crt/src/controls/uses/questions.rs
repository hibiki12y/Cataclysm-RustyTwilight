//! What BN asks with `query_yn` in the function of a use. Every other use
//! starts without a question. No is chosen first, see
//! [`crate::view::panels::ListPanel::query_yn`].
use super::super::{
    care, gadget_uses,
    panels::{After, Deed, Step},
    Session,
};
use crate::{messages::Message, view::marks::Tone, view::Language};
use anyhow::{ensure, Context, Result};
use crt_core::World;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Question {
    /// Whether to do the action in this slot.
    Use,
    /// `iuse::blood_draw` asks this when no body gives its blood.
    OwnBlood,
    /// `iuse::petfood`, after the direction to a person.
    FeedPerson,
}

/// The question that comes before a use, if BN has one.
pub(super) fn before(world: &World, item: u64, slot: usize) -> Option<Question> {
    let question = match world.use_action(item, slot)?.1.action.as_str() {
        "CONTACTS" if world.native_modifiers().any(|e| e.id == "contacts") => Question::Use,
        "MOLOTOV_LIT" | "PLAY_GAME" => Question::Use,
        "BLOOD_DRAW" if world.blood_corpse().is_some() => Question::Use,
        "BLOOD_DRAW" => Question::OwnBlood,
        _ => return None,
    };
    // A use that is refused says why instead.
    let uses = world.item_uses();
    let open = |it: &crt_core::ItemUse| it.item == item && it.slot == slot && it.denial.is_none();
    uses.iter().any(open).then_some(question)
}

impl Question {
    pub(crate) fn read(number: u64) -> Option<Self> {
        [Self::Use, Self::OwnBlood, Self::FeedPerson]
            .into_iter()
            .find(|&question| question as u64 == number)
    }

    /// The words of BN. None if the item has no such question.
    pub(crate) fn words(
        self,
        world: &World,
        item: u64,
        payload: u64,
        language: Language,
    ) -> Option<String> {
        let (ko, en) = match self {
            Self::OwnBlood => ("자신의 피를 뽑습니까?", "Draw your own blood?"),
            Self::FeedPerson => (
                "정말 사람에게 동물 사료를 먹입니까?",
                "Are you sure you want to feed a person the pet food?",
            ),
            Self::Use => match action(world, item, payload)? {
                "CONTACTS" => (
                    "현재 착용중인 렌즈를 교체합니까?",
                    "Replace your current lenses?",
                ),
                "MOLOTOV_LIT" => (
                    "정말로 그걸 스스로에게 휘두릅니까?",
                    "Really smash it on yourself?",
                ),
                "PLAY_GAME" => {
                    let name = gadget_uses::name(language, world, item);
                    let ko = format!("{name}(으)로 게임을 할까요?");
                    let en = format!("Play a game with the {name}?");
                    return Some(language.text(&ko, &en).to_owned());
                }
                "BLOOD_DRAW" => {
                    let body = &world.blood_corpse()?.monster;
                    let body = language.monster_name_by_id(world.map().catalog(), body);
                    let ko = format!("{body}의 시체의 피를 뽑습니까?");
                    let en = format!("Draw blood from corpse of a {body}?");
                    return Some(language.text(&ko, &en).to_owned());
                }
                _ => return None,
            },
        };
        Some(language.text(ko, en).to_owned())
    }

    /// Do what the answer says. The menu is closed after it, as in BN.
    pub(crate) fn answer(
        self,
        game: &mut Session,
        item: u64,
        payload: u64,
        yes: bool,
    ) -> Result<Step> {
        if !yes {
            return self.declined(game, item, payload);
        }
        let step = match self {
            Self::Use => {
                let slot = usize::try_from(payload)?;
                super::run(game, item, slot, &Deed::Act('.'))?
            }
            Self::OwnBlood => care::draw_blood(game, item, false)?,
            Self::FeedPerson => care::feed_person(game, item, gadget_uses::square(payload))?,
        };
        Ok(match step {
            Step::Changed => Step::Then(After::Map),
            step => step,
        })
    }

    fn declined(self, game: &mut Session, item: u64, payload: u64) -> Result<Step> {
        let world = &game.mission.world;
        let (ko, en) = match self {
            Self::OwnBlood => return Ok(Step::Close),
            Self::FeedPerson => ("아무것도 하지 않습니다.".into(), "Never mind.".into()),
            Self::Use => match action(world, item, payload) {
                Some("BLOOD_DRAW") => {
                    return gadget_uses::ask_page(Self::OwnBlood, item, payload)
                        .context("too many items")
                }
                Some("CONTACTS") => {
                    let name = |language| gadget_uses::name(language, world, item);
                    (
                        format!(
                            "{}(을)를 가지고 아무것도 하지 않습니다.",
                            name(Language::Ko)
                        ),
                        format!("You don't do anything with your {}.", name(Language::En)),
                    )
                }
                Some("MOLOTOV_LIT") => (
                    "던져버리는게 나을 것 같습니다.".into(),
                    "You should probably throw it instead.".into(),
                ),
                _ => return Ok(Step::Close),
            },
        };
        let message = Message::new(Tone::Plain, &ko, &en);
        ensure!(message.valid(), "the answer has no words");
        game.observe_message(message);
        Ok(Step::Close)
    }
}

fn action<'a>(world: &'a World, item: u64, slot: u64) -> Option<&'a str> {
    let slot = usize::try_from(slot).ok()?;
    Some(world.use_action(item, slot)?.1.action.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        client::{
            tests::{assert_same, checkout, Table},
            Command, Input,
        },
        controls::{
            gear_testing::{give, reload},
            Mode,
        },
        mission::Start,
        view::{snapshot::Snapshot, uses::list},
    };
    use crt_core::{character::CharacterOptions, Action, Direction, Survivor};

    /// A short-sighted survivor with these things.
    fn game(items: &[&str]) -> (Session<'static>, Vec<u64>) {
        let (data, maps) = checkout();
        let options = CharacterOptions {
            traits: vec!["MYOPIC".into()],
            map_start: true,
            freeform: true,
            ..Default::default()
        };
        let start = Start {
            campaign: true,
            scenario_world: true,
            frontier_spawns: Some(false),
            seed: Some(42),
            character: Some(&options),
            survivor: Some(Survivor::new(data)),
            combat: true,
            ranged: true,
            ..Default::default()
        };
        let mut game = Session::new(start.build(data, Some(maps)).unwrap());
        let ids = items.iter().map(|id| give(&mut game, id)).collect();
        (game, ids)
    }

    /// The question on the screen in both languages, with No chosen. One tap
    /// on a row of the web page gives that answer.
    fn shows(game: &Session, ko: &str, en: &str) {
        for (language, words, no) in [(Language::Ko, ko, "아니오"), (Language::En, en, "No")] {
            let page = list(game, &game.panel, language);
            assert_eq!(page.title, words);
            let choice = crate::view::panels::selected(game);
            let chosen = page.rows.iter().find(|row| Some(row.id) == choice);
            assert_eq!(chosen.expect("a chosen answer").cells[0], no);
            let shown = Snapshot::for_web(game, Default::default(), language);
            let rows = shown.list.expect("a list").rows;
            let answers =
                |command: &Command| matches!(command, Command::Choose { action: '.', .. });
            assert!(rows.len() == 2 && rows.iter().all(|row| answers(&row.command)));
        }
    }

    /// The same, and a save keeps the question open.
    fn asks(game: &Session, ko: &str, en: &str) {
        shows(game, ko, en);
        assert_same(game, &reload(game), "an open question");
    }

    fn told(game: &Session, words: &str) {
        let rows = game.history.rows();
        let log: Vec<_> = rows.map(|(_, it)| it.message.text(Language::En)).collect();
        assert!(
            log.iter().any(|line| line.contains(words)),
            "{words}: {log:?}"
        );
    }

    /// What: a use without a question of BN starts with the choice of the item
    /// and leads back to the map. Why: BN's `invoke_item` has no window for an
    /// item with one use. How: activate one item of each kind of rule and look
    /// for its effect.
    #[test]
    fn a_single_use_needs_no_second_choice() {
        const ITEMS: [&str; 4] = ["contacts", "inhaler", "oxygen_tank", "towel"];
        let (mut game, ids) = game(&ITEMS);
        for (id, words) in ids
            .into_iter()
            .zip(["contact", "inhale", "breathe deeply", "dry"])
        {
            game.activate_item(id).unwrap();
            assert_eq!(game.mode, Mode::Move, "{words}");
            told(&game, words);
        }
        let (mut again, _) = self::game(&ITEMS);
        again.replay(game.commands()).unwrap();
        assert_same(&again, &game, "history");
    }

    /// What: a second pair of lenses is only put in after Yes. Why: BN asks
    /// `Replace your current lenses?` and starts on No. How: answer with Enter,
    /// Esc and N, which keep the pair, and then with Up and Enter.
    #[test]
    fn worn_lenses_are_replaced_only_after_yes() {
        let (mut game, ids) = game(&["contacts", "contacts"]);
        let mut table = Table::new(&game);
        game.activate_item(ids[0]).unwrap();
        let before = game.mission.world.elapsed_moves();
        for key in [Input::Enter, Input::Esc, Input::Char('n')] {
            game.activate_item(ids[1]).unwrap();
            asks(
                &game,
                "현재 착용중인 렌즈를 교체합니까?",
                "Replace your current lenses?",
            );
            table.press(key, &mut game);
            assert_eq!(game.mode, Mode::Move);
            assert!(game.mission.world.instance(ids[1]).is_some(), "{key:?}");
            told(&game, "You don't do anything with your");
        }
        assert_eq!(game.mission.world.elapsed_moves(), before);
        // The log keeps the answer No, and a replay does not know it.
        let (mut game, ids) = self::game(&["contacts", "contacts"]);
        game.activate_item(ids[0]).unwrap();
        game.activate_item(ids[1]).unwrap();
        table.press(Input::Up, &mut game);
        table.press(Input::Enter, &mut game);
        assert_eq!(game.mode, Mode::Move);
        assert!(game.mission.world.instance(ids[1]).is_none());
        let (mut again, _) = self::game(&["contacts", "contacts"]);
        again.replay(game.commands()).unwrap();
        assert_same(&again, &game, "history");
    }

    /// What: a burning Molotov cocktail stays in the hand until Yes. Why: one
    /// key must not set the survivor on fire. How: say No, then Yes.
    #[test]
    fn a_lit_molotov_asks_before_it_burns_its_owner() {
        let (mut game, ids) = game(&["molotov_lit"]);
        let mut table = Table::new(&game);
        let ask = |game: &mut Session| {
            game.activate_item(ids[0]).unwrap();
            asks(
                game,
                "정말로 그걸 스스로에게 휘두릅니까?",
                "Really smash it on yourself?",
            );
        };
        ask(&mut game);
        table.press(Input::Enter, &mut game);
        told(&game, "You should probably throw it instead.");
        assert!(game.mission.world.instance(ids[0]).is_some());
        ask(&mut game);
        table.press(Input::Char('y'), &mut game);
        assert!(game.mission.world.instance(ids[0]).is_none());
        assert_eq!(game.mode, Mode::Move);
    }

    /// What: over a body the kit asks for the body first, and No leads to the
    /// question for the survivor's own blood. Why: this is the order of BN's
    /// `blood_draw`. How: kill a dog, stand on it and answer No, then Yes.
    #[test]
    fn the_blood_kit_asks_for_the_body_and_then_for_the_survivor() {
        let (mut game, ids) = game(&["vacutainer"]);
        let world = &mut game.mission.world;
        let way = Direction::ALL
            .into_iter()
            .find(|&way| {
                let at = world.player().neighbor(way).unwrap();
                world.spawn_monster(at, "mon_dog").is_ok() && world.kill_test_monster(at)
            })
            .expect("a free square");
        world.apply(Action::Step(way));
        assert!(world.can_draw_corpse_blood());
        let mut table = Table::new(&game);
        let body = |game: &Session| {
            shows(
                game,
                "개의 시체의 피를 뽑습니까?",
                "Draw blood from corpse of a Labrador mutt?",
            )
        };
        game.activate_item(ids[0]).unwrap();
        body(&game);
        table.press(Input::Enter, &mut game);
        shows(&game, "자신의 피를 뽑습니까?", "Draw your own blood?");
        table.press(Input::Enter, &mut game);
        assert_eq!(game.mode, Mode::Move);
        assert!(game.mission.world.contents(ids[0]).is_none());
        game.activate_item(ids[0]).unwrap();
        table.press(Input::Char('y'), &mut game);
        assert!(game.mission.world.contents(ids[0]).is_some());
        assert_eq!(game.mode, Mode::Move);
    }

    /// What: BN's "Use item" also lists medicine and takes it with one choice.
    /// Why: the pills had only been in the list of food. How: choose aspirin
    /// in the list and press Enter once.
    #[test]
    fn use_item_takes_medicine_at_once() {
        let (mut game, ids) = game(&["aspirin"]);
        let mut table = Table::new(&game);
        let before = game.mission.world.pack_charges(ids[0]);
        table.done(Command::Action { id: "apply".into() }, &mut game);
        assert!(super::super::usable_items(&game.mission.world).contains(&ids[0]));
        for digit in ids[0].to_string().chars() {
            table.press(Input::Char(digit), &mut game);
        }
        table.press(Input::Enter, &mut game);
        assert_eq!(game.mode, Mode::Move);
        assert!(game.mission.world.pack_charges(ids[0]) < before);
        // The log keeps the Korean name without the files of a language.
        let mut log = game.history.rows();
        assert!(log.any(|(_, it)| it.message.text(Language::Ko).contains("아스피린")));
    }
}
