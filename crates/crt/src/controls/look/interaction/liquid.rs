//! The short BN fixture and liquid prompts. Submenus only select a real
//! work offer. The selected job owns the clock, the transfer and the replay.
use anyhow::{ensure, Context, Result};
use crt_core::{work::Offer, Item, Point, World};

use super::{
    examine::{has_items, offers, option},
    Language, ListPanel, Page, PanelMenu, PanelRow, Session, EXAMINE,
};

// Work rows fit in 48 bits. These menu choices are never recorded as jobs.
const GET: u64 = (1 << 51) + 20;
const USE: u64 = GET + 1;
const DISPENSE: u64 = GET + 2;
const CONFIRM: u64 = GET + 3;
const VESSELS: u64 = GET + 4;
const GROUND: u64 = GET + 5;
const DECLINE: u64 = GET + 6;

#[derive(Clone, Copy)]
enum Stage {
    Access,
    Fixture,
    Handle,
    Drink,
    Vessels,
    Ground,
}

fn initial(world: &World, at: Point) -> Option<Stage> {
    match world.examine_action(at)? {
        "fluid_grid_fixture" if has_items(world, at) => Some(Stage::Access),
        "fluid_grid_fixture" => Some(Stage::Fixture),
        "toilet" | "water_source" | "clean_water_source" | "liquid_source" => Some(Stage::Handle),
        _ => None,
    }
}

fn name<'a>(world: &'a World, kind: Item, lang: Language) -> &'a str {
    match (lang, world.item_id(kind)) {
        (Language::Ko, "water") => "물",
        (Language::Ko, "water_clean") => "깨끗한 물",
        (Language::Ko, "water_sewage") => "하수",
        (Language::Ko, "salt_water") => "소금물",
        _ => lang.item_name_of(world, kind),
    }
}

fn vessel(world: &World, offer: &Offer, kind: Item) -> Option<u64> {
    if !matches!(offer.job.id, "fixture_fill" | "source_fill") || offer.plan.is_err() {
        return None;
    }
    let id = offer.order.pick.parse().ok()?;
    let item = world.instance(id)?;
    (item.position.map_or(true, |p| world.can_pick_up_at(p))
        && world.remaining_charges(id, kind) > 0)
        .then_some(id)
}

fn numbered(list: &mut ListPanel, row: u64, text: &str) {
    if let Some(key) = "abcdefghilmnotuvxyz".chars().nth(list.rows.len()) {
        option(list, row, key, text);
    } else {
        list.rows.push(PanelRow::new(row, [text]));
    }
}

