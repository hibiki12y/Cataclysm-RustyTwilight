//! The uses of the use menu that run through their own calls: the towel, the
//! regulator of a diving tank, the oxygen bottle, the blood draw kit, a
//! camera's storage and pet food for a person. The words are BN's.

use anyhow::{anyhow, Context, Result};
use crt_core::{
    BloodDraw, Direction, Item, OxygenEffect, Point, ResidentFeedingOutcome, TowelOutcome, World,
};

use super::{
    gadget_uses,
    panels::{Deed, Step},
    uses::questions::Question,
    Session,
};
use crate::{
    messages::Message,
    view::marks::Tone,
    view::names::{resident_names, said_name},
    view::Language,
};

/// Whether `choose` takes the action.
pub(super) fn handles(action: &str) -> bool {
    matches!(
        action,
        "TOWEL" | "DIVE_TANK" | "OXYGEN_BOTTLE" | "BLOOD_DRAW" | "PETFOOD"
    )
}

/// The Korean and the English name of an item for the message log.
pub(super) fn names(world: &World, kind: Option<Item>) -> [String; 2] {
    [Language::Ko, Language::En].map(|language| {
        kind.map_or_else(String::new, |kind| {
            said_name(language, world, kind).to_owned()
        })
    })
}

/// Erase the photographs of a camera.
pub(super) fn wipe(game: &mut Session, item: u64, deed: &Deed) -> Result<Step> {
    if *deed != Deed::Act('.') {
        return Err(anyhow!("no such action"));
    }
    game.mission.world.wipe_camera_photos(item)?;
    game.tell(Message::new(
        Tone::Good,
        "카메라 저장 공간을 지웠습니다.",
        "You have successfully wiped the camera's storage.",
    ));
    Ok(Step::Changed)
}

/// Pet food for a person: first the square, as BN's choice of a target.
fn feed(game: &mut Session, item: u64, deed: &Deed) -> Result<Step> {
    let world = &game.mission.world;
    let at = match *deed {
        Deed::Square(at) => at,
        Deed::Act('.') => {
            return Ok(Step::Square {
                from: world.player(),
            })
        }
        _ => return Err(anyhow!("no such action")),
    };
    if world.npc_at(at).is_none() {
        return Err(anyhow!("no resident there"));
    }
    gadget_uses::ask_page_at(Question::FeedPerson, item, at).context("too many items")
}

/// Put the pet food into the mouth of the person on the square.
pub(super) fn feed_person(game: &mut Session, item: u64, at: Point) -> Result<Step> {
    let world = &mut game.mission.world;
    let player = world.player();
    let dir = Direction::ALL
        .into_iter()
        .find(|&d| player.neighbor(d) == Some(at))
        .ok_or_else(|| anyhow!("choose an adjacent square"))?;
    let kind = world.instance(item).map(|it| it.kind);
    let kind = world.contents(item).map(|c| c.kind).or(kind);
    let [food_ko, food] = names(world, kind);
    let person = world.npc_at(at).map_or("", |n| &n.name);
    let [person_ko, person] = resident_names(world, person);
    let message = match world.offer_resident_pet_food(dir, item, true)? {
        ResidentFeedingOutcome::Tolerated => Message::new(
            Tone::Plain,
            &format!("{person_ko}의 입에 {food_ko}을(를) 넣었습니다. \"다시는 주지 마.\""),
            &format!(
                "You put your {food} into {person}'s mouth!  \"Okay, but please, don't give me this again...\""
            ),
        ),
        ResidentFeedingOutcome::Angered => Message::new(
            Tone::Warn,
            &format!("{person_ko}이(가) {food_ko}을(를) 손에서 쳐냈습니다!"),
            &format!("{person} knocks the {food} out from your hand!"),
        ),
        ResidentFeedingOutcome::Declined => return Err(anyhow!("nothing was offered")),
    };
    game.tell(message);
    Ok(Step::Changed)
}

