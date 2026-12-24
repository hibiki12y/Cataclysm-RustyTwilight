//! The uses of the use menu that run through their own calls: the towel, the
//! regulator of a diving tank and the oxygen bottle. The words are BN's.

use anyhow::{anyhow, Result};
use crt_core::{Item, OxygenEffect, TowelOutcome, World};

use super::{panels::Step, Session};
use crate::{messages::Message, view::marks::Tone};

/// Whether `choose` takes the action.
pub(super) fn handles(action: &str) -> bool {
    matches!(action, "TOWEL" | "DIVE_TANK" | "OXYGEN_BOTTLE")
}

fn name(world: &World, kind: Item) -> String {
    let def = world.item_definition(kind);
    def.map_or(world.item_id(kind), |def| &def.name).to_owned()
}

pub(super) fn choose(game: &mut Session, item: u64, action: &str) -> Result<Step> {
    let world = &mut game.mission.world;
    let kind = world.instance(item).map(|it| it.kind);
    let item_name = kind.map_or_else(String::new, |kind| name(world, kind));
    let message = match action {
        "TOWEL" => towel(world.use_towel(item)?, &item_name),
        "DIVE_TANK" => {
            let on = world
                .use_dive_tank(item)
                .map_err(|_| anyhow!("the tank cannot be used now"))?;
            if on {
                Message::new(
                    Tone::Good,
                    &format!("{item_name}: 조절기를 켰습니다."),
                    &format!("You turn on the {item_name}."),
                )
            } else {
                Message::new(
                    Tone::Plain,
                    &format!("{item_name}: 조절기를 끄고 뗐습니다."),
                    &format!("You turn off the regulator and remove the {item_name}."),
                )
            }
        }
        "OXYGEN_BOTTLE" => {
            let effect = world
                .use_oxygen_bottle(item)
                .map_err(|_| anyhow!("the bottle cannot be used now"))?;
            breath(effect, &item_name)
        }
        _ => return Err(anyhow!("no such action")),
    };
    game.tell(message);
    Ok(Step::Changed)
}

fn towel(outcome: TowelOutcome, towel: &str) -> Message {
    let (tone, ko, en) = match outcome {
        TowelOutcome::AlreadyWet => (
            Tone::Warn,
            format!("{towel}: 너무 젖어 더 닦을 수 없습니다."),
            format!("That {towel} is too wet to soak up any more liquid!"),
        ),
        TowelOutcome::CleanedEffects => (
            Tone::Good,
            format!("{towel}(으)로 몸을 닦아 점액투성이가 되었습니다."),
            format!("You use the {towel} to clean yourself off, saturating it with slime!"),
        ),
        TowelOutcome::Dried => (
            Tone::Good,
            format!("{towel}(으)로 몸을 말렸습니다."),
            format!("You use the {towel} to dry off, saturating it with water!"),
        ),
        TowelOutcome::AlreadyDry => (
            Tone::Plain,
            format!("이미 말라 있어 {towel}은(는) 소용없습니다."),
            format!("You are already dry, the {towel} does nothing."),
        ),
    };
    Message::new(tone, &ko, &en)
}

fn breath(effect: OxygenEffect, bottle: &str) -> Message {
    let (ko, en) = match effect {
        OxygenEffect::ClearedSmoke => ("연기가 가셨습니다.", "The smoke clears."),
        OxygenEffect::ClearedTeargas => ("최루 가스가 가셨습니다.", "The tear gas clears."),
        OxygenEffect::ClearedAsthma => ("천식이 가라앉았습니다.", "Your asthma eases."),
        OxygenEffect::Stimulated => ("정신이 맑아집니다.", "You feel more alert."),
        OxygenEffect::PainkillerOnly => ("통증이 덜합니다.", "The pain eases."),
    };
    Message::new(
        Tone::Good,
        &format!("{bottle}에서 깊이 들이쉽니다. {ko}"),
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
