//! Direction prompts are free. After a choice use the original operation so a
//! door, a pickup, a peek and a job all have their usual history and costs.
use anyhow::{bail, ensure, Context, Result};
use crt_core::{
    work::{Offer, Target, Worker},
    Direction, PeekBlock, Point, World,
};
use serde::{Deserialize, Serialize};

use super::{choose, Key, PANEL};
use crate::{
    controls::{
        console, direction_for_key,
        homestead::work,
        mobility::actions as animals,
        panels::{Deed, Page, PanelDef, Step},
        step_key, CommunityMenu, Mode, Notice, PanelMenu, Session, VehicleMenu,
    },
    messages::Message,
    view::{
        look,
        marks::Tone,
        panels::{ListPanel, PanelRow},
        Language,
    },
};

pub(crate) const EXAMINE: PanelDef = PanelDef {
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

pub(crate) const PEEK: PanelDef = PanelDef {
    id: "peek",
    label: ("엿보기", "Peek"),
    ..EXAMINE
};

pub(crate) const JUMP: PanelDef = PanelDef {
    id: "jump",
    label: ("뛰어넘기", "Jump"),
    ..EXAMINE
};

pub(crate) const PICKUP: PanelDef = PanelDef {
    id: "pickup",
    label: ("지정한 칸에서 줍기", "Pick up from a square"),
    ..EXAMINE
};

pub(crate) const LIST_ITEMS: PanelDef = PanelDef {
    id: "listitems",
    label: ("주변 물품과 생물, 차량", "Items, creatures and vehicles"),
    open: |_| Step::Free,
    content: nearby_list,
    choose,
    ..EXAMINE
};

fn adjacent(here: Point, at: Point) -> bool {
    here.x.abs_diff(at.x) <= 1 && here.y.abs_diff(at.y) <= 1
}

impl PanelMenu {
    fn examined_square(&self) -> Option<Point> {
        let [page] = self.pages.as_slice() else {
            return None;
        };
        match Key::read(page.key)? {
            Key::Square(at) if page.row == 0 => Some(at),
            _ => None,
        }
    }

    pub(in crate::controls) fn valid_interaction(&self, game: &Session) -> bool {
        if !matches!(self.id.as_str(), "examine" | "peek" | "pickup" | "jump") {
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
        self.examined_square().is_some_and(|at| {
            adjacent(world.player(), at)
                && world.map().at(at).is_some()
                && (self.id == EXAMINE.id
                    || self.id == JUMP.id
                        && leap(game, at)
                            .is_some_and(|offer| offer.plan.is_ok_and(|p| p.note.is_some())))
        })
    }
}

impl Session<'_> {
    pub(in crate::controls) fn begin_interaction(&mut self, id: &str) -> Result<()> {
        match id {
            "compare" => self.begin(PANEL.id, 0, Deed::Act('i')),
            "examine" | "peek" | "pickup" | "jump" | "listitems" => self.open_panel(id),
            _ => bail!("unknown interaction"),
        }
    }

    pub(crate) fn choosing_adjacent(&self) -> bool {
        self.panel().is_some_and(|m| {
            m.cursor.is_some() && matches!(m.id.as_str(), "examine" | "peek" | "pickup" | "jump")
        })
    }

    pub(in crate::controls) fn adjacent_key(&mut self, key: char) -> Result<()> {
        let here = self.mission.world.player();
        let at = match key {
            '\u{1b}' => {
                self.cancel();
                return Ok(());
            }
            '.' | '5' => here,
            _ => here
                .neighbor(direction_for_key(key).context("choose a direction")?)
                .context("outside the map")?,
        };
        self.interact_at(at)
    }

    fn interact_at(&mut self, at: Point) -> Result<()> {
        let world = &self.mission.world;
        ensure!(
            self.choosing_adjacent()
                && adjacent(world.player(), at)
                && world.map().at(at).is_some(),
            "choose an adjacent square"
        );
        match self.panel.id.as_str() {
            "jump" => self.jump_at(at, None),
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
        self.notice = Some(Notice::Kept(Message::new(Tone::Warn, ko, en)));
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
        if world.is_riding() || world.mutation_powered("SHELL2") || !world.can_pick_up_at(at) {
            self.decline_interaction(
                "그곳에는 손이 닿지 않습니다.",
                "You cannot reach the items there.",
            );
        } else if world.ground_instances_at(at).next().is_none() {
            self.decline_interaction(
                "그곳에는 주울 물품이 없습니다.",
                "There is nothing to pick up there.",
            );
        } else {
            self.cancel();
            self.mode = Mode::Nearby;
            self.menu.pickup_at = Some(at);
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
            .enumerate()
            .find(|(_, d)| here.neighbor(*d) == Some(at));
        if world.can_see(at) {
            if let Some((_, dir)) = direction.filter(|_| {
                world.mobility_enabled()
                    && world.boarded_vehicle().is_none()
                    && world
                        .monsters()
                        .iter()
                        .any(|m| m.hp > 0 && m.position == at)
            }) {
                if let Some(row) = animals::first_row(&self.mission, dir) {
                    self.open_panel(animals::PANEL.id)?;
                    self.panel.row = Some(row);
                    return Ok(());
                }
            }
            let npc = CommunityMenu::neighbors(world).position(|npc| npc.position == at);
            if let Some(npc) = npc.filter(|_| world.community_enabled() && !world.is_riding()) {
                self.begin_community()?;
                // Selecting the next speaker also updates modded dialogue.
                for _ in 0..npc {
                    self.community_key(']')?;
                }
                return Ok(());
            }
            let vehicle = VehicleMenu::nearby(world)
                .into_iter()
                .position(|v| v.occupies(at));
            if let Some(vehicle) = vehicle {
                self.begin_vehicle()?;
                self.vehicle.vehicle = vehicle;
                return Ok(());
            }
            if let Some((index, _)) =
                direction.filter(|_| world.terminal(at).is_some() && !world.is_riding())
            {
                self.open_panel(console::PANEL.id)?;
                self.panel.row = Some(console::row(index, console::HEADER));
                return Ok(());
            }
        }
        let can_take = has_items(world, at);
        let has_job = (work::PANEL.available)(self) && !square_jobs(world, at).is_empty();
        if has_job || door(world, at).is_some() {
            self.panel.cursor = None;
            self.panel.pages.push(Page {
                key: Key::Square(at).id(),
                row: 0,
            });
            return Ok(());
        }
        if can_take {
            return self.pickup_at(at);
        }
        let special = world.map().at(at).is_some_and(|cell| {
            let def = cell.furniture.unwrap_or(cell.terrain);
            def.site
                .examine
                .as_deref()
                .is_some_and(|name| name != "none")
        });
        self.begin(PANEL.id, 0, Deed::Square(at))?;
        if special {
            self.notice = Some(Notice::Kept(Message::new(
                Tone::Plain,
                "이 칸의 특수 행동은 아직 지원하지 않아 정보만 표시합니다.",
                "This special interaction is unavailable. Showing the square's details.",
            )));
        }
        Ok(())
    }

    pub(in crate::controls) fn examine_choice(&mut self, row: u64, action: char) -> Result<()> {
        let at = self
            .panel
            .examined_square()
            .context("choose a square first")?;
        let here = self.mission.world.player();
        ensure!(adjacent(here, at), "that square is out of reach");
        ensure!(action == '.' && row != 0, "choose an interaction");
        match row {
            TAKE => self.pickup_at(at),
            DETAILS => self.begin(PANEL.id, 0, Deed::Square(at)),
            DOOR => {
                let key = door(&self.mission.world, at).context("no door here")?;
                let dir = Direction::ALL
                    .into_iter()
                    .find(|d| here.neighbor(*d) == Some(at))
                    .context("not a neighboring square")?;
                self.cancel();
                self.key(key)?;
                self.key(step_key(dir))
            }
            _ if leap(self, at).is_some_and(|o| o.row() == row) => {
                self.open_panel(JUMP.id)?;
                self.jump_at(at, None)
            }
            _ => self.begin(work::PANEL.id, row, Deed::Act('.')),
        }
    }
}

fn has_items(world: &World, at: Point) -> bool {
    !world.is_riding() && world.can_pick_up_at(at) && world.ground_instances_at(at).next().is_some()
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

fn door(world: &World, at: Point) -> Option<char> {
    if at == world.player() {
        return None;
    }
    let cell = world.map().at(at)?;
    [cell.furniture, Some(cell.terrain)]
        .into_iter()
        .flatten()
        .find_map(|def| {
            if def.open.is_some() {
                Some('o')
            } else {
                def.close.as_ref().map(|_| 'c')
            }
        })
}

// Work rows fit in 51 bits, including the bit for paused work elsewhere.
const DOOR: u64 = 1 << 51;
const TAKE: u64 = DOOR + 1;
const DETAILS: u64 = DOOR + 2;

fn adjacent_list(game: &Session, menu: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let Some(at) = menu.examined_square() else {
        let (id, title) = match menu.id.as_str() {
            "jump" => (
                JUMP.id,
                tr("어디를 뛰어넘으시겠습니까?", "Jump across where?"),
            ),
            "peek" => (PEEK.id, tr("어디를 엿보시겠습니까?", "Peek where?")),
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
    let world = &game.mission.world;
    let mut list = ListPanel::new(EXAMINE.id, tr("조사", "Examine"));
    if let Some(key) = door(world, at) {
        let label = if key == 'o' {
            tr("열기", "Open")
        } else {
            tr("닫기", "Close")
        };
        list.rows.push(PanelRow::new(DOOR, [label]));
    }
    if (work::PANEL.available)(game) {
        let offers = square_jobs(world, at);
        let current = world
            .current_work()
            .filter(|w| w.zone == world.active_zone() && w.order.target == Target::Square(at));
        let work = language.work_rows(game, offers, current);
        list.rows.extend(work.rows);
        list.marks = work.marks;
    }
    if has_items(world, at) {
        list.rows.push(PanelRow::new(TAKE, [tr("줍기", "Pick up")]));
    }
    list.rows
        .push(PanelRow::new(DETAILS, [tr("자세히 보기", "Look closely")]));
    list.action('.', tr("선택", "Select"));
    list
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
    if menu.pages.is_empty() {
        let tabs = NearbyTab::available(&list);
        if let Some(tab) = menu
            .nearby_tab
            .filter(|t| tabs.contains(t))
            .or_else(|| tabs.first().copied())
        {
            list.title = tab.title(language).to_owned();
            list.rows.retain(|row| NearbyTab::of(row) == Some(tab));
        } else {
            list.title = language.text("주변 목록", "Nearby").to_owned();
        }
        if tabs.len() > 1 {
            list.whole_action('t', language.text("다음 탭", "Next tab"));
            list.whole_action('b', language.text("이전 탭", "Previous tab"));
        }
    }
    list
}