fn blood(drawn: BloodDraw) -> Message {
    let (tone, ko, en) = match drawn {
        BloodDraw { melted: true, .. } => (
            Tone::Warn,
            "산성 피가 채혈 도구를 녹여 망가뜨렸습니다!",
            "…but acidic blood melts the kit, destroying it!",
        ),
        BloodDraw { damaged: true, .. } => (
            Tone::Warn,
            "산성 피가 채혈 도구를 손상했습니다!",
            "…but acidic blood damages the kit!",
        ),
        BloodDraw { acid: true, .. } => (
            Tone::Warn,
            "산성 피를 뽑았습니다.",
            "You drew acidic blood from the corpse…",
        ),
        BloodDraw { drained: true, .. } => (
            Tone::Good,
            "시체의 마지막 피를 뽑았습니다.",
            "You drained the last dregs of blood from the corpse…",
        ),
        BloodDraw {
            from_corpse: true, ..
        } => (
            Tone::Good,
            "시체에서 피를 뽑았습니다.",
            "You drew blood from the corpse…",
        ),
        _ => (
            Tone::Warn,
            "스스로의 피를 뽑아냅니다...",
            "You drew your own blood…",
        ),
    };
    Message::new(tone, ko, en)
}

/// Draw blood from the body here, or from the survivor.
pub(super) fn draw_blood(game: &mut Session, item: u64, from_corpse: bool) -> Result<Step> {
    let message = blood(game.mission.world.draw_blood(item, from_corpse)?);
    game.tell(message);
    Ok(Step::Changed)
}

pub(super) fn choose(game: &mut Session, item: u64, action: &str, deed: &Deed) -> Result<Step> {
    if action == "PETFOOD" {
        return feed(game, item, deed);
    }
    if *deed != Deed::Act('.') {
        return Err(anyhow!("no such action"));
    }
    let world = &mut game.mission.world;
    let kind = world.instance(item).map(|it| it.kind);
    let [name_ko, name] = names(world, kind);
    let message = match action {
        "TOWEL" => towel(world.use_towel(item)?, [&name_ko, &name]),
        "DIVE_TANK" => {
            let on = world
                .use_dive_tank(item)
                .map_err(|_| anyhow!("the tank cannot be used now"))?;
            if on {
                Message::new(
                    Tone::Good,
                    &format!("{name_ko}: 조절기를 켰습니다."),
                    &format!("You turn on the {name}."),
                )
            } else {
                Message::new(
                    Tone::Plain,
                    &format!("{name_ko}: 조절기를 끄고 뗐습니다."),
                    &format!("You turn off the regulator and remove the {name}."),
                )
            }
        }
        "OXYGEN_BOTTLE" => {
            let effect = world
                .use_oxygen_bottle(item)
                .map_err(|_| anyhow!("the bottle cannot be used now"))?;
            breath(effect, [&name_ko, &name])
        }
        "BLOOD_DRAW" => {
            let corpse = world.blood_corpse().is_some();
            return draw_blood(game, item, corpse);
        }
        _ => return Err(anyhow!("no such action")),
    };
    game.tell(message);
    Ok(Step::Changed)
}

fn towel(outcome: TowelOutcome, [towel_ko, towel]: [&str; 2]) -> Message {
    let (tone, ko, en) = match outcome {
        TowelOutcome::AlreadyWet => (
            Tone::Warn,
            format!("{towel_ko}: 너무 젖어 더 닦을 수 없습니다."),
            format!("That {towel} is too wet to soak up any more liquid!"),
        ),
        TowelOutcome::CleanedEffects => (
            Tone::Good,
            format!("{towel_ko}(으)로 몸을 닦아 점액투성이가 되었습니다."),
            format!("You use the {towel} to clean yourself off, saturating it with slime!"),
        ),
        TowelOutcome::Dried => (
            Tone::Good,
            format!("{towel_ko}(으)로 몸을 말렸습니다."),
            format!("You use the {towel} to dry off, saturating it with water!"),
        ),
        TowelOutcome::AlreadyDry => (
            Tone::Plain,
            format!("이미 말라 있어 {towel_ko}은(는) 소용없습니다."),
            format!("You are already dry, the {towel} does nothing."),
        ),
    };
    Message::new(tone, &ko, &en)
}

