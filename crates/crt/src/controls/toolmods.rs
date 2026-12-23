//! The list of tool modifications: fit a mod or take one out. The rules are in
//! `world::items::toolmods` of the core.
use anyhow::{bail, Context, Result};
use crt_core::ToolModJob;

use super::{
    panels::{Deed, PanelDef, Step},
    Session,
};
use crate::view::toolmods::{self, content};

/// Physical ids from here on share no row with a tool.
const HALF: u64 = 1 << 32;

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "tool-mods",
    key: None,
    label: ("공구 개조", "Tool modifications"),
    available,
    open: |_| Step::Free,
    content,
    choose,
};

fn available(game: &Session) -> bool {
    let world = &game.mission.world;
    world.toolmods_enabled()
        && game.mission.recipes().is_some()
        && !game.mission.phase.finished()
        && world.survivor().is_some()
        && !world.boarded_vehicle().is_some_and(|v| v.speed != 0)
}

/// The row of a removal is the tool. That of a fit holds the mod above it.
pub(crate) fn row(tool: u64, job: ToolModJob) -> Option<u64> {
    let part = match job {
        ToolModJob::Fit { part } => part,
        ToolModJob::Remove => 0,
    };
    if tool < HALF && part < HALF {
        Some(part * HALF + tool)
    } else {
        None
    }
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    if *deed != Deed::Act('.') {
        bail!("no such action");
    }
    let (part, tool) = (row / HALF, row % HALF);
    let job = if part == 0 {
        ToolModJob::Remove
    } else {
        ToolModJob::Fit { part }
    };
    let recipes = game.mission.recipes().context("no tool data")?;
    let report = game.mission.world.work_on_toolmod(recipes, tool, job)?;
    let message = toolmods::done(&game.mission.world, &report);
    game.tell(message);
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
        view::{panels::current, Language, View},
    };
    use crt_core::{character::FittedToolMod, Survivor, Wave};
    use serde_json::json;
    use unicode_width::UnicodeWidthStr;

    const MOD: &str = "magazine_battery_medium_mod";

    fn game(rules: CampaignRules, items: &[&str]) -> (Session<'static>, Vec<u64>) {
        let (data, maps) = checkout();
        let start = Start {
            campaign: true,
            campaign_rules: rules,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        };
        let mut game = Session::new(start.build(data, Some(maps)).unwrap());
        let ids = items
            .iter()
            .map(|id| {
                let world = &mut game.mission.world;
                let kind = world.map().catalog().item_kind(id).unwrap();
                world.give_starting_item(kind).unwrap()
            })
            .collect();
        (game, ids)
    }

    fn reload(game: &Session) -> Session<'static> {
        let (data, maps) = checkout();
        checkpoint::decode_with_maps(&encode(game), data, maps).unwrap()
    }

    /// Every frame in both languages at both sizes. Nothing may be cut off at
    /// the edge, and the whole text of `shown` must be there.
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

    /// Show the row and check that its whole detail is on the screen.
    fn check_row(game: &mut Session, id: u64, detail: impl Fn(Language) -> &'static str) {
        game.pick(PANEL.id, id, SELECT).unwrap();
        check_frames(game, |language| {
            let list = current(game, language).unwrap();
            let found = list.rows.into_iter().find(|r| r.id == id).unwrap();
            assert!(found.detail.contains(detail(language)), "{}", found.detail);
            vec![found.detail]
        });
    }

    fn send(table: &mut Table, command: serde_json::Value, game: &mut Session<'static>) {
        let command: Command = serde_json::from_value(command).unwrap();
        table.done(command, game);
    }

    /// Fit the medium cell mod to a flashlight by JSON commands. The list warns
    /// that it is permanent, the pack then shows `+1`, and the save and a
    /// replay of the history end in the same game.
    #[test]
    fn a_fit_is_saved_and_replayed() {
        let items = ["backpack", "flashlight", MOD];
        let start = || game(CampaignRules::default(), &items);
        let (mut game, ids) = start();
        let mut table = Table::new(&game);
        send(
            &mut table,
            json!({"cmd": "panel", "id": PANEL.id}),
            &mut game,
        );
        let id = row(ids[1], ToolModJob::Fit { part: ids[2] }).unwrap();
        check_row(&mut game, id, |language| {
            language.text("영구 장착", "Permanent")
        });
        let choose = json!({"cmd": "choose", "panel": PANEL.id, "row": id, "action": "."});
        send(&mut table, choose, &mut game);
        assert_eq!(game.mission.world.toolmods(ids[1]).len(), 1);
        check_frames(&game, |language| {
            let text = language.text("개조를 달았습니다:", "You fit the");
            vec![text.to_owned()]
        });
        let copy = reload(&game);
        assert_same(&game, &copy, "saved");
        assert_eq!(game.commands(), format!("{{tool-mods:{id}:.}}"));
        let (mut copy, _) = start();
        copy.replay(game.commands()).unwrap();
        send(&mut table, json!({"cmd": "back"}), &mut game);
        assert_same(&game, &copy, "replayed");
    }

    /// The list names the charge that is thrown away. A removable mod without
    /// a screwdriver says why and cannot be chosen.
    #[test]
    fn the_list_tells_the_cost_and_the_reason() {
        let items = ["backpack", "elec_shears", MOD, "flashlight"];
        let (mut game, ids) = game(CampaignRules::default(), &items);
        let world = &mut game.mission.world;
        world.set_initial_charge(ids[1], 100).unwrap();
        world
            .update_item_state(ids[3], |s| {
                s.toolmods.push(FittedToolMod {
                    id: MOD.into(),
                    ..Default::default()
                });
            })
            .unwrap();
        let mut table = Table::new(&game);
        game.open_panel(PANEL.id).unwrap();
        let fit = row(ids[1], ToolModJob::Fit { part: ids[2] }).unwrap();
        check_row(&mut game, fit, |language| {
            language.text("충전량 100", "100 charges")
        });
        let remove = row(ids[3], ToolModJob::Remove).unwrap();
        check_row(&mut game, remove, |language| {
            language.text("나사를 돌릴 공구", "screwdriver")
        });
        let before = encode(&game);
        let act = Command::Choose {
            panel: PANEL.id.into(),
            row: remove,
            action: '.',
        };
        table.refused(act, &mut game, Refused::NotNow);
        assert!(encode(&game) == before);
    }

    /// A campaign of 0.209.0 has no list, not even for a replay.
    #[test]
    fn an_earlier_campaign_has_no_tool_list() {
        let older = CampaignRules::Wave(Wave::of_release("0.209.0").unwrap());
        let (mut game, ids) = game(older, &["flashlight", MOD]);
        assert!(game.lists().all(|def| def.id != PANEL.id));
        assert!(game.open_panel(PANEL.id).is_err());
        let id = row(ids[0], ToolModJob::Fit { part: ids[1] }).unwrap();
        assert!(game.replay(&format!("{{tool-mods:{id}:.}}")).is_err());
        assert!(game.mission.world.toolmods(ids[0]).is_empty());
        assert_same(&game, &reload(&game), "older");
    }
}
