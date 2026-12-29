//! BN `iexamine::ledge`: the menu of open air beside the survivor. A step
//! onto it opens the same menu (`game::prompt_dangerous_tile`).
use anyhow::{ensure, Context, Result};
use crt_core::{
    work::{Offer, Words},
    Point, World,
};

use super::{examine, stations::option, Language, ListPanel, Page, PanelMenu, Session, EXAMINE};
use crate::view::panels::PanelRow;

/// The second page, which asks before a climb without a way back.
const DROP: u64 = examine::TAKE + 80;

/// The one climb down that BN offers: with the hook when it helps.
fn descent<'a>(world: &World, at: Point, jobs: &'a [Offer]) -> Option<&'a Offer> {
    let pick = world.ledge_pick(at);
    jobs.iter()
        .find(|o| o.job.id == "climb_down" && o.order.pick == pick)
}

/// What BN asks before the climb of this page.
fn question(game: &Session, menu: &PanelMenu, at: Point, jobs: &[Offer]) -> Option<Words> {
    let [_, page] = menu.pages.as_slice() else {
        return None;
    };
    let world = &game.mission.world;
    let offer = descent(world, at, jobs).filter(|o| o.plan.is_ok())?;
    (page.key == DROP && page.row == offer.row())
        .then(|| world.ledge_question(at))
        .flatten()
}

pub(super) fn valid_drop(game: &Session, menu: &PanelMenu, at: Point) -> bool {
    question(game, menu, at, &examine::offers(game, at)).is_some()
}

pub(super) fn list(
    game: &Session,
    at: Point,
    jobs: &[Offer],
    language: Language,
) -> Option<ListPanel> {
    let world = &game.mission.world;
    let tr = |ko, en| language.text(ko, en);
    let down = descent(world, at, jobs)?;
    if world.examine_action(at) != Some("ledge") {
        return None;
    }
    let mut list = ListPanel::new(EXAMINE.id, "");
    list.action('.', tr("선택", "Select"));
    if let Some(words) = question(game, &game.panel, at, jobs) {
        list.title = language.text(&words.ko, &words.en).to_owned();
        option(&mut list, DROP, 'y', tr("예", "Yes"));
        option(&mut list, examine::LEAVE, 'n', tr("아니요", "No"));
        return Some(list);
    }
    list.title = tr(
        "그 앞은 허공입니다. 어떻게 하시겠습니까?",
        "There is a ledge here.  What do you want to do?",
    )
    .to_owned();
    if let Some(leap) = jobs.iter().find(|o| o.job.id == "leap") {
        option(&mut list, leap.row(), 'j', tr("뛰어넘기", "Jump over."));
    }
    option(&mut list, down.row(), 'c', tr("내려가기", "Climb down."));
    if let Some((pull, rope)) = jobs
        .iter()
        .find(|o| o.job.id == "pull_up_rope")
        .zip(world.ledge_rope(at))
    {
        let ko = Language::scenario_korean_tile_name(rope);
        let en = language.terrain_or_furniture_name(rope);
        let ko = format!("{ko}(을)를 들어올리기.");
        let en = format!("Pull up the {en}.");
        let label = language.text(&ko, &en).to_owned();
        option(&mut list, pull.row(), 'r', &label);
    }
    // The rope that stays behind and the way up have no line in BN's menu.
    let more = jobs.iter().filter(|o| {
        o.plan.is_ok()
            && (o.job.id == "climb_up"
                || o.job.id == "climb_down" && o.row() != down.row() && !o.order.pick.is_empty())
    });
    for offer in more {
        let (ko, en) = offer.job.name;
        let with = offer.label.as_ref();
        let ko = with.map_or_else(|| ko.to_owned(), |w| format!("{} {ko}", w.ko));
        let en = with.map_or_else(|| en.to_owned(), |w| format!("{en} {}", w.en));
        let label = language.text(&ko, &en).to_owned();
        list.rows.push(PanelRow::new(offer.row(), [label]));
    }
    Some(list)
}

impl Session<'_> {
    pub(super) fn ledge_choice(
        &mut self,
        at: Point,
        jobs: &[Offer],
        menu: &ListPanel,
        row: u64,
        action: char,
    ) -> Result<()> {
        let row = menu
            .rows
            .iter()
            .find(|r| match action {
                '.' => r.id == row,
                key => r.shortcut == Some(key),
            })
            .context("choose what to do at the ledge")?
            .id;
        if row == examine::LEAVE {
            self.cancel();
            return Ok(());
        }
        let world = &self.mission.world;
        let down = descent(world, at, jobs).context("there is no ledge")?;
        if row == DROP {
            ensure!(down.plan.is_ok(), "the ledge has changed");
            return self.examine_work(at, down);
        }
        let offer = jobs.iter().find(|o| o.row() == row);
        let offer = offer.context("no such action at a ledge")?;
        if let Err(reason) = &offer.plan {
            self.examine_message(&reason.ko, &reason.en);
            return Ok(());
        }
        if row == down.row() && world.ledge_question(at).is_some() {
            self.panel.pages.push(Page { key: DROP, row });
            self.panel.row = Some(examine::LEAVE);
            self.panel.read = 0;
            self.panel.filter.clear();
            return Ok(());
        }
        self.examine_work(at, offer)
    }

    /// A step onto a ledge in sight opens its menu in place of the step, and
    /// an animal refuses it. False if this key does nothing of the kind.
    pub(crate) fn step_onto_ledge(&mut self, key: char) -> Result<bool> {
        let Some(at) = self
            .cautious_step(key)
            .and_then(|dir| self.mission.world.ledge_ahead(dir))
        else {
            return Ok(false);
        };
        let world = &self.mission.world;
        if let Some(mount) = world.ridden_animal() {
            if mount.is_mech() {
                return Ok(false);
            }
            let [ko, en] =
                [Language::Ko, Language::En].map(|l| l.creature_name(world, mount).to_owned());
            self.decline_interaction(
                &format!("{ko}(이)가 낭떠러지로 움직이길 거부합니다!"),
                &format!("Your {en} refuses to move over that ledge!"),
            );
            return Ok(true);
        }
        if examine::offers(self, at).is_empty() {
            return Ok(false);
        }
        self.open_panel(EXAMINE.id)?;
        self.interact_at(at)?;
        Ok(true)
    }
}
