//! The order of a riot robot to be cuffed, after the menu of BN
//! `mattack::riotbot`. It waits for an answer like the question of sleep.

use anyhow::{bail, Context, Result};
use crt_core::{ArrestAnswer, ArrestOutcome};

use super::{
    panels::{Deed, PanelDef, Step},
    Session,
};
use crate::{
    messages::Message,
    view::{
        marks::Tone,
        panels::{ListPanel, PanelRow},
        Language,
    },
};

pub(crate) const ID: &str = "arrest-order";

pub(crate) const PANEL: PanelDef = PanelDef {
    id: ID,
    key: None,
    label: ("체포 명령", "Arrest order"),
    available: |game| {
        game.mission.world.arrest_question().is_some() && !game.mission.phase.finished()
    },
    open: |_| Step::Free,
    content: |game, _, language| list(game, language),
    choose,
};

fn list(game: &Session, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let mut list = ListPanel::new(
        ID,
        tr(
            "진압 로봇이 수갑을 받으라고 명령합니다.",
            "The riotbot orders you to be cuffed.",
        ),
    );
    let mut rows = vec![
        tr("체포에 응합니다", "Allow yourself to be arrested"),
        tr("체포에 저항합니다", "Resist arrest"),
    ];
    if game.mission.world.arrest_question() == Some(true) {
        rows.push(tr("죽은 척합니다", "Feign death"));
    }
    list.rows = rows
        .into_iter()
        .zip(1..)
        .map(|(text, id)| PanelRow::new(id, [text]))
        .collect();
    list.action('.', tr("고르기", "Choose"));
    list
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    if *deed != Deed::Act('.') && *deed != Deed::Act('a') {
        bail!("no such action");
    }
    let answer = [
        ArrestAnswer::Allow,
        ArrestAnswer::Resist,
        ArrestAnswer::FeignDeath,
    ];
    let answer = row
        .checked_sub(1)
        .and_then(|at| answer.get(usize::try_from(at).ok()?))
        .context("no such answer")?;
    let (tone, ko, en) = match game.mission.world.answer_arrest(*answer)? {
        ArrestOutcome::Cuffed => (
            Tone::Warn,
            "로봇이 당신에게 수갑을 채웁니다.",
            "The robot puts handcuffs on you.",
        ),
        ArrestOutcome::SlippedOut => (
            Tone::Good,
            "닫히는 수갑에서 재빨리 빠져나왔습니다.",
            "You deftly slip out of the handcuffs!",
        ),
        ArrestOutcome::Gassed => (
            Tone::Warn,
            "로봇이 최루 가스를 분사합니다!",
            "The robot sprays tear gas!",
        ),
        ArrestOutcome::Fooled => (
            Tone::Good,
            "발작하는 척하자 로봇이 물러납니다.",
            "You feign a fit, and the riotbot backs off.",
        ),
        ArrestOutcome::SeenThrough => (
            Tone::Warn,
            "어설픈 연기였습니다. 로봇이 최루 가스를 뿌립니다!",
            "It is not fooled. The robot sprays tear gas!",
        ),
    };
    game.tell(Message::new(tone, ko, en));
    Ok(Step::Changed)
}

impl Session<'_> {
    /// Show the order as soon as a robot gives it.
    pub(super) fn arrest_order(&mut self) -> Result<()> {
        if self.mission.world.arrest_question().is_some() && !self.mission.phase.finished() {
            self.open_panel(ID)?;
        }
        Ok(())
    }
}
