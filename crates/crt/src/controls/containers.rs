//! The two container lists: what is inside what, and what can go in. The
//! rules are in `world::items::nesting` of the core.
use anyhow::{bail, Result};

use super::{
    panels::{Deed, PanelDef, Step},
    Session,
};
use crate::view::containers::{self, contents, put_list};

/// Physical ids above this share no row with a container.
const HALF: u64 = 1 << 32;

pub(crate) const CONTENTS: PanelDef = PanelDef {
    id: "containers",
    key: None,
    label: ("용기 내용물", "Container contents"),
    available,
    open: |_| Step::Free,
    content: contents,
    choose: choose_contents,
};

pub(crate) const PUT_IN: PanelDef = PanelDef {
    id: "put-in",
    key: None,
    label: ("용기에 넣기", "Put into a container"),
    available,
    open: |_| Step::Free,
    content: put_list,
    choose: choose_put,
};

fn available(game: &Session) -> bool {
    let world = &game.mission.world;
    world.in_wave(crt_core::gates::ITEMS_NESTED_STORAGE_CORE)
        && !game.mission.phase.finished()
        && world.survivor().is_some()
        && !world.boarded_vehicle().is_some_and(|v| v.speed != 0)
}

/// The row of the pair `item` into `container`.
pub(crate) fn pair(item: u64, container: u64) -> Option<u64> {
    if item < HALF && container < HALF {
        Some(item * HALF + container)
    } else {
        None
    }
}

fn choose_contents(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    let world = &mut game.mission.world;
    let report = match deed {
        Deed::Act('.') => world.take_out(row)?,
        Deed::Act('e') => world.empty_container(row)?,
        _ => bail!("no such action"),
    };
    let message = containers::taken(&game.mission.world, &report, *deed == Deed::Act('e'));
    game.tell(message);
    Ok(Step::Changed)
}

