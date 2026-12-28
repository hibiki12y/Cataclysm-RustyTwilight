//! Direction prompts are free. After a choice use the original operation so a
//! door, a pickup, a peek and a job all have their usual history and costs.
mod examine;
mod liquid;
mod smash;
mod targets;

#[cfg(test)]
mod tests;

use crate::controls::Notice;
use anyhow::{bail, ensure, Context, Result};
use crt_core::{
    work::{Offer, Target, Worker},
    Direction, PeekBlock, Point, World,
};
use serde::{Deserialize, Serialize};

use super::{choose, Key, PANEL};
use crate::{
    controls::{
        community, console, direction_for_key,
        homestead::work,
        panels::{Deed, Page, PanelDef, Step},
        PanelMenu, Session,
    },
    messages::Message,
    view::{
        look,
        marks::Tone,
        panels::{ListPanel, ListTabs, PanelRow},
        Language,
    },
};

const ADJACENT: PanelDef = PanelDef {
    id: "examine",
    key: None,
    label: ("조사", "Examine"),
    available: |game| {
        game.mission.scenario_world()
            && !game.mission.phase.finished()
            && !game
                .mission
                .world
                .boarded_vehicle()
                .is_some_and(|v| v.speed != 0)
    },
    open: |game| Step::Square {
        from: game.mission.world.player(),
    },
    content: adjacent_list,
    // A prompt dispatches to the ordinary controls and has no record of its own.
    choose: |_, _, _| bail!("choose an adjacent square"),
};

pub(crate) const EXAMINE: PanelDef = PanelDef {
    choose: community::examine::apply,
    // The driver examines the controls on their own tile, even in motion.
    available: |game| {
        (ADJACENT.available)(game)
            || game.mission.scenario_world()
                && !game.mission.phase.finished()
                && game.mission.world.boarded_vehicle().is_some()
                && !game.mission.world.passenger_only()
    },
    ..ADJACENT
};

pub(crate) const PEEK: PanelDef = PanelDef {
    id: "peek",
    label: ("엿보기", "Peek"),
    ..ADJACENT
};

pub(crate) const JUMP: PanelDef = PanelDef {
    id: "jump",
    label: ("뛰어넘기", "Jump"),
    ..ADJACENT
};

pub(crate) const SMASH: PanelDef = PanelDef {
    id: "smash",
    label: ("강타", "Smash"),
    ..ADJACENT
};

pub(crate) const PICKUP: PanelDef = PanelDef {
    id: "pickup",
    label: ("지정한 칸에서 줍기", "Pick up from a square"),
    ..ADJACENT
};

pub(crate) const LIST_ITEMS: PanelDef = PanelDef {
    id: "listitems",
    label: ("주변 물품과 생물, 차량", "Items, creatures and vehicles"),
    open: |_| Step::Free,
    content: nearby_list,
    choose,
    ..ADJACENT
};

fn adjacent(here: Point, at: Point) -> bool {
    here.x.abs_diff(at.x) <= 1 && here.y.abs_diff(at.y) <= 1
}

impl PanelMenu {
    fn adjacent_prompt(&self) -> bool {
        matches!(
            self.id.as_str(),
            "examine" | "peek" | "pickup" | "jump" | "smash"
        )
    }

    fn examined_square(&self) -> Option<Point> {
        let page = self.pages.first()?;
        if self.pages.len() > 1 && self.id != EXAMINE.id {
            return None;
        }
        match Key::read(page.key)? {
            Key::Square(at) if page.row == 0 => Some(at),
            _ => None,
        }
    }

