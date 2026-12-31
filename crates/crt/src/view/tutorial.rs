//! The panel of the tutorial as data: the goals of the chapter, how to do the
//! one of now, and the hints that a front end shows one after the other.
use serde::Serialize;

use super::{scene::MapWindow, Language};
use crate::{
    controls::Session,
    mission::tutorial::{Scene, Wish, Words, CHAPTERS},
};
use crt_core::Point;

/// Commands without progress before each hint, for a front end that has no
/// clock. The browser counts seconds as well and takes what comes first.
const PATIENCE: [u32; 3] = [15, 30, 45];

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct GoalRow {
    pub id: &'static str,
    pub text: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub done: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub now: bool,
}

/// Keys stand in the texts as `<press_ID>`. The front end puts its own there.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct GoalPanel {
    pub chapter: &'static str,
    pub title: String,
    pub number: usize,
    pub of: usize,
    pub goals: Vec<GoalRow>,
    /// The story before the first goal, the way to do the goal of now, or
    /// the last word of the chapter.
    pub text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hints: Vec<String>,
    /// How many hints are due by the number of commands. After the last one
    /// the square and the key light up.
    pub level: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<&'static str>,
    /// A square of the scene that is drawn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mark: Option<Point>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub done: bool,
    /// Why the last attempt ended.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
    /// All finished chapters, for a front end that keeps them.
    pub finished: Vec<String>,
    /// The player is on the way out: `create` a survivor, or just `leave`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit: Option<&'static str>,
}

impl GoalPanel {
    /// `web` asks for squares of the wider scene that the browser draws.
    pub(crate) fn new(game: &Session, language: Language, web: bool) -> Option<Self> {
        let tr = |[ko, en]: Words| language.text(ko, en).to_owned();
        let course = game.course.as_ref()?;
        let chapter = course.current();
        let now = course.now();
        let goals = chapter.goals.iter().map(|goal| GoalRow {
            id: goal.id,
            text: tr(goal.text),
            done: course.met.contains(goal.id),
            now: now.is_some_and(|now| now.id == goal.id),
        });
        // In the terminal, `^` toggles the flashlight directly (controls.rs)
        // because `; !` only consumes food/medicine/remedies. Web keeps
        // `<press_apply>` (`a`), which opens the full Apply selector.
        let dark_light = !web && chapter.id == "dark" && now.is_some_and(|goal| goal.id == "light");
        let text = match now {
            Some(goal) => {
                let how = if dark_light {
                    tr([
                        "^ 키를 눌러 손전등을 켭니다.",
                        "Press ^ to turn on the flashlight.",
                    ])
                } else {
                    tr(goal.how)
                };
                if course.met.is_empty() {
                    format!("{}\n{how}", tr(chapter.intro))
                } else {
                    how
                }
            }
            None => tr(chapter.outro),
        };
        let scene = Scene::new(game);
        let mark = now.and_then(|goal| goal.mark);
        let mark = mark.and_then(|mark| scene.point(mark(&scene)?));
        let window = MapWindow::for_mission(&game.mission).filter(|_| web);
        let shown = |at: Point| match window {
            Some(window) => window.project([i16::try_from(at.x).ok()?, i16::try_from(at.y).ok()?]),
            None => Some(at),
        };
        Some(Self {
            chapter: chapter.id,
            title: tr(chapter.title),
            number: chapter.index() + 1,
            of: CHAPTERS.len(),
            goals: goals.collect(),
            text,
            hints: now.map_or_else(Vec::new, |goal| {
                let mut hints = goal.hints;
                if dark_light {
                    hints[1] = [
                        "^ 키로 소지품의 손전등을 켜세요.",
                        "Press ^ to switch on the flashlight in your bag.",
                    ];
                }
                hints
                    .map(tr)
                    .into_iter()
                    .filter(|hint| !hint.is_empty())
                    .collect()
            }),
            level: PATIENCE.iter().filter(|&&n| course.idle >= n).count(),
            action: now.and_then(|goal| Some(goal.action?(&scene))),
            mark: mark.and_then(shown),
            done: now.is_none(),
            failed: course.failed.map(tr),
            finished: course.done.iter().cloned().collect(),
            exit: course.wish.and_then(|wish| match wish {
                Wish::Create => Some("create"),
                Wish::Leave => Some("leave"),
                Wish::Chapter(_) => None,
            }),
        })
    }

    /// What a text screen shows: the hint that is due, or the way to do it.
    pub(crate) fn advice(&self) -> String {
        let hint = self.level.min(self.hints.len()).checked_sub(1);
        let text = hint.map_or(&self.text, |hint| &self.hints[hint]);
        self.failed.as_ref().map_or_else(
            || keyed(text),
            |failed| format!("{failed}\n{}", keyed(text)),
        )
    }

    /// The square to light up in a front end without a clock.
    pub(crate) fn lit(&self) -> Option<Point> {
        self.mark.filter(|_| self.level > self.hints.len())
    }

    /// The goal of now with its place among all of them.
    pub(crate) fn headline(&self) -> String {
        let goal = self.goals.iter().position(|goal| goal.now);
        let Some(goal) = goal else {
            return format!("{}/{} {}", self.number, self.of, self.title);
        };
        let text = &self.goals[goal].text;
        format!(
            "{}/{} [{}/{}] {text}",
            self.number,
            self.of,
            goal + 1,
            self.goals.len()
        )
    }
}

/// The keys of the terminal and the window for the actions that the goals
/// name. What is done to an item takes two: the first opens the list of the
/// carried items, and the second acts on the row that is selected there.
pub(crate) const KEYS: [(&str, &str); 24] = [
    ("DOWN", "↓"),
    ("LEFT", "←"),
    ("LEVEL_DOWN", "["),
    ("LEVEL_UP", "]"),
    ("RIGHT", "→"),
    ("UP", "↑"),
    ("apply", "; !"),
    ("close", "c"),
    ("construct", "|"),
    ("control_vehicle", "$"),
    ("craft", "+"),
    ("drop", "; ."),
    ("eat", "; !"),
    ("fire", "*"),
    ("inventory", "i"),
    ("look", "`"),
    ("open", "o"),
    ("pause", "."),
    ("pickup", ","),
    ("read", "; b"),
    ("sleep", "~ Z 8"),
    ("throw", "; @"),
    ("wear", "; e"),
    ("wield", "; x"),
];

/// Put the keys of the terminal into a text.
pub(crate) fn keyed(text: &str) -> String {
    let mut parts = text.split("<press_");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let (id, rest) = part.split_once('>').unwrap_or((part, ""));
        let key = KEYS.iter().find(|(known, _)| *known == id);
        out.push_str(key.map_or("F1", |(_, key)| key));
        out.push_str(rest);
    }
    out
}
