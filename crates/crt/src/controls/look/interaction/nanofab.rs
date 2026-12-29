//! BN `iexamine::nanofab`: a template, then one of its recipes, then the
//! amount of a liquid. The nanofabricator job makes the thing.
use anyhow::{Context, Result};
use crt_core::{
    work::{Ask, Offer},
    Point, World,
};

use super::{
    examine, stations::LETTERS, Language, ListPanel, Page, PanelMenu, PanelRow, Session, EXAMINE,
};

/// The instance of a template follows. The rows of the jobs stay below it.
const TEMPLATE: u64 = examine::TAKE + (1 << 40);

fn recipes(jobs: &[Offer]) -> impl Iterator<Item = (u64, &str, &Offer)> {
    jobs.iter()
        .filter(|o| o.job.id == "nanofab")
        .filter_map(|o| {
            let (template, result) = o.order.pick.split_once('/')?;
            Some((template.parse().ok()?, result, o))
        })
}

/// The template that was put in, if it still has recipes.
fn inserted(menu: &PanelMenu, jobs: &[Offer]) -> Option<u64> {
    let [_, page] = menu.pages.as_slice() else {
        return None;
    };
    let id = page.key.checked_sub(TEMPLATE)?;
    (page.row == page.key && recipes(jobs).any(|(template, ..)| template == id)).then_some(id)
}

pub(super) fn valid_recipes(game: &Session, menu: &PanelMenu, at: Point) -> bool {
    inserted(menu, &examine::offers(game, at)).is_some()
}

pub(super) fn list(game: &Session, jobs: &[Offer], language: Language) -> Option<ListPanel> {
    let world = &game.mission.world;
    let tr = |ko, en| language.text(ko, en);
    let mut list = ListPanel::new(EXAMINE.id, "");
    let mut keys = LETTERS.chars();
    let mut add = |id, text: &str| {
        list.rows.push(PanelRow {
            shortcut: keys.next(),
            ..PanelRow::new(id, [text])
        });
    };
    if let Some(id) = inserted(&game.panel, jobs) {
        let data = world.map().catalog();
        for (_, result, offer) in recipes(jobs).filter(|&(template, ..)| template == id) {
            let name = language.item_name_of(world, data.item_kind(result)?);
            // The label ends in the canisters that BN shows.
            let cost = offer.label.as_ref()?.en.rsplit_once(" [")?.1;
            add(offer.row(), &format!("{name} [{cost}"));
        }
        list.title = tr("제작법 선택:", "Choose a recipe:").into();
    } else {
        let mut last = None;
        for (id, ..) in recipes(jobs) {
            if last.replace(id) != Some(id) {
                let kind = world.instance(id)?.kind;
                add(TEMPLATE + id, language.item_name_of(world, kind));
            }
        }
        list.title = tr(
            "나노제작기 템플릿 삽입:",
            "Introduce nanofabricator template:",
        )
        .into();
    }
    if list.rows.is_empty() {
        return None;
    }
    list.action('.', tr("선택", "Select"));
    Some(list)
}

/// BN opens nothing at a panel that has lost its body.
fn whole(world: &World, at: Point) -> bool {
    crt_core::Direction::ALL
        .into_iter()
        .filter_map(|d| at.neighbor(d))
        .chain([at])
        .filter_map(|p| world.map().at(p))
        .any(|cell| examine::flag(cell, "NANOFAB_BODY"))
}

impl Session<'_> {
    /// True when no template is in reach, which BN says.
    pub(super) fn lacks_templates(&mut self, at: Point) -> bool {
        let world = &self.mission.world;
        if !whole(world, at) || recipes(&examine::offers(self, at)).next().is_some() {
            return false;
        }
        self.examine_message(
            "사용 가능한 템플릿이 없습니다.",
            "You don't have any usable templates.",
        );
        true
    }

    /// Put in the template of this row. A template with one recipe asks for
    /// nothing else.
    pub(super) fn insert_template(&mut self, at: Point, jobs: &[Offer], row: u64) -> Result<bool> {
        let Some(id) = row.checked_sub(TEMPLATE) else {
            return Ok(false);
        };
        let mut made = recipes(jobs).filter(|&(template, ..)| template == id);
        let (_, _, first) = made.next().context("no such template")?;
        if made.next().is_none() {
            self.fabricate(at, first)?;
        } else {
            self.panel.pages.push(Page { key: row, row });
            self.panel.row = Some(first.row());
        }
        Ok(true)
    }

    pub(super) fn fabricate(&mut self, at: Point, offer: &Offer) -> Result<()> {
        if let Err(reason) = &offer.plan {
            self.examine_message(&Language::korean_names(&reason.ko), &reason.en);
            return Ok(());
        }
        self.examine_work(at, offer)?;
        if let (Ask::Amount { .. }, Some(edit)) = (&offer.ask, &mut self.panel.edit) {
            edit.label = [
                "얼마나 많이 내보냅니까?".into(),
                "Dispense how many units?".into(),
            ];
            edit.text = "1".into();
        }
        Ok(())
    }
}