fn choose_put(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    if *deed != Deed::Act('.') {
        bail!("no such action");
    }
    let (item, container) = (row / HALF, row % HALF);
    let world = &mut game.mission.world;
    let report = world.put_in(item, container)?;
    let message = containers::stowed(&game.mission.world, &report);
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
    use crt_core::{Survivor, Wave};
    use serde_json::json;
    use unicode_width::UnicodeWidthStr;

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

    /// Every row can be shown with its detail.
    fn check_rows(game: &mut Session, panel: &str) {
        let rows: Vec<_> = current(game, Language::En)
            .unwrap()
            .rows
            .iter()
            .map(|r| r.id)
            .collect();
        assert!(!rows.is_empty());
        for row in rows {
            game.pick(panel, row, SELECT).unwrap();
            check_frames(game, |language| {
                let list = current(game, language).unwrap();
                let row = list.rows.into_iter().find(|r| r.id == row).unwrap();
                vec![row.detail]
            });
        }
    }

    fn choose(panel: &str, row: u64, action: char) -> serde_json::Value {
        json!({"cmd": "choose", "panel": panel, "row": row, "action": action.to_string()})
    }

    fn send(table: &mut Table, command: serde_json::Value, game: &mut Session<'static>) {
        let command: Command = serde_json::from_value(command).unwrap();
        table.done(command, game);
    }

    /// The longest name of a BN container that a player can fill.
    fn longest_container() -> String {
        let (data, _) = checkout();
        let mut best = (0, String::new());
        for id in data.item_ids() {
            let def = data.item_definition(id).unwrap();
            let usable = def.container.is_some_and(|s| !s.watertight || s.seals)
                && !def.count_by_charges
                && !def.flags.contains("DIGITAL_STORAGE")
                && !def.flags.contains("NO_DROP");
            if usable && def.name.width() > best.0 {
                best = (def.name.width(), id.to_owned());
            }
        }
        best.1
    }

    /// Put a hammer into a canvas sack and empty it, all by JSON commands. The
    /// save in the middle and a replay of the history end in the same game,
    /// and every row fits the screen, also with the longest container name.
    #[test]
    fn a_put_and_an_empty_are_saved_and_replayed() {
        let long = longest_container();
        let items = ["bag_canvas", "hammer", "backpack", long.as_str()];
        let start = || game(CampaignRules::default(), &items);
        let (mut game, ids) = start();
        let mut table = Table::new(&game);
        send(
            &mut table,
            json!({"cmd": "panel", "id": "put-in"}),
            &mut game,
        );
        let row = pair(ids[1], ids[0]).unwrap();
        check_rows(&mut game, "put-in");
        send(&mut table, choose("put-in", row, '.'), &mut game);
        check_frames(&game, |language| {
            vec![language
                .text("용기에 넣었습니다:", "You put the")
                .to_owned()]
        });
        assert_eq!(game.mission.world.nested(ids[0]).count(), 1);
        let mut game = {
            let copy = reload(&game);
            assert_same(&game, &copy, "saved in the middle");
            copy
        };
        send(&mut table, json!({"cmd": "back"}), &mut game);
        send(
            &mut table,
            json!({"cmd": "panel", "id": "containers"}),
            &mut game,
        );
        check_rows(&mut game, "containers");
        send(&mut table, choose("containers", ids[0], 'e'), &mut game);
        assert_eq!(game.mission.world.nested(ids[0]).count(), 0);
        assert_eq!(
            game.commands(),
            format!("{{put-in:{row}:.}}{{containers:{}:e}}", ids[0])
        );
        let (mut copy, _) = start();
        copy.replay(game.commands()).unwrap();
        send(&mut table, json!({"cmd": "back"}), &mut game);
        assert_same(&game, &copy, "replayed");
    }

    /// A pair that needs more room than there is shows the reason and cannot
    /// be chosen. A bucket has its reason in the list of contents, and a row
    /// that is gone says so.
    #[test]
    fn a_refused_pair_says_why() {
        let (mut game, ids) = game(
            CampaignRules::default(),
            &["box_small", "2x4", "bucket", "backpack"],
        );
        let mut table = Table::new(&game);
        game.open_panel(PUT_IN.id).unwrap();
        let row = pair(ids[1], ids[0]).unwrap();
        game.pick(PUT_IN.id, row, SELECT).unwrap();
        check_frames(&game, |language| {
            let text = language.text("공간이 부족합니다:", "Not enough space:");
            vec![text.to_owned()]
        });
        let bucket = pair(ids[1], ids[2]).unwrap();
        let list = current(&game, Language::En).unwrap();
        assert!(list.rows.iter().all(|r| r.id != bucket));
        let before = encode(&game);
        let act = |row| Command::Choose {
            panel: PUT_IN.id.into(),
            row,
            action: '.',
        };
        table.refused(act(row), &mut game, Refused::NotNow);
        table.refused(act(bucket), &mut game, Refused::Gone);
        assert!(encode(&game) == before);
        send(&mut table, json!({"cmd": "back"}), &mut game);
        // A bottle of water is not empty.
        let world = &mut game.mission.world;
        let at = world.player();
        let bottle = crt_core::Direction::ALL
            .into_iter()
            .filter_map(|d| at.neighbor(d))
            .find_map(|p| world.place_single_by_id(p, "bottle_plastic").ok())
            .expect("a free square beside the survivor");
        let water = world.map().catalog().item_kind("water_clean").unwrap();
        world.place_liquid(bottle, water, 1).unwrap();
        game.open_panel(CONTENTS.id).unwrap();
        game.pick(CONTENTS.id, bottle, SELECT).unwrap();
        check_frames(&game, |language| {
            let text = language.text("안에 액체가 있습니다.", "There is liquid inside.");
            vec![text.to_owned()]
        });
        game.pick(CONTENTS.id, ids[2], SELECT).unwrap();
        check_frames(&game, |language| {
            let text = language.text(
                "뚜껑이 없어 들면 쏟아집니다.",
                "It has no lid: the contents would spill.",
            );
            vec![text.to_owned()]
        });
    }

    /// A campaign of 0.209.0 has neither list, not even for a replay.
    #[test]
    fn an_earlier_campaign_has_no_container_lists() {
        let older = CampaignRules::Wave(Wave::of_release("0.209.0").unwrap());
        let (mut game, ids) = game(older, &["bag_canvas", "hammer"]);
        assert!(game
            .lists()
            .all(|def| def.id != CONTENTS.id && def.id != PUT_IN.id));
        assert!(game.open_panel(PUT_IN.id).is_err());
        let row = pair(ids[1], ids[0]).unwrap();
        assert!(game.replay(&format!("{{put-in:{row}:.}}")).is_err());
        assert_eq!(game.mission.world.nested(ids[0]).count(), 0);
        assert_same(&game, &reload(&game), "older");
    }

    /// What: `Container contents` reports liquid volume (`1500/1500 ml`) and
    /// names the liquid inside alongside `"There is liquid inside."`.
    /// Why: solid-only volume showed `0/1500 ml` for full canteens and bottles,
    /// misleading players trying to pour into an occupied vessel.
    /// How: fill a `canteen` with 6 charges of `water_clean` and inspect the
    /// rendered `containers` panel row in EN and KO.
    #[test]
    fn liquid_container_reports_filled_ml_and_liquid_name() {
        let (mut game, _) = game(CampaignRules::default(), &["backpack"]);
        let world = &mut game.mission.world;
        let at = world.player();
        let canteen = crt_core::Direction::ALL
            .into_iter()
            .filter_map(|d| at.neighbor(d))
            .find_map(|p| world.place_single_by_id(p, "canteen").ok())
            .expect("free square");
        let water = world.map().catalog().item_kind("water_clean").unwrap();
        world.place_liquid(canteen, water, 6).unwrap();
        game.open_panel(CONTENTS.id).unwrap();
        for language in [Language::En, Language::Ko] {
            let panel = current(&game, language).unwrap();
            let row = panel.rows.iter().find(|r| r.id == canteen).unwrap();
            assert_eq!(row.cells[1], "1500/1500 ml");
            assert!(row
                .detail
                .contains(language.text("안에 액체가 있습니다.", "There is liquid inside.")));
            assert!(row
                .detail
                .contains(language.text("깨끗한 물 ×6", "clean water ×6")));
        }
    }
}
