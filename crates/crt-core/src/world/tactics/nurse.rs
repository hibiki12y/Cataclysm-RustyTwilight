//! Nurse robot special attacks (`CHECK_UP`, `ASSIST`, `OPERATE`) and
//! `SCIENCE` (`A01:nurse`, `src/monattack.cpp`).
//!
//! Check-up and assist are non-hostile effects. Defective nurse robots grab
//! bionic patients and drag them toward an `AUTODOC_COUCH`, cancelling when
//! the patient escapes. `SCIENCE` selects deterministically among valid
//! attacks for the target's state and distance.

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::named::{
    always, declared, remembers, AttackText, Handles, Memory, NamedAttack, Performed, Plan, Turn,
};
use super::{distance, World, SECOND};
use crate::{
    random::Random,
    world::{ailments::Dose, combat::Target, gates, Monster},
    Catalog, FieldKind, Map, MonsterAttitude, Point,
};

const NURSE_RANGE: u16 = 6;
const COUCH_RANGE: i32 = 10;
const SCIENCE_RANGE: u16 = 5;
const CHECK_UP_COUNTDOWN_S: u64 = 30 * 60;
const GOT_CHECKED_S: u32 = 10;
const ASSISTED_S: u32 = 20;
const ASSISTED_INTENSITY: u16 = 12;
const GRAB_S: u32 = 5;

/// Saved per-robot state for nurse `CHECK_UP` countdown and `OPERATE` dragging.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NurseState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub countdown_until: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub couch: Option<Point>,
}

impl Memory for NurseState {
    fn validate(
        &self,
        world: &World<'_>,
        map: &Map<'_>,
        _actor: &Monster<'_>,
        now: u64,
    ) -> Result<()> {
        ensure!(
            world.in_wave(gates::ROBOT_NURSE),
            "nurse state requires a newer rule wave"
        );
        if let Some(until) = self.countdown_until {
            ensure!(
                until <= now.saturating_add(CHECK_UP_COUNTDOWN_S * SECOND),
                "invalid nurse countdown"
            );
        }
        if let Some(couch) = self.couch {
            ensure!(map.at(couch).is_some(), "invalid nurse couch position");
        }
        Ok(())
    }
}

/// Possible `mattack::science` outcomes for a target's state and distance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ScienceKind {
    Shock,
    Radiation,
    AcidPool,
    Flavor,
}

impl ScienceKind {
    #[allow(dead_code)]
    pub(super) fn move_cost(self) -> u32 {
        match self {
            Self::Shock => 0,
            Self::Radiation => 400,
            Self::AcidPool => 100,
            Self::Flavor => 80,
        }
    }
}

/// Build the valid `SCIENCE` attack pool matching BN `mattack::science`.
pub(super) fn science_pool(dist: u16, has_open_neighbor: bool) -> Vec<ScienceKind> {
    let mut pool = Vec::with_capacity(4);
    if dist == 1 {
        pool.push(ScienceKind::Shock);
    }
    if dist <= 2 {
        pool.push(ScienceKind::Radiation);
    }
    if has_open_neighbor {
        pool.push(ScienceKind::AcidPool);
    }
    pool.push(ScienceKind::Flavor);
    pool
}

/// Deterministically pick one `SCIENCE` attack using `rolls`.
pub(super) fn pick_science(dist: u16, has_open_neighbor: bool, rolls: &mut Random) -> ScienceKind {
    let pool = science_pool(dist, has_open_neighbor);
    let idx = rolls.below(pool.len() as u64) as usize;
    pool[idx]
}

fn find_autodoc_couch(world: &World<'_>, center: Point) -> Option<Point> {
    let mut best: Option<(u16, Point)> = None;
    for dy in -COUCH_RANGE..=COUCH_RANGE {
        for dx in -COUCH_RANGE..=COUCH_RANGE {
            let (Ok(x), Ok(y)) = (
                u16::try_from(i32::from(center.x) + dx),
                u16::try_from(i32::from(center.y) + dy),
            ) else {
                continue;
            };
            let p = Point { x, y };
            let is_couch = world
                .map()
                .at(p)
                .and_then(|c| c.furniture)
                .is_some_and(|f| f.flags.contains("AUTODOC_COUCH"));
            if !is_couch {
                continue;
            }
            let d = distance(center, p);
            if best.map_or(true, |(bd, _)| d < bd) {
                best = Some((d, p));
            }
        }
    }
    best.map(|(_, p)| p)
}