    pub(in crate::controls) fn valid_interaction(&self, game: &Session) -> bool {
        if !self.adjacent_prompt() {
            return true;
        }
        let world = &game.mission.world;
        if let Some(cursor) = self.cursor {
            return !cursor.area
                && cursor.at == world.player()
                && self.pages.is_empty()
                && self.row.is_none()
                && self.filter.is_empty();
        }
        if self.examined_npc().is_some() {
            return self.valid_npc_menu(game);
        }
        if let Some((id, at)) = self.examined_vehicle() {
            return game.vehicle_examine_target(id, at).is_some();
        }
        self.examined_square().is_some_and(|at| {
            adjacent(world.player(), at)
                && world.map().at(at).is_some()
                && (self.id == EXAMINE.id
                    && (liquid::valid_path(game, self, at)
                        || examine::valid_climb(game, self, at)
                        || examine::valid_hack_tools(game, self, at))
                    || self.id == JUMP.id
                        && leap(game, at)
                            .is_some_and(|offer| offer.plan.is_ok_and(|p| p.note.is_some())))
        })
    }
}

impl Session<'_> {
    /// BN examine shortcuts are case-sensitive. Resolve them against the same
    /// filtered rows as a click, before list navigation can consume w or s.
    pub(crate) fn examine_shortcut(&self, key: char) -> Option<(u64, char)> {
        let menu = self.panel()?;
        if menu.id != EXAMINE.id
            || menu.cursor.is_some()
            || menu.edit.is_some()
            || !key.is_ascii_alphanumeric()
        {
            return None;
        }
        let list = crate::view::panels::current(self, Language::default())?;
        let key = if matches!(key, 'Y' | 'N')
            && list.rows.len() == 2
            && list
                .rows
                .iter()
                .all(|row| matches!(row.shortcut, Some('y' | 'n')))
        {
            key.to_ascii_lowercase()
        } else {
            key
        };
        let row = list.rows.iter().find(|row| row.shortcut == Some(key))?;
        Some((
            row.id,
            if row.enabled {
                '.'
            } else {
                crate::controls::panels::SELECT
            },
        ))
    }

    pub(in crate::controls) fn begin_interaction(&mut self, id: &str) -> Result<()> {
        let manual = id.strip_suffix("_manual");
        match manual.unwrap_or(id) {
            "compare" => self.begin(PANEL.id, 0, Deed::Act('i')),
            id @ ("examine" | "pickup" | "jump") => self.begin_adjacent(id, manual.is_none()),
            "peek" | "listitems" => self.open_panel(id),
            _ => bail!("unknown interaction"),
        }
    }

    /// Free examination leaves the previous action and its cost intact.
    fn examine_message(&mut self, ko: &str, en: &str) {
        self.cancel();
        self.observe_message(Message::new(Tone::Plain, ko, en));
    }

    fn describe_square(&mut self, at: Point) {
        let cell = self.mission.world.map().at(at).expect("examined square");
        self.describe_cell(cell);
    }

    fn describe_cell(&mut self, cell: crt_core::Cell<'_>) {
        let def = cell.furniture.unwrap_or(cell.terrain);
        let ko = Language::scenario_korean_tile_name(def);
        let en = Language::En.terrain_or_furniture_name(def);
        self.examine_message(&format!("{ko}입니다."), &format!("That is a {en}."));
    }

    pub(crate) fn choosing_adjacent(&self) -> bool {
        self.panel()
            .is_some_and(|m| m.cursor.is_some() && m.adjacent_prompt())
    }

    pub(in crate::controls) fn adjacent_key(&mut self, key: char) -> Result<()> {
        let here = self.mission.world.player();
        let at = match key {
            '\u{1b}' if self.panel.id == EXAMINE.id || self.panel.id == SMASH.id => {
                self.cancel();
                self.notice = Some(Notice::Kept(Message::new(
                    Tone::Plain,
                    "그만둡니다.",
                    "Never mind.",
                )));
                return Ok(());
            }
            '\u{1b}' => {
                self.cancel();
                return Ok(());
            }
            '.' | '5' => here,
            _ => {
                let dir = direction_for_key(key).context("choose a direction")?;
                let Some(at) = here
                    .neighbor(dir)
                    .filter(|&at| self.mission.world.map().at(at).is_some())
                else {
                    return self.adjacent_edge(dir);
                };
                at
            }
        };
        self.interact_at(at)
    }

    fn interact_at(&mut self, at: Point) -> Result<()> {
        let world = &self.mission.world;
        ensure!(
            self.choosing_adjacent()
                && adjacent(world.player(), at)
                && (at == world.player() || !world.boarded_vehicle().is_some_and(|v| v.speed != 0))
                && world.map().at(at).is_some(),
            "choose an adjacent square"
        );
        if world.vehicle_wall(world.player(), at) {
            self.decline_interaction(
                "차량 벽 너머로는 손이 닿지 않습니다.",
                "You can't reach through that vehicle's wall.",
            );
            return Ok(());
        }
        match self.panel.id.as_str() {
            "jump" => self.jump_at(at, None),
            "smash" => self.smash_at(at),
            "pickup" => self.pickup_at(at),
            "peek" => {
                if let Some(block) = world.peek_block(at) {
                    let (ko, en) = match block {
                        PeekBlock::NotAdjacent => {
                            ("옆 칸을 고르세요.", "Choose a neighboring square.")
                        }
                        PeekBlock::Riding => (
                            "탄 채로는 엿볼 수 없습니다.",
                            "You cannot peek while riding.",
                        ),
                        PeekBlock::Shell => (
                            "등껍질 안에서는 엿볼 수 없습니다.",
                            "You cannot peek from inside your shell.",
                        ),
                        _ => ("그곳에서는 엿볼 수 없습니다.", "You cannot peek there."),
                    };
                    self.decline_interaction(ko, en);
                    return Ok(());
                }
                self.begin(PANEL.id, Key::Square(at).id(), Deed::Act('e'))
            }
            "examine" => self.examine_at(at),
            _ => bail!("no adjacent prompt"),
        }
    }

    fn decline_interaction(&mut self, ko: &str, en: &str) {
        self.cancel();
        self.observe_message(Message::new(Tone::Warn, ko, en));
    }

    fn jump_at(&mut self, at: Point, confirmed: Option<u64>) -> Result<()> {
        let Some(offer) = leap(self, at) else {
            self.decline_interaction(
                "그 칸을 뛰어넘을 수 없습니다.",
                "You cannot jump over that.",
            );
            return Ok(());
        };
        let row = offer.row();
        match offer.plan {
            Err(reason) => self.decline_interaction(&reason.ko, &reason.en),
            Ok(plan) if plan.note.is_some() && confirmed.is_none() => {
                self.panel.cursor = None;
                self.panel.pages.push(Page {
                    key: Key::Square(at).id(),
                    row: 0,
                });
            }
            Ok(_) => {
                ensure!(
                    confirmed.map_or(true, |id| id == row),
                    "the jump has changed"
                );
                self.begin(work::PANEL.id, row, Deed::Act('.'))?;
                if self.panel().is_some_and(|m| m.id == work::PANEL.id) {
                    self.cancel();
                }
            }
        }
        Ok(())
    }

    pub(in crate::controls) fn jump_choice(&mut self, row: u64, action: char) -> Result<()> {
        let at = self
            .panel
            .examined_square()
            .context("choose a square first")?;
        ensure!(action == 'y' && row != 0, "confirm the jump");
        self.jump_at(at, Some(row))
    }

    fn pickup_at(&mut self, at: Point) -> Result<()> {
        let world = &self.mission.world;
        if world.is_riding()
            || world.mutation_powered("SHELL2")
            || world.vehicle_wall(world.player(), at)
        {
            self.decline_interaction(
                "그곳에는 손이 닿지 않습니다.",
                "You cannot reach the items there.",
            );
        } else {
            self.begin_pickup_list(Some(at))?;
        }
        Ok(())
    }

    fn examine_at(&mut self, at: Point) -> Result<()> {
        let world = &self.mission.world;
        if world.mutation_powered("SHELL2") {
            self.decline_interaction(
                "등껍질 안에서는 주변을 조사할 수 없습니다.",
                "You cannot examine your surroundings inside your shell.",
            );
            return Ok(());
        }
        let here = world.player();
        let direction = Direction::ALL
            .into_iter()
            .position(|d| here.neighbor(d) == Some(at));
        let visible = world.can_see(at);
        if visible {
            if self.examine_monster(at)? {
                return Ok(());
            }
            let world = &self.mission.world;
            if let Some(npc) = world.npc_at(at) {
                if world.is_riding() {
                    self.decline_interaction(
                        "탄 채로는 할 수 없습니다.",
                        "You cannot do that while mounted.",
                    );
                    return Ok(());
                }
                return self.examine_npc(npc.id);
            }
            if let Some(vehicle) = world.vehicle_at(at) {
                if world.is_riding() && !world.ridden_animal().is_some_and(|mount| mount.is_mech())
                {
                    self.decline_interaction(
                        "동물에 탄 채로는 차량을 조작할 수 없습니다.",
                        "You cannot interact with a vehicle while mounted.",
                    );
                    return Ok(());
                }
                self.panel.cursor = None;
                self.panel.pages.push(Page {
                    key: Key::Vehicle(vehicle.id, at).id(),
                    row: 0,
                });
                return Ok(());
            }
        }
        // A blind survivor still gets BN's reason for refusing the screen.
        if let (Some(index), Some(terminal)) = (direction, self.mission.world.terminal(at)) {
            if let Some(denial) = terminal.denial {
                let (ko, en) = crate::view::console::refusal(denial);
                self.decline_interaction(ko, en);
                return Ok(());
            }
            if visible {
                let row = crate::view::console::first_row(index, &terminal);
                self.open_panel(console::PANEL.id)?;
                self.panel.row = Some(row);
                return Ok(());
            }
        }
        self.examine_surface(at)
    }
}

