//! Everything a client needs to draw the game for its player. It is a pure
//! function of the session and the language, owns its data and holds no file
//! path. Build it once per change of the session, not once per picture.
use crt_core::{Direction, PLAYER_MAX_HP};
use serde::Serialize;

use super::{
    scene::Scene,
    screen::{map_mode, plain, scrollable, Pick, Screen},
    sight::Seen,
    Language, View,
};
use crate::controls::{Mode, Session};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Snapshot {
    pub language: Language,
    pub mode: Mode,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flames: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trap: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vehicle: Option<String>,
}

/// A button. `key` is the shortcut to print on it, and `pick` is what to
/// send. An action that opens a list by its id has no key.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct ActionItem {
    pub key: Option<char>,
    pub label: String,
    pub pick: Pick,
}

/// The survivor's own condition and the state of the game as numbers. It
/// holds nothing that the text screens do not show.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Hud {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clock: Option<Clock>,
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
    Passenger {},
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

impl Hud {
    fn new(game: &Session, screen: &Screen) -> Self {
        let mission = &game.mission;
        let world = &mission.world;
        let pace = if world.passenger_only() {
            Pace::Passenger {}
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
        Self {
            clock: mission.clock().map(|now| Clock {
                day: now.day,
                hour: now.hour,
                minute: now.minute,
                second: now.second,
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
    pub fn new(game: &Session, language: Language) -> Self {
        let screen = View {
            language,
            color: true,
        }
        .screen_without_map(game, 84, 24);
        let view = View {
            language,
            color: false,
        };
        let (current, actions) = language.actions(game);
        let actions = actions
            .into_iter()
            .map(|(key, label)| ActionItem {
                key: Some(key),
                label: label.into(),
                pick: if current {
                    Pick::Key { key }
                } else {
                    Pick::Open { key }
                },
            })
            .collect();
        Self {
            language,
            mode: game.mode,
            map: map_mode(game),
            editing: game.editing(),
            scrollable: scrollable(game),
            scene: Scene::new(Seen::new(game)),
            hud: Hud::new(game, &screen),
            screen,
            actions,
            navigation: language.navigation(game),
            flames: view.flame_line(&game.mission, 95),
            trap: view.trap_feedback(&game.mission, 95),
            vehicle: view.vehicle_feedback(&game.mission, 95),
        }
    }
}