fn breath(effect: OxygenEffect, [bottle_ko, bottle]: [&str; 2]) -> Message {
    let (ko, en) = match effect {
        OxygenEffect::ClearedSmoke => ("연기가 가셨습니다.", "The smoke clears."),
        OxygenEffect::ClearedTeargas => ("최루 가스가 가셨습니다.", "The tear gas clears."),
        OxygenEffect::ClearedAsthma => ("천식이 가라앉았습니다.", "Your asthma eases."),
        OxygenEffect::Stimulated => ("정신이 맑아집니다.", "You feel more alert."),
        OxygenEffect::PainkillerOnly => ("고통이 덜합니다.", "The pain eases."),
    };
    Message::new(
        Tone::Good,
        &format!("{bottle_ko}에서 깊이 들이쉽니다. {ko}"),
        &format!("You breathe deeply from the {bottle}. {en}"),
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{
        checkpoint,
        client::{
            tests::{assert_same, checkout, encode, Table},
            Command,
        },
        controls::{
            panels::Deed,
            uses::{row, PANEL},
        },
        mission::{CampaignRules, Start},
        view::{Language, View},
    };
    use crt_core::Survivor;
    use unicode_width::UnicodeWidthStr;

    /// A new campaign with these items in the bag.
    pub(crate) fn game(items: &[&str]) -> (Session<'static>, Vec<u64>) {
        let (data, maps) = checkout();
        let start = Start {
            campaign: true,
            campaign_rules: CampaignRules::default(),
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        };
        let mut game = Session::new(start.build(data, Some(maps)).unwrap());
        let world = &mut game.mission.world;
        let ids = items
            .iter()
            .map(|id| {
                let kind = world.map().catalog().item_kind(id).unwrap();
                world.give_starting_item(kind).unwrap()
            })
            .collect();
        (game, ids)
    }

    /// The row of an action of a carried item, by the name BN gives the action.
    pub(crate) fn row_of(game: &Session, item: u64, action: &str) -> u64 {
        let uses = game.mission.world.item_uses();
        let found = uses
            .iter()
            .find(|it| it.item == item && it.action.action == action);
        row(found.expect("a row")).unwrap()
    }

    /// Choose a row of the use menu by JSON commands, as a client does.
    pub(crate) fn pick(table: &mut Table, row: u64, game: &mut Session<'static>) {
        for command in [
            serde_json::json!({"cmd": "panel", "id": PANEL.id}),
            serde_json::json!({"cmd": "choose", "panel": PANEL.id, "row": row,
                "action": "."}),
        ] {
            let command: Command = serde_json::from_value(command).unwrap();
            table.done(command, game);
        }
    }

    pub(crate) fn reload(game: &Session) -> Session<'static> {
        let (data, maps) = checkout();
        checkpoint::decode_with_maps(&encode(game), data, maps).unwrap()
    }

    /// The last message, in English.
    pub(crate) fn said(game: &Session, text: &str) {
        let view = View {
            language: Language::En,
            color: false,
        };
        let frame = view.frame(game, 80, 24);
        let packed = |text: &str| text.split_whitespace().collect::<String>();
        assert!(packed(&frame).contains(&packed(text)), "{text}\n{frame}");
    }

    /// The log also keeps the Korean words, with BN's name of the item.
    fn said_in_korean(game: &Session, text: &str) {
        let mut log = game.history.rows();
        assert!(log.any(|(_, it)| it.message.text(Language::Ko).contains(text)));
    }

    /// Every frame fits both sizes and languages and holds the text.
    pub(crate) fn check_frames(game: &Session, shown: [&str; 2]) {
        let packed = |text: &str| text.split_whitespace().collect::<String>();
        for (language, shown) in [Language::Ko, Language::En].into_iter().zip(shown) {
            for (cols, rows) in [(56, 21), (80, 24)] {
                let view = View {
                    language,
                    color: false,
                };
                let frame = view.frame(game, cols, rows);
                assert!(frame.lines().count() <= usize::from(rows), "{frame}");
                assert!(
                    frame.lines().all(|l| l.width() <= usize::from(cols)),
                    "{frame}"
                );
                assert!(packed(&frame).contains(&packed(shown)), "{shown}\n{frame}");
            }
        }
    }

    /// The towel, the diving tank and the oxygen bottle run from the use menu.
    /// A save keeps the running regulator and the history replays to the same
    /// game, so the whole path from the command to the rule is covered.
    #[test]
    fn a_towel_a_tank_and_a_bottle_are_used_from_the_menu() {
        let items = ["towel", "towel_wet", "small_scuba_tank", "oxygen_tank"];
        let (mut game, ids) = game(&items);
        let [towel, wet, tank, bottle] = ids[..] else {
            unreachable!()
        };
        let mut table = Table::new(&game);

        let row = row_of(&game, towel, "TOWEL");
        pick(&mut table, row, &mut game);
        said(&game, "You are already dry, the towel does nothing.");
        said_in_korean(&game, "이미 말라 있어 수건은(는) 소용없습니다.");

        let uses = game.mission.world.item_uses();
        let soaked = uses.iter().find(|it| it.item == wet).unwrap();
        assert!(soaked.denial.is_some());

        // BN asks to wear the tank first; the reason is on the screen.
        game.open_panel(PANEL.id).unwrap();
        let row = row_of(&game, tank, "DIVE_TANK");
        assert!(game.choose(PANEL.id, row, Deed::Act('.')).is_err());
        game.cancel();
        game.replay(&format!("i;{tank}e~")).unwrap();
        assert!(game.mission.world.worn_armor_ids().any(|id| id == tank));

        let mut table = Table::new(&game);
        pick(&mut table, row_of(&game, tank, "DIVE_TANK"), &mut game);
        assert_eq!(game.mission.world.active_dive_tank(), Some(tank));
        said(&game, "You turn on the small scuba tank.");
        said_in_korean(&game, "소형 스쿠버 탱크: 조절기를 켰습니다.");
        let mut game = reload(&game);
        assert_eq!(game.mission.world.active_dive_tank(), Some(tank));
        let mut table = Table::new(&game);
        pick(&mut table, row_of(&game, tank, "DIVE_TANK"), &mut game);
        assert_eq!(game.mission.world.active_dive_tank(), None);

        let row = row_of(&game, bottle, "OXYGEN_BOTTLE");
        let before = game.mission.world.tool_charges(bottle).unwrap();
        let then = game.mission.world.elapsed_moves();
        pick(&mut table, row, &mut game);
        assert_eq!(game.mission.world.tool_charges(bottle), Some(before - 1));
        assert!(game.mission.world.elapsed_moves() > then);
        said(&game, "You breathe deeply from the oxygen tank.");
        said_in_korean(&game, "산소 탱크에서 깊이 들이쉽니다.");

        let (mut again, _) = self::game(&items);
        again.replay(&game.commands).unwrap();
        game.cancel();
        again.cancel();
        assert_same(&again, &game, &game.commands);
    }

    /// The reason why a wet towel cannot be used is on the screen.
    #[test]
    fn a_wet_towel_says_why_it_cannot_dry() {
        let (mut game, _) = game(&["towel_wet"]);
        game.open_panel(PANEL.id).unwrap();
        check_frames(&game, ["너무 젖어", "too wet to soak up"]);
    }
}