fn square_jobs(world: &World, at: Point) -> Vec<Offer> {
    world.work_offers(Worker::Survivor, &Target::Square(at))
}

fn leap(game: &Session, at: Point) -> Option<Offer> {
    if !(work::PANEL.available)(game) {
        return None;
    }
    square_jobs(&game.mission.world, at)
        .into_iter()
        .find(|o| o.job.id == "leap")
}

fn adjacent_list(game: &Session, menu: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    if menu.examined_npc().is_some() {
        return community::examine::list(game, menu, language);
    }
    if let Some((id, at)) = menu.examined_vehicle() {
        return game.vehicle_examination(id, at, language);
    }
    let Some(at) = menu.examined_square() else {
        let (id, title) = match menu.id.as_str() {
            "jump" => (
                JUMP.id,
                tr("어디를 뛰어넘으시겠습니까?", "Jump across where?"),
            ),
            "peek" => (PEEK.id, tr("어디를 엿보시겠습니까?", "Peek where?")),
            "smash" => (SMASH.id, tr("어디를 강타하시겠습니까?", "Smash where?")),
            "pickup" => (PICKUP.id, tr("어디에서 주우시겠습니까?", "Pickup where?")),
            _ => (EXAMINE.id, tr("어디를 조사하시겠습니까?", "Examine where?")),
        };
        return ListPanel::new(id, title);
    };
    if menu.id == JUMP.id {
        let mut list = ListPanel::new(JUMP.id, tr("뛰어넘기", "Jump"));
        if let Some(offer) = leap(game, at) {
            let id = offer.row();
            if let Some(note) = offer.plan.ok().and_then(|plan| plan.note) {
                list.rows
                    .push(PanelRow::new(id, [language.text(&note.ko, &note.en)]));
                list.action('y', tr("그래도 뛰어넘기", "Jump anyway"));
            }
        }
        return list;
    }
    examine::list(game, at, language)
}

