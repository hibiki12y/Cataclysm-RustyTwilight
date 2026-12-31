//! BN `iexamine::nanofab`: a template, then one of its recipes, then a
//! container (for liquids when one is in reach), then the amount of a liquid.
//! The nanofabricator job makes the thing.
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

fn parse_pick(pick: &str) -> Option<(u64, &str, Option<u64>)> {
    let mut parts = pick.splitn(3, '/');
    let template = parts.next()?.parse().ok()?;
    let result = parts.next()?;
    let container = match parts.next() {
        None => None,
        Some(id) => Some(id.parse().ok()?),
    };
    Some((template, result, container))
}

fn offers(jobs: &[Offer]) -> impl Iterator<Item = (u64, &str, Option<u64>, &Offer)> {
    jobs.iter()
        .filter(|o| o.job.id == "nanofab")
        .filter_map(|o| {
            let (template, result, container) = parse_pick(&o.order.pick)?;
            Some((template, result, container, o))
        })
}

/// Base offers only (one per template recipe).
fn recipes(jobs: &[Offer]) -> impl Iterator<Item = (u64, &str, &Offer)> {
    offers(jobs).filter_map(|(template, result, container, o)| {
        container.is_none().then_some((template, result, o))
    })
}

/// Container offers matching a specific `(template, result)` liquid recipe.
fn containers_for<'a>(
    jobs: &'a [Offer],
    template: u64,
    result: &'a str,
) -> impl Iterator<Item = (u64, &'a Offer)> {
    offers(jobs).filter_map(move |(t, r, c, o)| (t == template && r == result).then_some((c?, o)))
}

/// The template that was put in, if it still has recipes.
fn inserted(menu: &PanelMenu, jobs: &[Offer]) -> Option<u64> {
    let page = menu.pages.get(1)?;
    let id = page.key.checked_sub(TEMPLATE)?;
    (page.row == page.key && recipes(jobs).any(|(template, ..)| template == id)).then_some(id)
}

/// The selected liquid recipe when choosing a container for it.
fn chosen_liquid<'a>(menu: &PanelMenu, jobs: &'a [Offer]) -> Option<(u64, &'a str, &'a Offer)> {
    if menu.pages.len() != 3 {
        return None;
    }
    let template = inserted(menu, jobs)?;
    let page = &menu.pages[2];
    let (t, result, base) =
        recipes(jobs).find(|(t, _, o)| *t == template && o.row() == page.key)?;
    (page.row == page.key && containers_for(jobs, t, result).next().is_some())
        .then_some((t, result, base))
}

pub(super) fn valid_recipes(game: &Session, menu: &PanelMenu, at: Point) -> bool {
    let jobs = examine::offers(game, at);
    match menu.pages.len() {
        2 => inserted(menu, &jobs).is_some(),
        3 => chosen_liquid(menu, &jobs).is_some(),
        _ => false,
    }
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
    if let Some((template, result, base)) = chosen_liquid(&game.panel, jobs) {
        let data = world.map().catalog();
        let kind = data.item_kind(result)?;
        let liquid = language.item_name_of(world, kind);
        list.title = if language.korean() {
            format!("{liquid}(을)를 넣을 물품 선택")
        } else {
            format!("Container for {liquid}")
        };
        for (id, offer) in containers_for(jobs, template, result) {
            let Some(item) = world.instance(id) else {
                continue;
            };
            let name = language.item_name_of(world, item.kind);
            let full = world.contents(id).map_or(0, |s| s.charges);
            let cap = full.saturating_add(world.remaining_charges(id, kind));
            add(offer.row(), &format!("{name} ({full}/{cap})"));
        }
        add(base.row(), tr("바닥에 붓기", "Pour on the ground"));
    } else if let Some(id) = inserted(&game.panel, jobs) {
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
    /// nothing else (or goes straight to containers if it makes a liquid).
    pub(super) fn insert_template(&mut self, at: Point, jobs: &[Offer], row: u64) -> Result<bool> {
        let Some(id) = row.checked_sub(TEMPLATE) else {
            return Ok(false);
        };
        let mut made = recipes(jobs).filter(|&(template, ..)| template == id);
        let (_, result, first) = made.next().context("no such template")?;
        if made.next().is_none() {
            if containers_for(jobs, id, result).next().is_some() {
                self.panel.pages.push(Page { key: row, row });
            }
            self.fabricate(at, jobs, first)?;
        } else {
            self.panel.pages.push(Page { key: row, row });
            self.panel.row = Some(first.row());
        }
        Ok(true)
    }

    pub(super) fn fabricate(&mut self, at: Point, jobs: &[Offer], offer: &Offer) -> Result<()> {
        if let Err(reason) = &offer.plan {
            self.examine_message(&Language::korean_names(&reason.ko), &reason.en);
            return Ok(());
        }
        if self.panel.pages.len() == 2 {
            if let Some((template, result, None)) = parse_pick(&offer.order.pick) {
                if let Some((_, first)) = containers_for(jobs, template, result).next() {
                    let key = offer.row();
                    self.panel.pages.push(Page { key, row: key });
                    self.panel.row = Some(first.row());
                    return Ok(());
                }
            }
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