#[cfg(test)]
mod more_tests {
    use super::tests::{check_frames, game, pick, reload, row_of, said};
    use super::*;
    use crate::{
        client::{
            tests::{assert_same, Table},
            Input,
        },
        controls::{panels::Deed, uses::PANEL},
    };
    use crt_core::{Direction, CAMERA_WIPE_SLOT};

    /// Without a body the kit asks for the survivor's own blood, as BN does. No
    /// is chosen first and draws nothing. Yes fills the tube, and a full tube
    /// says so. The history replays to the same game.
    #[test]
    fn the_kit_draws_blood_from_the_menu() {
        let (mut game, ids) = game(&["vacutainer"]);
        game.open_panel(PANEL.id).unwrap();
        check_frames(&game, ["자신의 피를 뽑습니다", "Draw your own blood"]);
        game.cancel();
        let mut table = Table::new(&game);
        let row = row_of(&game, ids[0], "BLOOD_DRAW");
        pick(&mut table, row, &mut game);
        check_frames(&game, ["자신의 피를 뽑습니까?", "Draw your own blood?"]);
        table.press(Input::Enter, &mut game);
        assert!(game.panel().is_none());
        assert!(game.mission.world.contents(ids[0]).is_none());
        pick(&mut table, row, &mut game);
        table.press(Input::Char('y'), &mut game);
        said(&game, "You drew your own blood");
        assert!(game.mission.world.contents(ids[0]).is_some());
        let game_again = reload(&game);
        assert_same(&game, &game_again, "saved");
        game.cancel();
        game.open_panel(PANEL.id).unwrap();
        check_frames(&game, ["가득 차 있습니다", "is full!"]);
        game.cancel();
        let (mut again, _) = self::game(&["vacutainer"]);
        again.replay(&game.commands).unwrap();
        again.cancel();
        assert_same(&again, &game, &game.commands);
    }