/// BN's V menu skips empty categories in both directions. Stored tab ids and
/// the physical rows used to choose them are independent of the language.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum NearbyTab {
    Items,
    Creatures,
    Vehicles,
}

impl NearbyTab {
    fn of(row: &PanelRow) -> Option<Self> {
        match Key::read(row.id)? {
            Key::Item(_) | Key::Body(_) => Some(Self::Items),
            Key::Monster(_) | Key::Npc(_) | Key::EdgeMonster(_) | Key::EdgeNpc(_) => {
                Some(Self::Creatures)
            }
            Key::Vehicle(..) => Some(Self::Vehicles),
            _ => None,
        }
    }

    fn available(list: &ListPanel) -> Vec<Self> {
        [Self::Items, Self::Creatures, Self::Vehicles]
            .into_iter()
            .filter(|&tab| list.rows.iter().any(|row| Self::of(row) == Some(tab)))
            .collect()
    }

    fn title(self, lang: Language) -> &'static str {
        match self {
            Self::Items => lang.text("주변 물품", "Nearby items"),
            Self::Creatures => lang.text("주변 생물", "Nearby creatures"),
            Self::Vehicles => lang.text("주변 차량", "Nearby vehicles"),
        }
    }
}

impl Session<'_> {
    pub(in crate::controls) fn change_nearby_tab(&mut self, forward: bool) -> Result<()> {
        let all = look::list(self, &self.panel, Language::default());
        let tabs = NearbyTab::available(&all);
        ensure!(tabs.len() > 1, "no other tab");
        let active = tabs
            .iter()
            .position(|&t| Some(t) == self.panel.nearby_tab)
            .unwrap_or(0);
        let delta = if forward { 1 } else { tabs.len() - 1 };
        self.panel.nearby_tab = Some(tabs[(active + delta) % tabs.len()]);
        self.panel.row = None;
        self.panel.filter.clear();
        self.panel.read = 0;
        Ok(())
    }
}

