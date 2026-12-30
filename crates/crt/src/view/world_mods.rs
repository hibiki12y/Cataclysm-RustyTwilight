//! `worldfactory::show_active_world_mods`: the mods of this world, in order.

use anyhow::ensure;

use super::{
    look::sheet::SheetLine,
    panels::{ListPanel, PanelRow},
    Language,
};
use crate::controls::{
    panels::{Deed, PanelDef, Step, SELECT},
    PanelMenu, Session,
};

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "world-mods",
    key: None,
    label: ("활성화된 모드 목록", "Active World Mods"),
    available: |game| game.mission.scenario_world(),
    open: |_| Step::Free,
    content,
    choose,
};

const GROUP: u8 = 5;
const OBSOLETE: u8 = 8;
const NAME: u8 = 15;

/// `get_mod_list_categories`: the heading of a group in both languages.
fn heading(category: &str, language: Language) -> &'static str {
    let (ko, en) = match category {
        "core" => ("핵심 게임 데이터", "CORE GAME DATA"),
        "content" => ("컨텐츠 팩", "CONTENT PACKS"),
        "items" => ("물품 추가 모드", "ITEM ADDITION MODS"),
        "creatures" => ("생물 추가 모드", "CREATURE MODS"),
        "misc_additions" => ("기타 추가 모드", "MISC ADDITIONS"),
        "buildings" => ("건물 추가 모드", "BUILDINGS MODS"),
        "vehicles" => ("차량 추가 모드", "VEHICLE MODS"),
        "rebalance" => ("난이도 재조정 모드", "REBALANCING MODS"),
        "magical" => ("마법 추가 모드", "MAGICAL MODS"),
        "item_exclude" => ("물품 제거 모드", "ITEM EXCLUSION MODS"),
        "monster_exclude" => ("괴물 제거 모드", "MONSTER EXCLUSION MODS"),
        "graphical" => ("그래픽 모드", "GRAPHICAL MODS"),
        _ => ("카테고리 없음", "NO CATEGORY"),
    };
    language.text(ko, en)
}

/// The group and the line of each mod. Data without a mod list is the core.
fn mods(game: &Session, language: Language) -> Vec<(&'static str, SheetLine)> {
    let mods = game.mission.world.map().catalog().mods();
    if mods.is_empty() {
        let core = SheetLine::new("Bright Nights [bn]", NAME);
        return vec![(heading("core", language), core)];
    }
    let line = |info: &crt_core::mods::ModInfo| {
        let name = language.translate_block(&info.name, None);
        let (mark, fg) = if info.obsolete {
            ("*", OBSOLETE)
        } else {
            ("", NAME)
        };
        SheetLine::new(format!("{name} [{}]{mark}", info.id), fg)
    };
    mods.iter()
        .map(|info| (heading(&info.category, language), line(info)))
        .collect()
}

fn content(game: &Session, _: &PanelMenu, language: Language) -> ListPanel {
    let title = language.text("활성화된 모드 목록", "ACTIVE WORLD MODS");
    let mut list = ListPanel::new(PANEL.id, title);
    let mut group = "";
    for (id, (heading, line)) in (1..).zip(mods(game, language)) {
        let mut row = PanelRow::new(id, [line.text.clone()]);
        // A heading stands above each run of mods of the same group.
        if group != heading {
            row.lines.push(SheetLine::new(heading, GROUP));
            group = heading;
        }
        row.lines.push(line);
        list.rows.push(row);
    }
    list.action('.', language.text("닫기", "Close"));
    list
}

/// As in BN, Enter closes the list like Escape.
fn choose(game: &mut Session, row: u64, deed: &Deed) -> anyhow::Result<Step> {
    ensure!(
        matches!(deed, Deed::Act('.' | SELECT)),
        "the list only shows the mods"
    );
    let count = game.mission.world.map().catalog().mods().len().max(1);
    ensure!((1..=count as u64).contains(&row), "no such mod");
    Ok(match deed {
        Deed::Act('.') => Step::Close,
        _ => Step::Free,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::{
        tests::{shelter, Table},
        Command, Input,
    };

    /// What: the list of a world without mods. Why: it must open from the
    /// pause menu, name the core, and close with Enter without a turn.
    /// How: open the panel, read its rows, and press Enter as a player does.
    #[test]
    fn the_core_is_listed_and_enter_closes_the_list() {
        let mut game = shelter();
        let mut table = Table::new(&game);
        let id = PANEL.id.into();
        table.done(Command::Panel { id }, &mut game);
        let menu = game.panel().expect("an open list");
        let list = content(&game, menu, Language::En);
        let lines: Vec<_> = list.rows[0]
            .lines
            .iter()
            .map(|l| (&*l.text, l.fg))
            .collect();
        assert_eq!(lines[0], ("CORE GAME DATA", GROUP));
        assert!(lines[1].0.ends_with("[bn]"), "{lines:?}");
        table.press(Input::Enter, &mut game);
        assert!(game.panel().is_none());
        assert_eq!(game.mission.world.elapsed_moves(), 0);
    }
}