fn rows(world: &World, at: Point, stage: Stage, jobs: &[Offer], lang: Language) -> ListPanel {
    let tr = |ko, en| lang.text(ko, en);
    let mut list = ListPanel::new(EXAMINE.id, tr("행동을 선택하세요", "Select an action"));
    let enabled = || jobs.iter().filter(|o| o.plan.is_ok());
    let drink = || enabled().find(|o| matches!(o.job.id, "source_drink" | "fixture_drink"));
    let liquid = world.examine_liquid(at);
    match stage {
        Stage::Access => {
            option(&mut list, GET, 'g', tr("물품 줍기", "Get items"));
            option(&mut list, USE, 'w', tr("설비 사용", "Use fixture"));
        }
        Stage::Fixture => {
            if let Some(kind) = liquid.filter(|_| {
                drink().is_some()
                    || enabled().any(|o| matches!(o.job.id, "fixture_fill" | "source_pour"))
            }) {
                let liquid = name(world, kind, lang);
                option(
                    &mut list,
                    DISPENSE,
                    'd',
                    lang.text(&format!("{liquid} 받기"), &format!("Dispense {liquid}")),
                );
            }
            for job in enabled() {
                match job.job.id {
                    "fixture_assign" => {
                        let Some(kind) = world.map().catalog().item_kind(&job.order.pick) else {
                            continue;
                        };
                        let liquid = name(world, kind, lang);
                        numbered(
                            &mut list,
                            job.row(),
                            lang.text(
                                &format!("공급할 액체로 {liquid} 지정"),
                                &format!("Assign fixture to {liquid}"),
                            ),
                        );
                    }
                    "fixture_unassign" => option(
                        &mut list,
                        job.row(),
                        'u',
                        tr("설비 지정 해제", "Unassign fixture"),
                    ),
                    _ => {}
                }
            }
        }
        Stage::Handle => {
            let Some(kind) = liquid else { return list };
            let liquid = name(world, kind, lang);
            list.title = lang
                .text(
                    &format!("{liquid} 사용 방법을 선택하세요"),
                    &format!("What to do with the {liquid}?"),
                )
                .to_owned();
            if let Some(job) = drink() {
                // BN's BLECH_BECAUSE_UNCLEAN asks before swallowing raw water.
                let unsafe_drink = world
                    .map()
                    .catalog()
                    .food_stats(kind)
                    .is_some_and(|s| s.unsafe_to_eat);
                let row = if unsafe_drink { CONFIRM } else { job.row() };
                option(&mut list, row, 'e', tr("마시기", "Consume it"));
            }
            if enabled().any(|o| vessel(world, o, kind).is_some()) {
                option(
                    &mut list,
                    VESSELS,
                    'c',
                    tr("용기에 담기", "Pour into a container"),
                );
            }
            if enabled().any(|o| o.job.id == "source_pour") {
                option(
                    &mut list,
                    GROUND,
                    'g',
                    tr("바닥에 붓기", "Pour on the ground"),
                );
            }
        }
        Stage::Drink => {
            let Some(job) = drink() else { return list };
            list.title = tr(
                "물이 깨끗해 보이지 않습니다. 그래도 마시겠습니까?",
                "This looks unclean, sure you want to drink it?",
            )
            .into();
            option(&mut list, job.row(), 'y', tr("예", "Yes"));
            option(&mut list, DECLINE, 'n', tr("아니요", "No"));
        }
        Stage::Vessels => {
            let Some(kind) = liquid else { return list };
            list.title = tr("용기를 선택하세요", "Select a container").into();
            for job in enabled() {
                let Some(id) = vessel(world, job, kind) else {
                    continue;
                };
                let item = world.instance(id).expect("checked vessel");
                let label = lang.item_name_of(world, item.kind);
                let full = world.contents(id).map_or(0, |s| s.charges);
                let capacity = full.saturating_add(world.remaining_charges(id, kind));
                numbered(
                    &mut list,
                    job.row(),
                    &format!("{label} ({full}/{capacity})"),
                );
            }
        }
        Stage::Ground => {
            let Some(kind) = liquid else { return list };
            let liquid = name(world, kind, lang);
            list.title = lang
                .text(
                    &format!("{liquid} 붓는 위치를 선택하세요"),
                    &format!("Pour {liquid} where?"),
                )
                .to_owned();
            for job in enabled().filter(|o| o.job.id == "source_pour") {
                if let (Some(key), Some(label)) = (job.order.pick.chars().next(), &job.label) {
                    option(&mut list, job.row(), key, lang.text(&label.ko, &label.en));
                }
            }
        }
    }
    if !list.rows.is_empty() {
        list.action('.', tr("선택", "Select"));
    }
    list
}

/// Replay the submenu path against today's contents, including when a
/// saved prompt is restored. Every transition must exist on its parent.
fn page(world: &World, menu: &PanelMenu, at: Point, jobs: &[Offer]) -> Option<Stage> {
    let mut stage = initial(world, at)?;
    for p in menu.pages.iter().skip(1) {
        if p.row != p.key
            || !rows(world, at, stage, jobs, Language::En)
                .rows
                .iter()
                .any(|r| r.id == p.key)
        {
            return None;
        }
        stage = match p.key {
            USE => Stage::Fixture,
            DISPENSE => Stage::Handle,
            CONFIRM => Stage::Drink,
            VESSELS => Stage::Vessels,
            GROUND => Stage::Ground,
            _ => return None,
        };
    }
    Some(stage)
}

pub(super) fn valid_path(game: &Session, menu: &PanelMenu, at: Point) -> bool {
    if menu.pages.len() == 1 {
        return true;
    }
    let jobs = offers(game, at);
    let world = &game.mission.world;
    page(world, menu, at, &jobs)
        .is_some_and(|stage| !rows(world, at, stage, &jobs, Language::En).rows.is_empty())
}

