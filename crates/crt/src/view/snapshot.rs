//! Everything a client needs to draw the game for its player. It is a pure
//! function of its arguments, owns its data and holds no file path. Build it
//! once per change of the session or the desk, not once per picture.
use crt_core::{Direction, PLAYER_MAX_HP};
use serde::Serialize;

pub(crate) use super::actions::ActionItem;
use super::{
    panels::{self, ListPanel},
    question::{self, Prompt},
    scene::Scene,
    screen::{map_mode, plain, scrollable_with, Screen},
    sight::Seen,
    tutorial, Language, View,
};
use crate::{
    client::{
        sounds::{heard_for, Heard},
        status::Status,
    },
    controls::{Mode, Session},
};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Snapshot {
    pub language: Language,
    pub mode: Mode,
    /// Rises with every recorded action and never goes down. An event with a
    /// new number is played once. Nothing is played for the first snapshot.
    pub action: u64,
    /// Covers everything below, which stays as it was. Any command that is
    /// not one of its answers cancels it and does nothing else, except for
    /// save, load, slot and quit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub question: Option<Prompt>,
    /// The tutorial lesson that covers the game.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lesson: Option<tutorial::Card>,
    /// The route, the save slots and the last refusal of this front end.
    pub status: Status,
    /// Draw the scene. Otherwise the screen replaces it.
    pub map: bool,
    pub editing: bool,
    pub scrollable: bool,
    /// The text of 84 columns and 24 rows, without the map.
    pub screen: Screen,
    pub scene: Scene,
    pub hud: Hud,
    pub actions: Vec<ActionItem>,
    /// Paging, cursor, filter and confirmation of the open screen.
    pub navigation: Vec<ActionItem>,
    /// The open list as data. The rows of the screen are made from it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub list: Option<ListPanel>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flames: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub healing: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blast_toll: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trap: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vehicle: Option<String>,
    /// BN `visuals` screen distortion is active.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub visuals: bool,
    /// Sound cues heard during `action`. A front end plays them only when
    /// `action` is strictly greater than the last action it played.
    pub heard: Heard,
}

/// The survivor's own condition and the state of the game as numbers. It
/// holds nothing that the text screens do not show.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Hud {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clock: Option<Clock>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approx_clock: Option<ApproxClock>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    pub health: Gauge,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stamina: Option<Gauge>,
    pub pace: Pace,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needs: Option<Needs>,
    pub finished: bool,
    /// Traps can be found and inspected in this game.
    pub traps: bool,
    /// The notice line reports the last action. It then goes before the
    /// event line.
    pub reported: bool,
    /// The two lines under the map: what happened, and the last action.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Clock {
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ApproxClock {
    pub day: u8,
    pub label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Gauge {
    pub value: u32,
    pub max: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "by", rename_all = "snake_case")]
pub(crate) enum Pace {
    Walking {
        speed: u32,
    },
    Running {
        speed: u32,
    },
    /// On board without the wheel. `walks` is set in campaigns that let one
    /// walk around, and `speed` while such a vehicle rolls.
    Passenger {
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        walks: bool,
        #[serde(skip_serializing_if = "is_still")]
        speed: i8,
    },
    /// Speed in squares per action, negative in reverse, and charge in kJ.
    Driving {
        heading: Direction,
        speed: i8,
        engine: bool,
        charge: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Needs {
    pub hunger: i32,
    pub thirst: i32,
    pub fatigue: i32,
}

fn is_still(speed: &i8) -> bool {
    *speed == 0
}

impl Hud {
    fn new(game: &Session, screen: &Screen, language: Language) -> Self {
        let mission = &game.mission;
        let world = &mission.world;
        let pace = if world.passenger_only() {
            Pace::Passenger {
                walks: world.rider(),
                speed: world
                    .boarded_vehicle()
                    .filter(|_| world.rider())
                    .map_or(0, |v| v.speed),
            }
        } else if let Some(v) = world.boarded_vehicle() {
            Pace::Driving {
                heading: v.facing,
                speed: v.speed,
                engine: v.engine_on,
                charge: v.charge(),
            }
        } else if world.is_running() {
            Pace::Running {
                speed: world.speed(),
            }
        } else {
            Pace::Walking {
                speed: world.speed(),
            }
        };
        let line = |index: usize| {
            let row = screen.body.get(index).filter(|_| map_mode(game))?;
            Some(plain(&row.line))
        };
        let exact = world.shows_exact_time();
        let now = mission.clock();
        Self {
            clock: now.filter(|_| exact).map(|now| Clock {
                day: now.day,
                hour: now.hour,
                minute: now.minute,
                second: now.second,
            }),
            approx_clock: now.filter(|_| !exact).map(|now| ApproxClock {
                day: now.day,
                label: crt_core::World::approx_time_label(now, language.korean()).to_owned(),
            }),
            seed: mission.seed(),
            health: Gauge {
                value: world.hp().into(),
                max: PLAYER_MAX_HP.into(),
            },
            stamina: world.survivor().map(|survivor| Gauge {
                value: survivor.stamina,
                max: world.stamina_max(),
            }),
            pace,
            needs: world.needs().map(|n| Needs {
                hunger: n.hunger,
                thirst: n.thirst,
                fatigue: n.fatigue,
            }),
            finished: mission.phase.finished(),
            traps: world.traps_enabled(),
            reported: game.notice.is_some(),
            event: line(0),
            message: line(1),
        }
    }
}

impl Snapshot {
    pub fn new(game: &Session, status: Status, language: Language) -> Self {
        let prepared = panels::PreparedPanel::new(game, language);
        let screen = View {
            language,
            color: true,
        }
        .screen_without_map_with(game, 84, 24, &prepared);
        let view = View {
            language,
            color: false,
        };
        let mut scene = Scene::new(Seen::new(game));
        scene.marks.extend(prepared.marks);
        scene.focus = scene.focus.or(game.map_cursor().map(|cursor| cursor.at));
        let actions = language.choices_with(game, prepared.list.as_ref());
        let scrollable = scrollable_with(game, prepared.has_rows);
        Self {
            language,
            mode: game.mode,
            action: game.action_number(),
            question: question::prompt(game, language),
            lesson: tutorial::card(game, language),
            status,
            map: map_mode(game),
            editing: game.editing(),
            scrollable,
            scene,
            hud: Hud::new(game, &screen, language),
            screen,
            actions,
            navigation: language.navigation(game),
            list: prepared.list,
            flames: view.flame_line(&game.mission, 95),
            healing: view
                .sunburn_line(&game.mission, 95)
                .or_else(|| view.healing_line(&game.mission, 95)),
            blast_toll: view.toll_line(&game.mission, 95),
            trap: view.trap_feedback(&game.mission, 95),
            vehicle: view.vehicle_feedback(&game.mission, 95),
            visuals: game.mission.world.visuals_active(),
            heard: heard_for(game),
        }
    }
}
