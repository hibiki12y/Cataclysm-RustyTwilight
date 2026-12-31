//! The tutorial: short chapters in small places that were drawn for them. A
//! chapter is an ordinary scenario world with the rules of the game, so what
//! a player learns here is what a campaign asks of them.
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

use anyhow::{Context, Result};
use crt_core::{
    character::CharacterOptions, overmap::PracticeGround, Catalog, MapLibrary, Survivor, World,
};
use serde::{Deserialize, Serialize};

use super::{ClockStart, Mission, PickupMode, Start};
use crate::{controls::Session, view::Language};

mod advanced;
mod chapters;
mod scene;

pub(crate) use chapters::CHAPTERS;
pub(crate) use scene::Scene;

/// Every game of a chapter begins with the same dice.
const SEED: u64 = 1;

/// The Korean and the English text. `<press_ID>` stands for the key of an
/// action, which each front end reads from its own table.
pub(crate) type Words = [&'static str; 2];

/// A square of the starting tile and its floor.
pub(crate) type Spot = [i32; 3];

/// One thing to do. The state of the game says when it is done, never a key.
pub(crate) struct Goal {
    pub id: &'static str,
    pub text: Words,
    /// How to do it, with the key and with the mouse or a finger.
    pub how: Words,
    /// Shown one after the other when the player makes no progress.
    pub hints: [Words; 2],
    /// The action whose key and button light up at last.
    pub action: Option<fn(&Scene) -> &'static str>,
    /// The square that lights up at last.
    pub mark: Option<fn(&Scene) -> Option<Spot>>,
    /// Goals that must be done first, where doing this one earlier would
    /// mean nothing: a door that was never opened is already closed.
    pub after: &'static [&'static str],
    pub done: fn(&Scene) -> bool,
}

pub(crate) struct Chapter {
    /// Saves name it, so it can never change.
    pub id: &'static str,
    pub title: Words,
    /// What the player reads before the first goal.
    pub intro: Words,
    /// What the player reads at the end.
    pub outro: Words,
    ground: &'static str,
    hour: u8,
    /// What the place cannot say: wounds, needs and things in the bag.
    prepare: fn(&mut World) -> Result<()>,
    pub goals: &'static [Goal],
    /// Why the chapter cannot be finished any more. Death is always one.
    pub lost: fn(&Scene) -> Option<Words>,
}

impl std::fmt::Debug for Chapter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Chapter").field(&self.id).finish()
    }
}

impl PartialEq for Chapter {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Chapter {
    pub(crate) fn find(id: &str) -> Option<&'static Self> {
        CHAPTERS.iter().find(|chapter| chapter.id == id)
    }

    /// Its place in the book, from zero.
    pub(crate) fn index(&self) -> usize {
        let place = CHAPTERS.iter().position(|chapter| chapter == self);
        place.expect("a chapter of the tutorial")
    }

    pub(crate) fn next(&self) -> Option<&'static Self> {
        CHAPTERS.get(self.index() + 1)
    }

    pub(super) fn ground(&self) -> Result<Arc<PracticeGround>> {
        PracticeGround::read(self.ground)
            .with_context(|| format!("the place of the chapter {}", self.id))
    }

    pub(super) fn prepare(&self, world: &mut World) -> Result<()> {
        (self.prepare)(world).with_context(|| format!("preparing the chapter {}", self.id))
    }

    /// A new game of this chapter.
    pub(crate) fn session<'a>(
        &'static self,
        data: &'a Catalog,
        maps: &'a MapLibrary,
        done: BTreeSet<String>,
    ) -> Result<Session<'a>> {
        let mut session = Session::new(Start::tutorial(self, data).build(data, Some(maps))?);
        if let Some(course) = &mut session.course {
            course.done = done;
            course.done.retain(|id| Self::find(id).is_some());
        }
        session.follow_course();
        Ok(session)
    }
}

/// What the player wants next. The client answers it, because another chapter
/// is another game.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Wish {
    Chapter(&'static Chapter),
    /// Make a survivor for a real game.
    Create,
    Leave,
}

/// The progress of a player. It is saved beside the game and stays readable
/// when the place of a chapter has changed since.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Course {
    pub chapter: String,
    /// Finished chapters.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub done: BTreeSet<String>,
    /// Finished goals of this chapter.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub met: BTreeSet<String>,
    /// Commands since the last progress, for the hints of a front end that
    /// has no clock.
    #[serde(skip)]
    pub idle: u32,
    /// Why the last attempt ended.
    #[serde(skip)]
    pub failed: Option<Words>,
    #[serde(skip)]
    pub wish: Option<Wish>,
}