pub(super) fn list(game: &Session, at: Point, jobs: &[Offer], lang: Language) -> Option<ListPanel> {
    let world = &game.mission.world;
    let stage = page(world, &game.panel, at, jobs)?;
    Some(rows(world, at, stage, jobs, lang))
}

impl Session<'_> {
    /// W still moves the selection up in every list without this shortcut.
    pub(in crate::controls) fn examine_fixture_available(&self) -> bool {
        self.panel()
            .filter(|m| m.id == EXAMINE.id && m.pages.len() == 1 && m.edit.is_none())
            .and_then(PanelMenu::examined_square)
            .is_some_and(|at| matches!(initial(&self.mission.world, at), Some(Stage::Access)))
    }

    pub(super) fn liquid_feedback(&mut self, at: Point, jobs: &[Offer]) {
        let world = &self.mission.world;
        let action = world.examine_action(at);
        if action == Some("toilet") && world.examine_liquid(at).is_none() {
            if world.ground_instances_at(at).any(|it| {
                world.item_id(it.kind) == "water"
                    && world.item_definition(it.kind).is_some_and(|d| !d.liquid)
            }) {
                self.examine_message(
                    "변기 물이 꽁꽁 얼었습니다!",
                    "The toilet water is frozen solid!",
                );
            } else {
                self.examine_message("이 변기는 비어 있습니다.", "This toilet is empty.");
            }
        } else if action == Some("fluid_grid_fixture") && world.fixture_liquids(at).is_empty() {
            let def = world
                .map()
                .at(at)
                .and_then(|c| c.furniture)
                .expect("examined fixture");
            let ko = Language::scenario_korean_tile_name(def);
            let en = Language::En.terrain_or_furniture_name(def);
            self.examine_message(
                &format!("{ko}에서 물이 나오지 않습니다."),
                &format!("The {en} is dry."),
            );
        } else if let Some(reason) = jobs.iter().find_map(|o| o.plan.as_ref().err()) {
            self.examine_message(&reason.ko, &reason.en);
        } else {
            self.examine_message(
                "담을 수 있는 용기가 없습니다.",
                "You don't have a suitable container.",
            );
        }
    }

    pub(super) fn liquid_choice(
        &mut self,
        at: Point,
        jobs: &[Offer],
        list: &ListPanel,
        row: u64,
        action: char,
    ) -> Result<()> {
        let row = list
            .rows
            .iter()
            .find(|r| {
                r.enabled
                    && if action == '.' {
                        r.id == row
                    } else {
                        r.shortcut == Some(action)
                    }
            })
            .context("the liquid choice is no longer available")?
            .id;
        match row {
            GET => {
                self.describe_square(at);
                self.pickup_after_examine(at)
            }
            DECLINE => {
                self.examine_message("그만둡니다.", "Never mind.");
                if self.mission.world.examine_action(at) != Some("fluid_grid_fixture") {
                    self.pickup_after_examine(at)?;
                }
                Ok(())
            }
            USE | DISPENSE | CONFIRM | VESSELS | GROUND => {
                self.panel.pages.push(Page { key: row, row });
                self.panel.read = 0;
                self.panel.filter.clear();
                let next =
                    self::list(self, at, jobs, Language::En).context("invalid liquid menu")?;
                self.panel.row = next.rows.first().map(|r| r.id);
                if self.panel.row.is_none() {
                    self.liquid_feedback(at, jobs);
                }
                Ok(())
            }
            _ => {
                let job = jobs
                    .iter()
                    .find(|o| o.row() == row)
                    .context("no such liquid action")?;
                ensure!(job.plan.is_ok(), "unavailable liquid action");
                let fixture = self.mission.world.examine_action(at) == Some("fluid_grid_fixture");
                self.examine_work(at, job)?;
                if !fixture
                    && self.mode == crate::controls::Mode::Move
                    && !self.mission.phase.finished()
                {
                    self.pickup_after_examine(at)?;
                }
                Ok(())
            }
        }
    }
}