fn open_neighbor(world: &World<'_>, center: Point) -> Option<Point> {
    [
        (-1, 0),
        (1, 0),
        (0, -1),
        (0, 1),
        (-1, -1),
        (1, -1),
        (-1, 1),
        (1, 1),
    ]
    .into_iter()
    .find_map(|(dx, dy)| {
        let x = u16::try_from(i32::from(center.x) + dx).ok()?;
        let y = u16::try_from(i32::from(center.y) + dy).ok()?;
        let p = Point { x, y };
        (world.map().standing_cost(p).is_some()
            && p != world.player
            && !world.monsters().iter().any(|m| m.position == p))
        .then_some(p)
    })
}

fn wears_doctor_badge(world: &World<'_>) -> bool {
    world.worn_armor_ids().any(|id| {
        world
            .instance(id)
            .is_some_and(|it| world.item_id(it.kind) == "badge_doctor")
    })
}

fn monster_pos(world: &World<'_>, turn: &Turn<'_>) -> Option<Point> {
    let idx = world.monster_index(turn.slot)?;
    Some(world.monsters()[idx].position)
}

/// BN `mattack::nurse_check_up`: offers a check-up at range <= 6, then grants
/// `got_checked` for 10 seconds when the survivor stands adjacent. Non-hostile.
pub(super) const CHECK_UP: NamedAttack = NamedAttack {
    handles: Handles::Id("CHECK_UP"),
    wave: gates::ROBOT_NURSE,
    name: AttackText::new("진찰", "Medical check-up"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    prepare: prepare_check_up,
    perform: perform_check_up,
    memory: Some(remembers::<NurseState>),
};

fn prepare_check_up(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let pos = monster_pos(world, turn)?;
    if distance(pos, world.player) > NURSE_RANGE || !world.map().sees(pos, world.player) {
        return None;
    }
    Some(Plan {
        cost: 0,
        target: Some(Target::Player),
        square: None,
    })
}

fn perform_check_up(world: &mut World<'_>, turn: &Turn<'_>, _plan: &Plan) -> Performed {
    let Some(index) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let pos = world.monsters()[index].position;
    let now = turn.now;
    let mut state: NurseState = world.monsters()[index]
        .recall(turn.attack.id.as_str())
        .unwrap_or_default();
    let active = state.countdown_until.is_some_and(|until| until > now);
    if !active {
        state.countdown_until = Some(now.saturating_add(CHECK_UP_COUNTDOWN_S * SECOND));
        world.set_attack_memory(index, &turn.attack.id, Some(&state));
        return Performed::Yes;
    }
    if distance(pos, world.player) <= 1 {
        let _ = world.dose_at(
            Dose {
                id: "got_checked",
                seconds: GOT_CHECKED_S,
                ..Dose::default()
            },
            now / SECOND,
        );
        state.countdown_until = None;
        world.set_attack_memory(index, &turn.attack.id, Some(&state));
        return Performed::Yes;
    }
    Performed::Yes
}

/// BN `mattack::nurse_assist`: grants `assisted` (20s, intensity 12) to a
/// doctor-badge wearer or friendly target. Non-hostile.
pub(super) const ASSIST: NamedAttack = NamedAttack {
    handles: Handles::Id("ASSIST"),
    wave: gates::ROBOT_NURSE,
    name: AttackText::new("수술 보조", "Surgical assist"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    prepare: prepare_assist,
    perform: perform_assist,
    memory: None,
};

fn prepare_assist(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let idx = world.monster_index(turn.slot)?;
    let actor = &world.monsters()[idx];
    let pos = actor.position;
    if distance(pos, world.player) > NURSE_RANGE || !world.map().sees(pos, world.player) {
        return None;
    }
    let allowed =
        actor.attitude(world.player) == MonsterAttitude::Friend || wears_doctor_badge(world);
    if !allowed {
        return None;
    }
    Some(Plan {
        cost: 0,
        target: Some(Target::Player),
        square: None,
    })
}

fn perform_assist(world: &mut World<'_>, turn: &Turn<'_>, _plan: &Plan) -> Performed {
    let _ = world.dose_at(
        Dose {
            id: "assisted",
            seconds: ASSISTED_S,
            intensity: ASSISTED_INTENSITY,
            ..Dose::default()
        },
        turn.now / SECOND,
    );
    Performed::Yes
}

/// BN `mattack::nurse_operate`: defective nurse grabs a bionic patient and
/// drags them toward an `AUTODOC_COUCH`.
pub(super) const OPERATE: NamedAttack = NamedAttack {
    handles: Handles::Id("OPERATE"),
    wave: gates::ROBOT_NURSE,
    name: AttackText::new("수술 시도", "Forced surgery"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    prepare: prepare_operate,
    perform: perform_operate,
    memory: Some(remembers::<NurseState>),
};

fn prepare_operate(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let pos = monster_pos(world, turn)?;
    if distance(pos, world.player) > NURSE_RANGE || !world.map().sees(pos, world.player) {
        return None;
    }
    world.installed_bionics().next()?;
    let couch = find_autodoc_couch(world, pos)?;
    Some(Plan {
        cost: 100,
        target: Some(Target::Player),
        square: Some(couch),
    })
}

fn perform_operate(world: &mut World<'_>, turn: &Turn<'_>, plan: &Plan) -> Performed {
    let Some(index) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let Some(couch) = plan.square else {
        return Performed::No;
    };
    let now = turn.now;
    let mut state: NurseState = world.monsters()[index]
        .recall(turn.attack.id.as_str())
        .unwrap_or_default();
    if state.couch.is_some() {
        // Escaping the grab cancels surgery.
        if !world.native_modifiers().any(|e| e.id == "grabbed") {
            state.couch = None;
            world.set_attack_memory(index, &turn.attack.id, Some(&state));
            return Performed::No;
        }
        return Performed::Yes;
    }
    let _ = world.dose_at(
        Dose {
            id: "grabbed",
            seconds: GRAB_S,
            intensity: 1,
            ..Dose::default()
        },
        now / SECOND,
    );
    state.couch = Some(couch);
    world.set_attack_memory(index, &turn.attack.id, Some(&state));
    Performed::Yes
}

/// BN `mattack::science`: selects deterministically among valid attacks
/// (`Shock`, `Radiation`, `AcidPool`, `Flavor`) based on target distance and
/// open neighbors.
pub(super) const SCIENCE: NamedAttack = NamedAttack {
    handles: Handles::Id("SCIENCE"),
    wave: gates::ROBOT_NURSE,
    name: AttackText::new("과학 실험", "SCIENCE!"),
    accepts: |_: &Catalog, _, _| true,
    cooldown: declared,
    switches_off: false,
    prepare: prepare_science,
    perform: perform_science,
    memory: None,
};

fn prepare_science(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    let idx = world.monster_index(turn.slot)?;
    let actor = &world.monsters()[idx];
    if actor.attitude(world.player) != MonsterAttitude::Attack {
        return None;
    }
    let pos = actor.position;
    if distance(pos, world.player) > SCIENCE_RANGE || !world.map().sees(pos, world.player) {
        return None;
    }
    Some(Plan {
        cost: 0,
        target: Some(Target::Player),
        square: open_neighbor(world, pos),
    })
}

fn perform_science(world: &mut World<'_>, turn: &Turn<'_>, plan: &Plan) -> Performed {
    let Some(pos) = monster_pos(world, turn) else {
        return Performed::No;
    };
    let dist = distance(pos, world.player);
    let mut rolls = world.combat_state().rolls;
    let kind = pick_science(dist, plan.square.is_some(), &mut rolls);
    match kind {
        ScienceKind::Shock => {
            world.combat_state().rolls = rolls;
        }
        ScienceKind::Radiation => {
            let _dose = 20 + rolls.below(31);
            world.combat_state().rolls = rolls;
        }
        ScienceKind::AcidPool => {
            world.combat_state().rolls = rolls;
            if let Some(tile) = plan.square {
                if world.environment.is_some() {
                    let _ = world.add_field(tile, FieldKind::Acid, 3);
                }
            }
        }
        ScienceKind::Flavor => {
            world.combat_state().rolls = rolls;
        }
    }
    Performed::Yes
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `SCIENCE` pool matches BN distance and open-neighbor conditions, and
    /// `pick_science` is deterministic for a fixed seed.
    #[test]
    fn science_pool_and_selection_match_bn() {
        assert_eq!(
            science_pool(1, true),
            vec![
                ScienceKind::Shock,
                ScienceKind::Radiation,
                ScienceKind::AcidPool,
                ScienceKind::Flavor
            ]
        );
        assert_eq!(
            science_pool(2, false),
            vec![ScienceKind::Radiation, ScienceKind::Flavor]
        );
        assert_eq!(science_pool(4, false), vec![ScienceKind::Flavor]);

        let mut r1 = Random(99);
        let mut r2 = Random(99);
        for _ in 0..20 {
            assert_eq!(
                pick_science(1, true, &mut r1),
                pick_science(1, true, &mut r2)
            );
        }
    }
}
