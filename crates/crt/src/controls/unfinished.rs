//! The list of unfinished items: go on with one or take it apart.
use anyhow::{bail, Context, Result};
use crt_core::gates;

use super::{
    panels::{Deed, PanelDef, Step},
    Session,
};
use crate::view::unfinished::{list, taken_apart, worked};

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "unfinished-craft",
    key: None,
    label: ("만들던 물품", "Unfinished items"),
    // Not by the items in reach: an open list must stay loadable when the
    // last one is used.
    available: |game| {
        let world = &game.mission.world;
        world.in_wave(gates::B_CRAFT_IN_PROGRESS_RESUME)
            && game.mission.recipes().is_some()
            && !game.mission.phase.finished()
            && world.survivor().is_some()
            && !world.boarded_vehicle().is_some_and(|v| v.speed != 0)
    },
    open: |_| Step::Free,
    content: list,
    choose,
};

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    match deed {
        Deed::Act('.') => {
            let look = super::rest::Look::new(&game.mission.world);
            game.mission.resume_item(row)?;
            game.ask_about(&look, super::interrupt::Task::Craft);
            // The message must be built before `tell` drops the report.
            if let Some(message) = worked(&game.mission) {
                game.tell(message);
            }
        }
        Deed::Act('x') => {
            let world = &mut game.mission.world;
            let craft = world.item_state(row).and_then(|s| s.craft.as_deref());
            let craft = craft.context("this item holds no work")?.clone();
            world.take_apart_craft(row)?;
            let message = taken_apart(world, &craft);
            game.tell(message);
        }
        _ => bail!("no such action"),
    }
    Ok(Step::Changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        checkpoint,
        client::{
            tests::{assert_same, checkout, encode, Table},
            Command, Refused,
        },
        controls::panels::SELECT,
        mission::{CampaignRules, Start},
        view::{Language, View},
    };
    use crt_core::{
        character::{StartingItem, UnfinishedCraft},
        Survivor, Wave,
    };
    use serde_json::json;
    use unicode_width::UnicodeWidthStr;

    /// A new campaign with a knife in the bag.
    fn game(rules: CampaignRules) -> Session<'static> {
        let (data, maps) = checkout();
        let start = Start {
            campaign: true,
            campaign_rules: rules,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        };
        let mut game = Session::new(start.build(data, Some(maps)).unwrap());
        give(&mut game, "pockknife");
        game
    }

    /// The save rebuilds the start of a campaign and compares it, so an item
    /// can come into the bag only after that.
    fn give(game: &mut Session, id: &str) -> u64 {
        let world = &mut game.mission.world;
        let kind = world.map().catalog().item_kind(id).unwrap();
        world.give_starting_item(kind).unwrap()
    }

    /// A pointy stick at one half, with `sticks` inside.
    fn half_done(recipe: &str, sticks: u32) -> UnfinishedCraft {
        UnfinishedCraft {
            recipe: recipe.into(),
            batch: 1,
            counter: UnfinishedCraft::FULL / 2,
            failure: None,
            needed: [("stick".into(), 1)].into(),
            parts: vec![StartingItem {
                id: "stick".into(),
                count: sticks,
                ..Default::default()
            }],
            tools: Vec::new(),
            prepaid: false,
        }
    }

    fn with_item(state: UnfinishedCraft) -> (Session<'static>, u64) {
        let mut game = game(CampaignRules::default());
        let id = give(&mut game, "craft");
        game.mission
            .world
            .update_item_state(id, |s| s.craft = Some(Box::new(state)))
            .unwrap();
        (game, id)
    }

    fn send(table: &mut Table, command: serde_json::Value, game: &mut Session<'static>) {
        let command: Command = serde_json::from_value(command).unwrap();
        table.done(command, game);
    }

    fn reload(game: &Session) -> Session<'static> {
        let (data, maps) = checkout();
        checkpoint::decode_with_maps(&encode(game), data, maps).unwrap()
    }

    /// Every frame in both languages at both sizes holds the whole text of
    /// `shown` and nothing is cut off at the edge.
    fn check_frames(game: &Session, shown: impl Fn(Language) -> Vec<String>) {
        for language in [Language::Ko, Language::En] {
            for (cols, rows) in [(56, 21), (80, 24)] {
                let view = View {
                    language,
                    color: false,
                };
                let frame = view.frame(game, cols, rows);
                assert!(frame.lines().count() <= usize::from(rows), "{frame}");
                for line in frame.lines() {
                    assert!(line.width() <= usize::from(cols), "{line:?}\n{frame}");
                }
                let packed = |text: &str| text.split_whitespace().collect::<String>();
                for text in shown(language) {
                    assert!(packed(&frame).contains(&packed(&text)), "{text}\n{frame}");
                }
            }
        }
    }

    fn holds(game: &Session, kind: &str) -> usize {
        let world = &game.mission.world;
        world
            .instances()
            .filter(|it| world.item_id(it.kind) == kind)
            .count()
    }

    /// What: the list shows the item, JSON commands continue it, and the
    /// result is told. Why: the only way to reach the rule in play. How: a
    /// half done pointy stick, saved before and after, then replayed.
    #[test]
    fn an_item_is_listed_continued_saved_and_replayed() {
        let start = || with_item(half_done("pointy_stick", 1));
        let (mut game, id) = start();
        let mut table = Table::new(&game);
        send(
            &mut table,
            json!({"cmd": "panel", "id": "unfinished-craft"}),
            &mut game,
        );
        let recipes = game.mission.recipes().unwrap();
        let moves = game.mission.world.unfinished_items(recipes)[0]
            .moves
            .unwrap();
        check_frames(&game, |language| {
            vec![
                language.text("만들던 물품", "Unfinished items").into(),
                "50%".into(),
                language.text("10분까지 계속", "Work up to 10 min").into(),
                language.text("해체", "Take apart").into(),
            ]
        });
        assert_same(&game, &reload(&game), "open list");
        let before = game.mission.world.elapsed_moves();
        let choose = |action: char| {
            json!({"cmd": "choose", "panel": "unfinished-craft", "row": id,
                "action": action.to_string()})
        };
        send(&mut table, choose('.'), &mut game);
        assert_eq!(
            game.mission.world.elapsed_moves() - before,
            u64::from(moves)
        );
        assert_eq!(holds(&game, "pointy_stick"), 1);
        assert_eq!(holds(&game, "craft"), 0);
        assert_eq!(game.commands(), format!("{{unfinished-craft:{id}:.}}"));
        let told =
            |language: Language| vec![language.text("뾰족한 막대기", "pointy stick").to_owned()];
        check_frames(&game, told);
        check_frames(&reload(&game), told);
        let (mut copy, _) = start();
        copy.replay(game.commands()).unwrap();
        send(&mut table, json!({"cmd": "back"}), &mut game);
        assert_same(&game, &copy, "replayed");
    }

    /// What: taking apart returns the stick once. Why: acceptance 2. How:
    /// the same row twice.
    #[test]
    fn an_item_is_taken_apart_once() {
        let (mut game, id) = with_item(half_done("pointy_stick", 1));
        let mut table = Table::new(&game);
        game.open_panel(PANEL.id).unwrap();
        let sticks = holds(&game, "stick");
        game.pick(PANEL.id, id, 'x').unwrap();
        assert_eq!(holds(&game, "stick"), sticks + 1);
        assert_eq!(holds(&game, "craft"), 0);
        assert_same(&game, &reload(&game), "taken apart");
        let again = Command::Choose {
            panel: PANEL.id.into(),
            row: id,
            action: 'x',
        };
        table.refused(again, &mut game, Refused::Gone);
        assert_eq!(holds(&game, "stick"), sticks + 1);
    }

    /// What: a row that cannot go on says why, refuses '.', and can still be
    /// taken apart. Why: a disabled row would refuse both. How: one state for
    /// each reason that play can make.
    #[test]
    fn a_stuck_item_says_why_and_can_be_taken_apart() {
        let cases = [
            (
                half_done("gone", 1),
                "이 게임에 없는 제작법입니다. 해체만 할 수 있습니다.",
                "The recipe is not in this game. You can only take it apart.",
            ),
            (
                half_done("pointy_stick", 2),
                "제작법이 바뀌었습니다. 해체만 할 수 있습니다.",
                "The recipe has changed. You can only take it apart.",
            ),
        ];
        for (state, ko, en) in cases {
            let start = || with_item(state.clone());
            let (mut game, id) = start();
            game.open_panel(PANEL.id).unwrap();
            game.pick(PANEL.id, id, SELECT).unwrap();
            check_frames(&game, |language| vec![language.text(ko, en).to_owned()]);
            let before = encode(&game);
            assert!(game.pick(PANEL.id, id, '.').is_err());
            assert!(encode(&game) == before);
            let (mut copy, _) = start();
            assert!(copy
                .replay(&format!("{{unfinished-craft:{id}:.}}"))
                .is_err());
            game.pick(PANEL.id, id, 'x').unwrap();
            assert_eq!(holds(&game, "craft"), 0);
        }
    }

    /// What: the inventory names the item as BN does, also with a label.
    /// Why: acceptance 4, and item::tname asks is_craft before the label.
    /// How: a batch of two, read from the frame of the inventory.
    #[test]
    fn an_unfinished_item_is_named_as_in_bn() {
        let mut state = half_done("pointy_stick", 2);
        state.batch = 2;
        state.needed = [("stick".into(), 2)].into();
        let (mut game, id) = with_item(state);
        game.mission
            .world
            .update_item_state(id, |s| {
                s.vars.insert("item_label".into(), "keepsake".into());
            })
            .unwrap();
        let mut table = Table::new(&game);
        send(&mut table, json!({"cmd": "open", "key": "i"}), &mut game);
        for (language, name) in [
            (Language::En, "in progress pointy stick (2) (50%)"),
            (Language::Ko, "뾰족한 막대기 (2) (제작 중 50%)"),
        ] {
            let view = View {
                language,
                color: false,
            };
            let frame = view.frame(&game, 120, 40);
            assert!(frame.contains(name), "{frame}");
            assert!(!frame.contains("keepsake"), "{frame}");
        }
    }

    /// What: a gun inside weighs and bulks what the loose gun does. Why: BN
    /// adds item::weight and item::volume of the parts, built-in mods and
    /// their factors included. How: hk_mp5k with its folding stock and grip.
    #[test]
    fn a_gun_inside_keeps_its_size() {
        let mut state = half_done("briefcase_smg", 1);
        state.parts[0].id = "hk_mp5k".into();
        let (mut game, id) = with_item(state);
        let gun = give(&mut game, "hk_mp5k");
        let world = &game.mission.world;
        let size = |id| world.dimensions(world.instance(id).unwrap());
        assert_eq!(size(id), size(gun));
        assert_eq!((size(id).0 / 1_000, size(id).1), (2_428, 1_293));
    }

    /// What: a campaign of 0.209.0 has no such list, not even in a replay.
    /// Why: the gate. How: open and replay.
    #[test]
    fn an_earlier_campaign_has_no_list() {
        let older = CampaignRules::Wave(Wave::of_release("0.209.0").unwrap());
        let mut game = game(older);
        assert!(game.lists().all(|def| def.id != PANEL.id));
        assert!(game.open_panel(PANEL.id).is_err());
        assert!(game.replay("{unfinished-craft:1:x}").is_err());
        assert_same(&game, &reload(&game), "older");
    }
}
