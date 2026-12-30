//! The question for a book, a lesson, a winch and work on a vehicle. The world
//! forgets what is left of such work, so the question keeps it.
use std::collections::BTreeSet;

use anyhow::{Context, Result};
use crt_core::{Disturbed, World};

use super::{Distraction, Rest, Task};
use crate::{
    controls::{rest::Look, PowersPage, PowersReport, Session},
    messages::Message,
    mission::Phase,
    view::{marks::Tone, names::said_languages},
};

impl Task {
    /// BN reads a manual with `ACT_READ` and a spellbook with
    /// `ACT_STUDY_SPELL`.
    pub(super) fn of_work(rest: &Disturbed) -> Self {
        match rest {
            Disturbed::Manual { .. } => Self::Read,
            Disturbed::Spell { .. } | Disturbed::Practice { .. } => Self::Study,
            Disturbed::Engine { .. } => Self::StartEngine,
            Disturbed::Winch { .. } => Self::Winch,
            Disturbed::Lesson { .. } => Self::Lesson,
            Disturbed::Vehicle(_) => Self::Vehicle,
        }
    }
}

/// `Character::learn_ma`, with the style of a manual.
fn learned(world: &World, manual: u64) -> Option<Message> {
    let style = world.martial_manual(manual)?;
    let data = world.map().catalog();
    let [ko, en] = said_languages().map(|l| l.style_name(data, &style.id).to_string());
    Some(Message::new(
        Tone::Good,
        &format!("{ko}을(를) 익혔습니다."),
        &format!("You learn {en}."),
    ))
}

impl Session<'_> {
    /// Tell how the reading of a manual ended.
    pub(in crate::controls) fn tell_manual(&mut self, manual: u64, complete: bool) {
        let world = &self.mission.world;
        let told = learned(world, manual).filter(|_| complete);
        self.tell(told.unwrap_or_else(|| {
            Message::new(Tone::Warn, "읽기를 멈췄습니다.", "You stop reading.")
        }));
    }

    /// Ask about the work that the last action did not finish, or go on with
    /// it if the player ignores the reason. `look` is from before that action.
    /// False: the work is over, and nothing has told so yet.
    pub(in crate::controls) fn follow_work(
        &mut self,
        mut look: Look,
        ignored: BTreeSet<Distraction>,
    ) -> bool {
        let asks = self.mission.scenario_world();
        let off = &self.scenario_controls.ignored_distractions | &ignored;
        loop {
            let world = &mut self.mission.world;
            let Some(rest) = world.take_disturbed() else {
                return false;
            };
            let news = look.news(world).or_else(|| Look::seen_again(world));
            match news.filter(|_| asks) {
                Some((kind, reason)) if !off.contains(&kind) => {
                    let task = Task::of_work(&rest);
                    self.ask_about_rest((kind, reason), task, ignored, Rest::Work(rest));
                    return true;
                }
                // Without a question the key stays turned, as it always did.
                None if !matches!(rest, Disturbed::Engine { .. }) => return false,
                _ => {}
            }
            look = Look::new(world);
            match self.work_on(&rest) {
                Ok(true) => return true,
                Ok(false) => {}
                Err(_) => return false,
            }
        }
    }

    /// The answer `No`.
    pub(super) fn go_on_working(
        &mut self,
        rest: &Disturbed,
        ignored: BTreeSet<Distraction>,
    ) -> Result<()> {
        let look = Look::new(&self.mission.world);
        let complete = self.work_on(rest)?;
        self.scenario_controls.interrupted = None;
        if !complete && !self.follow_work(look, ignored) {
            self.stop_working(rest);
        }
        Ok(())
    }

    /// Other work than a manual has a report that tells its end.
    pub(super) fn stop_working(&mut self, rest: &Disturbed) {
        if let Disturbed::Manual { book, .. } = rest {
            self.tell_manual(*book, false);
        }
    }

    /// Work until the end or the next disturbance. True at the end.
    fn work_on(&mut self, rest: &Disturbed) -> Result<bool> {
        let complete = match rest {
            Disturbed::Engine { .. } => self.mission.start_on(rest)?,
            Disturbed::Winch { .. } => self.mission.winch_on(rest)?,
            Disturbed::Lesson { teacher } => self.mission.study_on(*teacher)?,
            Disturbed::Vehicle(_) => self.mission.vehicle_work_on(rest)?,
            Disturbed::Manual { book, .. } => {
                let report = self.mission.world.read_on(rest)?;
                self.mission.clear_work_reports();
                if report.complete {
                    self.tell_manual(*book, true);
                }
                report.complete
            }
            Disturbed::Spell { .. } | Disturbed::Practice { .. } => {
                let report = self.mission.world.read_on(rest)?;
                self.mission.clear_work_reports();
                let campaign = self.mission.campaign.as_mut().context("campaign")?;
                campaign.powers_report = Some(PowersReport {
                    moves: report.moves,
                    complete: report.complete,
                    experience: report.experience,
                    ..PowersReport::of(PowersPage::Books)
                });
                report.complete
            }
        };
        self.mission.last = None;
        if self.mission.world.hp() == 0 {
            self.mission.phase = Phase::Dead;
        }
        Ok(complete)
    }
}