impl Course {
    pub(crate) fn new(chapter: &Chapter) -> Self {
        Self {
            chapter: chapter.id.into(),
            ..Self::default()
        }
    }

    pub(crate) fn current(&self) -> &'static Chapter {
        Chapter::find(&self.chapter).unwrap_or(&CHAPTERS[0])
    }

    pub(crate) fn finished(&self) -> bool {
        self.done.contains(&self.chapter)
            && self
                .current()
                .goals
                .iter()
                .all(|goal| self.met.contains(goal.id))
    }

    /// The first goal that is open now.
    pub(crate) fn now(&self) -> Option<&'static Goal> {
        let mut open = self.current().goals.iter();
        open.find(|goal| !self.met.contains(goal.id) && self.offers(goal))
    }

    pub(crate) fn offers(&self, goal: &Goal) -> bool {
        goal.after.iter().all(|id| self.met.contains(*id))
    }

    /// Start the same chapter again. The finished chapters stay finished.
    pub(crate) fn again(&mut self) {
        self.met.clear();
        self.idle = 0;
        self.failed = None;
        self.wish = None;
    }

    /// The place of a player whose game itself is gone.
    pub(crate) fn start<'a>(self, data: &'a Catalog, maps: &'a MapLibrary) -> Result<Session<'a>> {
        self.resume().session(data, maps, self.done)
    }

    /// The chapter to offer to someone who comes back.
    fn resume(&self) -> &'static Chapter {
        let current = self.current();
        if !self.done.contains(current.id) {
            return current;
        }
        let mut open = CHAPTERS.iter();
        open.find(|chapter| !self.done.contains(chapter.id))
            .unwrap_or(current)
    }
}

/// The tutorial has its own save file, beside the given one. The name of the
/// tutorial before this one was `crt-tutorial.json`, which stays untouched.
pub(crate) fn save_path(given: Option<&Path>) -> PathBuf {
    let name = "crt-tutorial-2.json";
    given.map_or_else(|| name.into(), |path| path.with_file_name(name))
}

/// The save of the tutorial before this one.
pub(crate) const FIRST_SAVE: &str = "crt-tutorial.json";

pub(crate) fn tell_new(language: Language) {
    eprintln!(
        "{}",
        language.text(
            "튜토리얼이 새로 바뀌어 처음부터 시작합니다. 예전 저장 파일은 그대로 둡니다.",
            "The tutorial is new and starts from the beginning. Your old save file stays where it is.",
        )
    );
}

/// The way on for a player at a terminal, which has no creation screen.
pub(crate) fn first_campaign(language: Language) -> String {
    let CharacterOptions {
        scenario,
        profession,
        ..
    } = suggestion();
    let text = language.text("이제 진짜 시작입니다", "Now for the real thing");
    format!("{text}: crt --campaign --scenario {scenario} --profession {profession}")
}

/// The survivor of every chapter, an ordinary one without a trade.
pub(crate) fn survivor() -> &'static CharacterOptions {
    static OPTIONS: OnceLock<CharacterOptions> = OnceLock::new();
    OPTIONS.get_or_init(|| CharacterOptions {
        map_start: true,
        single_pool: true,
        ..CharacterOptions::default()
    })
}

/// What suits a first campaign: an evacuee in a shelter with a full pack.
/// The player can change everything about it.
pub(crate) fn suggestion() -> CharacterOptions {
    CharacterOptions {
        map_start: true,
        single_pool: true,
        scenario: "evacuee".into(),
        profession: "camper".into(),
        ..CharacterOptions::default()
    }
}

impl Start<'static> {
    pub(crate) fn tutorial(chapter: &'static Chapter, data: &Catalog) -> Self {
        Self {
            tutorial: Some(chapter),
            campaign: true,
            scenario_world: true,
            character: Some(survivor()),
            clock: ClockStart {
                hour: Some(chapter.hour),
                ..ClockStart::default()
            },
            seed: Some(SEED),
            survivor: Some(Survivor::new(data)),
            pickup: PickupMode::Manual,
            ..Self::default()
        }
    }
}

impl Mission<'_> {
    pub(crate) fn tutorial(&self) -> Option<&'static Chapter> {
        self.campaign.as_ref()?.tutorial
    }
}