fn nearby_list(game: &Session, menu: &PanelMenu, language: Language) -> ListPanel {
    nearby_tabs(look::list(game, menu, language), menu, language)
}

pub(crate) fn nearby_with_edges(
    game: &Session,
    menu: &PanelMenu,
    language: Language,
    edges: &[crt_core::EdgeCreature],
) -> ListPanel {
    nearby_tabs(
        look::list_with_edges(game, menu, language, edges),
        menu,
        language,
    )
}

fn nearby_tabs(mut list: ListPanel, menu: &PanelMenu, language: Language) -> ListPanel {
    list.id = LIST_ITEMS.id;
    // V is a free browser. Its e opens a description. The dedicated
    // adjacent peek prompt remains available from the map with X.
    list.actions.retain(|item| item.key != Some('e'));
    if menu.pages.is_empty() {
        if menu.row.is_some_and(|id| {
            matches!(Key::read(id), Some(Key::EdgeMonster(_) | Key::EdgeNpc(_)))
                && list.rows.iter().any(|r| r.id == id && r.enabled)
        }) {
            list.action('m', language.text("지도에서 보기", "Show on map"));
        }
        let tabs = NearbyTab::available(&list);
        if let Some(tab) = menu
            .nearby_tab
            .filter(|t| tabs.contains(t))
            .or_else(|| tabs.first().copied())
        {
            list.title = tab.title(language).to_owned();
            list.rows.retain(|row| NearbyTab::of(row) == Some(tab));
            if tab == NearbyTab::Items {
                let label = if menu.nearby_categories {
                    language.text("거리순 정렬", "Sort by distance")
                } else {
                    language.text("분류순 정렬", "Sort by category")
                };
                list.whole_action('o', label);
            }
            if tabs.len() > 1 {
                list.tabs = Some(ListTabs {
                    labels: tabs.iter().map(|t| t.title(language)).collect(),
                    active: tabs.iter().position(|&t| t == tab).unwrap_or_default(),
                });
                list.tab_actions(language);
            }
        } else {
            list.title = language.text("주변 목록", "Nearby").to_owned();
        }
    }
    list
}
