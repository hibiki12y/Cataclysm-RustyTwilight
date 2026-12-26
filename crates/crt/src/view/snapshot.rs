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
    /// Active grab warning surfaced directly to top HUD warnings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grabbed: Option<String>,
    /// Active injury/pain/bleed/bite/infection summary for top HUD warnings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub injuries_alert: Option<String>,
    /// Ranged aiming telemetry when `mode == Mode::Aim`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aim: Option<AimInfo>,
    /// Active overmap exit / survival guidance description.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guide: Option<String>,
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
    /// Remaining seconds in timed survival/relay mode when no calendar clock exists.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub countdown_seconds: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    pub health: Gauge,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub vitals_only: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worst_limb: Option<LimbGauge>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stamina: Option<Gauge>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power: Option<Gauge>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mana: Option<Gauge>,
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct LimbGauge {
    pub label: String,
    pub value: u32,
    pub max: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct AimInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weapon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ammo: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fire_mode: Option<String>,
    pub recoil: u32,
    pub distance: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_hp: Option<u16>,
    pub blocked: bool,
    pub hint: String,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub healthy_kcal: Option<i32>,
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
        let countdown_seconds = if now.is_none()
            && (mission.in_sector() || mission.survival)
            && !mission.phase.finished()
        {
            u32::try_from(mission.remaining() / u64::from(crt_core::MOVES_PER_TURN)).ok()
        } else {
            None
        };
        let worst_limb = world.injuries().and_then(|inj| {
            inj.parts()
                .filter(|(_, st)| st.hp < st.max_hp && st.max_hp > 0)
                .min_by_key(|(_, st)| (u64::from(st.hp) * 100 / u64::from(st.max_hp.max(1)), st.hp))
                .map(|(part, st)| LimbGauge {
                    label: language.body_part(part).to_owned(),
                    value: st.hp.into(),
                    max: st.max_hp.into(),
                })
        });
        let power = (world.bionic_capacity_j() > 0).then(|| Gauge {
            value: u32::try_from(world.bionic_power_j()).unwrap_or(u32::MAX),
            max: u32::try_from(world.bionic_capacity_j()).unwrap_or(u32::MAX),
        });
        let mana = (world.magic_enabled() && world.max_mana() > 0).then(|| Gauge {
            value: world.mana(),
            max: world.max_mana(),
        });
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
            countdown_seconds,
            seed: mission.seed(),
            health: Gauge {
                value: world.hp().into(),
                max: PLAYER_MAX_HP.into(),
            },
            vitals_only: world.injuries().is_some(),
            worst_limb,
            stamina: world.survivor().map(|survivor| Gauge {
                value: survivor.stamina,
                max: world.stamina_max(),
            }),
            power,
            mana,
            pace,
            needs: world.needs().map(|n| Needs {
                hunger: n.hunger,
                thirst: n.thirst,
                fatigue: n.fatigue,
                healthy_kcal: Some(n.healthy_kcal),
            }),
            finished: mission.phase.finished(),
            traps: world.traps_enabled(),
            reported: game.notice.is_some(),
            event: line(0),
            message: line(1),
        }
    }
}

