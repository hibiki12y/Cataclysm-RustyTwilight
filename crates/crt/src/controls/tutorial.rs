//! What a chapter of the tutorial does after each action, and the list of its
//! chapters. The goals read the state of the game, so every way to do a thing
//! counts.
use anyhow::{ensure, Context, Result};

use super::{
    panels::{Deed, Step, SELECT},
    PanelDef, PanelMenu, Session,
};
use crate::{
    messages::Message,
    mission::{
        tutorial::{Scene, Wish, Words, CHAPTERS},
        Phase,
    },
    view::{
        marks::Tone,
        panels::{ListPanel, PanelRow},
        Language,
    },
};

/// Rows after the chapters.
const NEXT: u64 = 100;
const AGAIN: u64 = 101;
const CREATE: u64 = 102;
const LEAVE: u64 = 103;

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "tutorial",
    key: None,
    label: ("튜토리얼 장 고르기", "Tutorial chapters"),
    available: |game| game.course.is_some(),
    open: |_| Step::Free,
    content,
    choose,
};

fn content(game: &Session, _: &PanelMenu, language: Language) -> ListPanel {
    let tr = |[ko, en]: Words| language.text(ko, en);
    let title = tr(["튜토리얼", "Tutorial"]);
    let mut list = ListPanel::new(PANEL.id, title);
    let Some(course) = &game.course else {
        return list;
    };
    let current = course.current();
    let mut row = |id, text: String, state: &str, detail: Words| {
        let mut row = PanelRow::new(id, [text, state.to_owned()]);
        row.detail = tr(detail).into();
        list.rows.push(row);
    };
    let make = tr(["내 캐릭터 만들기", "Make my own survivor"]);
    let made = [
        "튜토리얼을 마치고 진짜 게임을 시작합니다. 처음 하기 좋은 캐릭터를 추천해 드리며, 모두 바꿀 수 있습니다.",
        "Finish the tutorial and start the real game. We suggest a survivor that suits a first game, and you can change everything.",
    ];
    let finished = course.finished();
    // What comes next stands first, but only when it is time for it.
    match current.next().filter(|_| finished) {
        Some(next) => {
            let text = tr(["다음 장", "Next chapter"]);
            row(NEXT, format!("{text}: {}", tr(next.title)), "", next.intro);
        }
        None if finished => row(CREATE, make.into(), "", made),
        None => {}
    }
    for (id, chapter) in (1..).zip(CHAPTERS) {
        let state = if course.done.contains(chapter.id) {
            ["끝냄", "Done"]
        } else if chapter == current {
            ["하는 중", "Now"]
        } else {
            ["", ""]
        };
        let title = tr(chapter.title);
        row(id, format!("{id}. {title}"), tr(state), chapter.intro);
    }
    let again = [
        "이 장을 처음부터 다시 합니다. 잃는 것은 없습니다.",
        "Start this chapter from the beginning. You lose nothing.",
    ];
    let text = tr(["이 장 다시 하기", "Play this chapter again"]);
    row(AGAIN, text.into(), "", again);
    if let Some(next) = current.next().filter(|_| !finished) {
        let text = tr(["이 장 건너뛰기", "Skip this chapter"]);
        row(NEXT, format!("{text}: {}", tr(next.title)), "", next.intro);
    }
    if !finished || current.next().is_some() {
        row(CREATE, make.into(), "", made);
    }
    let text = tr(["튜토리얼 그만두기", "Leave the tutorial"]);
    let kept = [
        "언제든 돌아와 이어서 할 수 있습니다.",
        "You can come back and go on at any time.",
    ];
    row(LEAVE, text.into(), "", kept);
    list.action('.', tr(["선택", "Choose"]));
    list
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    let course = game.course.as_mut().context("no tutorial")?;
    ensure!(matches!(deed, Deed::Act('.' | SELECT)), "no such action");
    if *deed == Deed::Act(SELECT) {
        return Ok(Step::Free);
    }
    let current = course.current();
    course.wish = Some(match row {
        NEXT => Wish::Chapter(current.next().context("this is the last chapter")?),
        AGAIN => Wish::Chapter(current),
        CREATE => Wish::Create,
        LEAVE => Wish::Leave,
        _ => {
            let index = usize::try_from(row).ok().and_then(|row| row.checked_sub(1));
            let chapter = index.and_then(|index| CHAPTERS.get(index));
            Wish::Chapter(chapter.context("no such chapter")?)
        }
    });
    Ok(Step::Close)
}

impl Session<'_> {
    /// Note every goal that the game shows as done. Returns whether one was.
    pub(crate) fn follow_course(&mut self) -> bool {
        let Some(course) = &self.course else {
            return false;
        };
        let chapter = course.current();
        let mut met = course.met.clone();
        let mut fresh = Vec::new();
        // A goal can open the next one, which may be done as well.
        loop {
            let scene = Scene::new(self);
            let next = chapter.goals.iter().find(|goal| {
                !met.contains(goal.id)
                    && goal.after.iter().all(|id| met.contains(*id))
                    && (goal.done)(&scene)
            });
            let Some(goal) = next else {
                break;
            };
            met.insert(goal.id.into());
            fresh.push(goal);
        }
        if fresh.is_empty() {
            return false;
        }
        let course = self.course.as_mut().expect("a course");
        course.met = met;
        course.idle = 0;
        course.failed = None;
        if chapter
            .goals
            .iter()
            .all(|goal| course.met.contains(goal.id))
        {
            course.done.insert(chapter.id.into());
        }
        for goal in fresh {
            let [ko, en] = goal.text;
            let (ko, en) = (format!("목표 달성: {ko}"), format!("Done: {en}"));
            self.observe_message(Message::new(Tone::Good, &ko, &en));
        }
        true
    }

    /// Why this attempt has ended, if it has.
    pub(crate) fn course_lost(&self) -> Option<Words> {
        let course = self.course.as_ref().filter(|course| !course.finished())?;
        if self.mission.phase == Phase::Dead {
            return Some([
                "당신은 죽었습니다. 여기서는 잃는 것이 없으니 이 장을 처음부터 다시 합니다.",
                "You died. Nothing is lost here, so the chapter starts again.",
            ]);
        }
        (course.current().lost)(&Scene::new(self))
    }

    /// Show the chapters with the cursor on what comes next.
    pub(crate) fn offer_next_chapter(&mut self) {
        let last = self.course.as_ref().map(|c| c.current().next().is_none());
        if let Some(last) = last.filter(|_| self.open_panel(PANEL.id).is_ok()) {
            self.panel.row = Some(if last { CREATE } else { NEXT });
        }
    }
}

#[cfg(test)]
mod tests;