    /// A camera that holds photographs has a row that erases them.
    #[test]
    fn a_camera_with_photos_can_be_wiped() {
        // A camera takes its power from a carried cell.
        let loaded = || {
            let (mut game, ids) = game(&["camera", "light_battery_cell"]);
            game.mission.world.set_initial_charge(ids[1], 50).unwrap();
            (game, ids)
        };
        let (mut game, ids) = loaded();
        let camera = ids[0];
        let wipes = |game: &Session| {
            let uses = game.mission.world.item_uses();
            uses.iter()
                .find(|it| it.slot >= CAMERA_WIPE_SLOT)
                .map(|it| crate::controls::uses::row(it).unwrap())
        };
        assert!(wipes(&game).is_none(), "no photographs yet");
        let mut table = Table::new(&game);
        pick(&mut table, row_of(&game, camera, "CAMERA"), &mut game);
        assert!(!game.mission.world.camera_photos(camera).is_empty());
        let row = wipes(&game).expect("a row");
        game.cancel();
        game.open_panel(PANEL.id).unwrap();
        check_frames(&game, ["저장 공간 지우기", "Wipe storage"]);
        game.cancel();
        let mut table = Table::new(&game);
        pick(&mut table, row, &mut game);
        assert!(game.mission.world.camera_photos(camera).is_empty());
        said(&game, "You have successfully wiped the camera's storage.");
        let (mut again, _) = loaded();
        again.replay(&game.commands).unwrap();
        game.cancel();
        again.cancel();
        assert_same(&again, &game, &game.commands);
    }

    /// Pet food is offered only when a person stands beside the survivor. The
    /// menu asks for the square and then BN's question, which starts on No. Yes
    /// uses the food up, and the history replays to the same game.
    #[test]
    fn pet_food_is_put_into_a_persons_mouth() {
        let offered = |game: &Session, item: u64| {
            let uses = game.mission.world.item_uses();
            uses.iter()
                .any(|it| it.item == item && it.action.action == "PETFOOD")
        };
        // The campaign starts beside a scavenger. Two steps west leave them.
        let (mut away, ids) = game(&["dogfood"]);
        assert!(offered(&away, ids[0]));
        for _ in 0..2 {
            away.mission
                .world
                .apply(crt_core::Action::Step(Direction::West));
        }
        assert!(!offered(&away, ids[0]), "nobody there");
        let (mut game, ids) = game(&["dogfood"]);
        let food = ids[0];
        let at = game
            .mission
            .world
            .npcs()
            .next()
            .expect("a resident")
            .position;
        let row = row_of(&game, food, "PETFOOD");
        game.open_panel(PANEL.id).unwrap();
        let mut table = Table::new(&game);
        for (key, left) in [(Input::Enter, true), (Input::Char('y'), false)] {
            if !left {
                // The log keeps the answer No, and a replay does not know it.
                (game, _) = self::game(&["dogfood"]);
            }
            game.open_panel(PANEL.id).unwrap();
            game.choose(PANEL.id, row, Deed::Act('.')).unwrap();
            game.choose(PANEL.id, row, Deed::Square(at)).unwrap();
            let asked = ["정말 사람에게", "Are you sure you want to feed a person"];
            check_frames(&game, asked);
            table.press(key, &mut game);
            assert!(game.panel().is_none());
            assert_eq!(game.mission.world.instance(food).is_some(), left);
        }
        let history = game.commands.clone();
        let (mut again, _) = self::game(&["dogfood"]);
        again.replay(&history).unwrap();
        game.cancel();
        again.cancel();
        assert_same(&again, &game, &history);
    }
}