fn build_aim_info(game: &Session, view: &View) -> Option<AimInfo> {
    if game.mode != Mode::Aim {
        return None;
    }
    let cursor = game.aim?;
    let world = &game.mission.world;
    let target = cursor.target;
    let here = world.player();
    let distance = here.x.abs_diff(target.x).max(here.y.abs_diff(target.y));
    let (weapon, ammo, fire_mode) = if let Some(thrown_id) = cursor.thrown {
        let name = world.instance(thrown_id).map(|it| {
            view.name_of(&game.mission, Some(it.id), it.kind)
                .to_string()
        });
        (
            name,
            None,
            Some(view.language.text("투척", "Throw").to_owned()),
        )
    } else if let Some(gun) = world.wielded_ranged() {
        let wname = view
            .name_of(&game.mission, world.weapon_instance(), gun.weapon)
            .to_string();
        let ammo_text = view.ammo_text(world, &gun, false);
        let mode = world
            .weapon_instance()
            .and_then(|id| world.fire_mode(id))
            .map(str::to_owned);
        (Some(wname), Some(ammo_text), mode)
    } else {
        (None, None, None)
    };
    let preview = cursor.thrown.is_none().then(|| world.shot_preview(target));
    let blocked = preview.as_ref().is_some_and(|p| p.is_err());
    let (target_name, target_hp) = if let Some(monster) = world
        .monsters()
        .iter()
        .find(|m| m.position == target && world.can_see_monster(m))
    {
        let (_, _, name) = view.live_monster(&game.mission, monster);
        (Some(name.to_owned()), Some(monster.hp))
    } else if let Some(npc) = world.npc_at(target).filter(|_| world.can_see(target)) {
        (Some(npc.name.clone()), Some(npc.hp))
    } else if target == here {
        (
            Some(view.language.text("생존자", "You").to_owned()),
            Some(world.hp()),
        )
    } else if !world.can_see(target) {
        (
            Some(view.language.text("보이지 않음", "Out of sight").to_owned()),
            None,
        )
    } else {
        (None, None)
    };
    let recoil = world.target_recoil(target);
    let hint = match &preview {
        Some(Err(outcome)) => view.shot_error(world, *outcome).to_owned(),
        _ => view
            .language
            .text(
                "X 조준점 · • 예상 경로 · × 장애물",
                "X target · • flight path · × obstacle",
            )
            .to_owned(),
    };
    Some(AimInfo {
        weapon,
        ammo,
        fire_mode,
        recoil,
        distance,
        target_name,
        target_hp,
        blocked,
        hint,
    })
}

fn build_guide_label(game: &Session, language: Language) -> Option<String> {
    if !game.guide {
        return None;
    }
    if let Some(dir) = game.guide_exit {
        let label = match dir {
            Direction::East => language.text("동쪽 출구 (> 이동)", "East exit (> walk)"),
            Direction::South => language.text("남쪽 출구 (> 이동)", "South exit (> walk)"),
            Direction::West => language.text("서쪽 출구 (> 이동)", "West exit (> walk)"),
            Direction::North => language.text("북쪽 출구 (> 이동)", "North exit (> walk)"),
            _ => language.text("출구 (> 이동)", "Exit (> walk)"),
        };
        return Some(label.to_owned());
    }
    if game.guide_stair.is_some() {
        return Some(
            language
                .text("계단 안내 (> 이동)", "Stairs guide (> walk)")
                .to_owned(),
        );
    }
    if game.mission.valley.is_some() && game.mission.campaign.is_none() {
        return Some(
            language
                .text("목표 경로 안내 중", "Objective guide active")
                .to_owned(),
        );
    }
    None
}

impl Snapshot {
    pub fn new(game: &Session, status: Status, language: Language) -> Self {
        let prepared = panels::PreparedPanel::new(game, language);
        let screen = View {
            language,
            color: true,
        }
        .screen_without_map_with(game, 84, 34, &prepared);
        let view = View {
            language,
            color: false,
        };
        let mut scene = Scene::new(Seen::new(game));
        scene.marks.extend(prepared.marks);
        scene.focus = scene.focus.or(game.map_cursor().map(|cursor| cursor.at));
        let actions = language.choices_with(game, prepared.list.as_ref());
        let scrollable = scrollable_with(game, prepared.has_rows);
        let grabbed = game.mission.world.grabbed().then(|| {
            language
                .text("붙잡힘! @ → G 탈출", "Grabbed! @ → G break free")
                .to_owned()
        });
        let injuries_alert = game.mission.world.injuries().and_then(|inj| {
            let has_alert = inj.pain() > 0
                || inj
                    .parts()
                    .any(|(_, s)| s.bleeding > 0 || s.fractured || s.infected || s.bitten);
            has_alert.then(|| view.injury_summary(&game.mission, 95).trim().to_owned())
        });
        let aim = build_aim_info(game, &view);
        let guide = build_guide_label(game, language);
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
            grabbed,
            injuries_alert,
            aim,
            guide,
            visuals: game.mission.world.visuals_active(),
            heard: heard_for(game),
        }
    }
}
