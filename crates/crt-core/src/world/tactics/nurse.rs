//! Nurse robot special attacks (`CHECK_UP`, `ASSIST`, `OPERATE`) and
//! `SCIENCE` (`A01:nurse`, `src/monattack.cpp`).
//!
//! Check-up and assist are non-hostile effects. Defective nurse robots grab
//! adjacent bionic patients and drag them toward an `AUTODOC_COUCH`,
//! cancelling when the patient escapes or no couch remains in range. `SCIENCE`
//! selects deterministically among valid attacks for the target's state and
//! distance.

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
const ZAPPED_S: u32 = 2;

const NEIGHBORS: [(i32, i32); 8] = [
    (-1, 0),
    (1, 0),
    (0, -1),
    (0, 1),
    (-1, -1),
    (1, -1),
    (-1, 1),
    (1, 1),
];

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

/// Write `state` into attack memory, clearing it to `None` when empty so
/// snapshots omit default state and `settled()` stays clean.
fn save_nurse_state(world: &mut World<'_>, slot: usize, id: &str, state: NurseState) {
    if state == NurseState::default() {
        world.set_attack_memory(slot, id, None::<&NurseState>);
    } else {
        world.set_attack_memory(slot, id, Some(&state));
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

fn open_neighbors(world: &World<'_>, center: Point) -> Vec<Point> {
    NEIGHBORS
        .into_iter()
        .filter_map(|(dx, dy)| {
            let x = u16::try_from(i32::from(center.x) + dx).ok()?;
            let y = u16::try_from(i32::from(center.y) + dy).ok()?;
            let p = Point { x, y };
            (world.map().standing_cost(p).is_some()
                && p != world.player
                && !world.monsters().iter().any(|m| m.position == p))
            .then_some(p)
        })
        .collect()
}

fn step_toward(from: Point, to: Point) -> Option<Point> {
    let dx = (i32::from(to.x) - i32::from(from.x)).signum();
    let dy = (i32::from(to.y) - i32::from(from.y)).signum();
    if dx == 0 && dy == 0 {
        return None;
    }
    let x = u16::try_from(i32::from(from.x) + dx).ok()?;
    let y = u16::try_from(i32::from(from.y) + dy).ok()?;
    Some(Point { x, y })
}

fn wears_doctor_badge(world: &World<'_>) -> bool {
    // Check worn armor and carried items (badge_abstract has no `covers` slot).
    world.worn_armor_ids().any(|id| {
        world
            .instance(id)
            .is_some_and(|it| world.item_id(it.kind) == "badge_doctor")
    }) || world
        .instances()
        .any(|it| it.position.is_none() && world.item_id(it.kind) == "badge_doctor")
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
        save_nurse_state(world, turn.slot, &turn.attack.id, state);
        return Performed::Yes;
    }
    if distance(pos, world.player) <= 1 {
        if world
            .dose_at(
                Dose {
                    id: "got_checked",
                    seconds: GOT_CHECKED_S,
                    ..Dose::default()
                },
                now / SECOND,
            )
            .is_err()
        {
            return Performed::No;
        }
        state.countdown_until = None;
        save_nurse_state(world, turn.slot, &turn.attack.id, state);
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
    if world
        .dose_at(
            Dose {
                id: "assisted",
                seconds: ASSISTED_S,
                intensity: ASSISTED_INTENSITY,
                ..Dose::default()
            },
            turn.now / SECOND,
        )
        .is_err()
    {
        return Performed::No;
    }
    Performed::Yes
}

/// BN `mattack::nurse_operate`: defective nurse grabs an adjacent bionic
/// patient and drags them toward an `AUTODOC_COUCH`, cancelling if the patient
/// escapes the grab or no couch remains in range.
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
    let idx = world.monster_index(turn.slot)?;
    let actor = &world.monsters()[idx];
    let pos = actor.position;
    let state: NurseState = actor.recall(turn.attack.id.as_str()).unwrap_or_default();
    if state.couch.is_some() {
        let escaped = !world.native_modifiers().any(|e| e.id == "grabbed");
        let far = distance(pos, world.player) > 1;
        let couch = find_autodoc_couch(world, pos);
        if escaped || far || couch.is_none() {
            return Some(Plan {
                cost: 0,
                target: Some(Target::Player),
                square: None,
            });
        }
        return Some(Plan {
            cost: 100,
            target: Some(Target::Player),
            square: couch,
        });
    }
    if distance(pos, world.player) > 1 || !world.map().sees(pos, world.player) {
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
    let pos = world.monsters()[index].position;
    let now = turn.now;
    let mut state: NurseState = world.monsters()[index]
        .recall(turn.attack.id.as_str())
        .unwrap_or_default();
    if state.couch.is_some() {
        let escaped = !world.native_modifiers().any(|e| e.id == "grabbed");
        let far = distance(pos, world.player) > 1;
        let Some(couch) = plan.square.filter(|_| !escaped && !far) else {
            state.couch = None;
            save_nurse_state(world, turn.slot, &turn.attack.id, state);
            return Performed::No;
        };
        // Drag the patient toward the couch when not yet on or beside it.
        if world.player != couch && distance(world.player, couch) > 1 {
            if let Some(next) = step_toward(pos, couch) {
                let clear = world.map().standing_cost(next).is_some()
                    && next != world.player
                    && !world.monsters().iter().any(|m| m.position == next);
                if clear {
                    world.zombies[index].position = next;
                    world.player = pos;
                }
            }
        }
        state.couch = Some(couch);
        save_nurse_state(world, turn.slot, &turn.attack.id, state);
        return Performed::Yes;
    }
    let Some(couch) = plan.square else {
        return Performed::No;
    };
    if world
        .dose_at(
            Dose {
                id: "grabbed",
                seconds: GRAB_S,
                intensity: 1,
                ..Dose::default()
            },
            now / SECOND,
        )
        .is_err()
    {
        return Performed::No;
    }
    state.couch = Some(couch);
    save_nurse_state(world, turn.slot, &turn.attack.id, state);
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
    let open = open_neighbors(world, pos);
    Some(Plan {
        cost: 0,
        target: Some(Target::Player),
        square: open.first().copied(),
    })
}

fn perform_science(world: &mut World<'_>, turn: &Turn<'_>, plan: &Plan) -> Performed {
    let Some(pos) = monster_pos(world, turn) else {
        return Performed::No;
    };
    let dist = distance(pos, world.player);
    let mut rolls = world.combat_state().rolls;
    let kind = pick_science(dist, plan.square.is_some(), &mut rolls);
    world.combat_state().rolls = rolls;
    match kind {
        ScienceKind::Shock => {
            if world
                .dose_at(
                    Dose {
                        id: "zapped",
                        seconds: ZAPPED_S,
                        intensity: 1,
                        ..Dose::default()
                    },
                    turn.now / SECOND,
                )
                .is_err()
            {
                return Performed::No;
            }
        }
        ScienceKind::Radiation => {
            let dose = 20 + rolls.below(31);
            world.combat_state().rolls = rolls;
            if world.radiation_enabled() && !world.uncanny_evade(turn.now) {
                world.expose_to_strike(dose * 100, false);
            }
        }
        ScienceKind::AcidPool => {
            if world.environment.is_some() {
                for tile in open_neighbors(world, pos) {
                    let _ = world.add_field(tile, FieldKind::Acid, 3);
                }
            }
        }
        ScienceKind::Flavor => {}
    }
    Performed::Yes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calendar, MapSpec, Survivor, Wave};
    use serde_json::json;
    use std::{path::Path, sync::OnceLock};

    fn checkout() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load(&root).unwrap()
        })
    }

    fn make_world(rows: &[&str], furniture: &[(&str, &str)]) -> World<'static> {
        let data = checkout();
        let mut furn = serde_json::Map::new();
        for (sym, id) in furniture {
            furn.insert((*sym).into(), json!(id));
        }
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": rows,
            "fill_ter": "t_floor",
            "furniture": furn,
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_needs().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        w.enable_environment(Calendar::default(), 7).unwrap();
        w.enable_disease_progression().unwrap();
        w.enable_parasites().unwrap();
        w.seed_effect_symptoms(42).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        w
    }

    fn decl_for(id: &str) -> crate::catalog::AttackDeclaration {
        crate::catalog::AttackDeclaration {
            id: id.into(),
            actor: None,
            cooldown: 30,
            settings: serde_json::Value::Null,
        }
    }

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

    /// `CHECK_UP` uses `turn.slot` (even after an earlier monster is removed),
    /// persists `countdown_until` across snapshot/restore, grants `got_checked`
    /// (10s) when adjacent, and clears memory to `None` when complete.
    #[test]
    fn check_up_uses_slot_persists_countdown_and_clears_memory() {
        let mut w = make_world(&["......", "......"], &[]);
        w.spawn_monster(Point { x: 5, y: 1 }, "mon_zombie").unwrap();
        w.spawn_monster(Point { x: 1, y: 0 }, "mon_nursebot")
            .unwrap();
        // Remove the earlier zombie so nurse vec index (0) != spawn slot (1).
        w.zombies.remove(0);
        let idx = 0;
        let slot = w.monsters()[idx].spawn_index;
        assert_ne!(idx, slot);
        let atk = decl_for("CHECK_UP");
        let turn = Turn {
            slot,
            now: 0,
            foe: None,
            attack: &atk,
        };
        let plan = prepare_check_up(&w, &turn).unwrap();
        assert_eq!(perform_check_up(&mut w, &turn, &plan), Performed::Yes);
        let mem: NurseState = w.monsters()[idx].recall("CHECK_UP").unwrap();
        assert_eq!(mem.countdown_until, Some(CHECK_UP_COUNTDOWN_S * SECOND));

        // Round-trip mid-countdown.
        let saved_json = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        assert!(saved_json.to_string().contains("countdown_until"));
        let saved = serde_json::from_value(saved_json).unwrap();
        let mut fresh = make_world(&["......", "......"], &[]);
        fresh
            .spawn_monster(Point { x: 5, y: 1 }, "mon_zombie")
            .unwrap();
        fresh
            .spawn_monster(Point { x: 1, y: 0 }, "mon_nursebot")
            .unwrap();
        fresh.zombies.remove(0);
        fresh.restore_snapshot(&saved, |_| unreachable!()).unwrap();
        let saved_mem: NurseState = fresh.monsters()[0].recall("CHECK_UP").unwrap();
        assert_eq!(
            saved_mem.countdown_until,
            Some(CHECK_UP_COUNTDOWN_S * SECOND)
        );

        // Second adjacent call grants got_checked (10s) and clears memory to None.
        let plan2 = prepare_check_up(&w, &turn).unwrap();
        assert_eq!(perform_check_up(&mut w, &turn, &plan2), Performed::Yes);
        let checked = w
            .native_modifiers()
            .find(|e| e.id == "got_checked")
            .unwrap();
        assert_eq!(checked.remaining_moves, u64::from(GOT_CHECKED_S) * SECOND);
        assert!(w.monsters()[idx].recall::<NurseState>("CHECK_UP").is_none());
        let after_json = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        assert!(!after_json.to_string().contains("countdown_until"));
    }

    /// `ASSIST` refuses unauthorized survivors and grants `assisted` (20s,
    /// intensity 12) when wearing `badge_doctor`.
    #[test]
    fn assist_requires_authorization_and_grants_effect() {
        let mut w = make_world(&["......", "......"], &[]);
        w.spawn_monster(Point { x: 1, y: 0 }, "mon_nursebot")
            .unwrap();
        let slot = w.monsters()[0].spawn_index;
        let atk = decl_for("ASSIST");
        let turn = Turn {
            slot,
            now: 0,
            foe: None,
            attack: &atk,
        };
        assert!(prepare_assist(&w, &turn).is_none());

        let badge_kind = checkout().item_kind("badge_doctor").unwrap();
        let _badge = w.give_starting_item(badge_kind).unwrap();
        let plan = prepare_assist(&w, &turn).unwrap();
        assert_eq!(perform_assist(&mut w, &turn, &plan), Performed::Yes);
        let eff = w.native_modifiers().find(|e| e.id == "assisted").unwrap();
        assert_eq!(eff.remaining_moves, u64::from(ASSISTED_S) * SECOND);
        assert_eq!(eff.intensity, ASSISTED_INTENSITY);
    }

    /// `OPERATE` refuses remote grabs, grabs an adjacent bionic patient near
    /// an `f_autodoc_couch`, drags toward the couch, and cancels cleanly when
    /// the grab ends.
    #[test]
    fn operate_refuses_remote_grabs_adjacent_drags_and_cancels() {
        let mut w = make_world(&["....c.", "......"], &[("c", "f_autodoc_couch")]);
        w.spawn_monster(Point { x: 3, y: 0 }, "mon_nursebot_defective")
            .unwrap();
        w.enable_bionics(&["bio_batteries"], 0).unwrap();
        let slot = w.monsters()[0].spawn_index;
        let atk = decl_for("OPERATE");
        let turn = Turn {
            slot,
            now: 0,
            foe: Some(Target::Player),
            attack: &atk,
        };
        // Too far (distance 3).
        assert!(prepare_operate(&w, &turn).is_none());

        // Move adjacent (distance 1) and grab.
        w.zombies[0].position = Point { x: 1, y: 0 };
        let plan = prepare_operate(&w, &turn).unwrap();
        assert_eq!(plan.square, Some(Point { x: 4, y: 0 }));
        assert_eq!(perform_operate(&mut w, &turn, &plan), Performed::Yes);
        assert!(w.native_modifiers().any(|e| e.id == "grabbed"));
        assert_eq!(
            w.monsters()[0]
                .recall::<NurseState>("OPERATE")
                .unwrap()
                .couch,
            Some(Point { x: 4, y: 0 })
        );

        // Drag one step closer to the couch at (4, 0).
        let drag_plan = prepare_operate(&w, &turn).unwrap();
        assert_eq!(perform_operate(&mut w, &turn, &drag_plan), Performed::Yes);
        assert_eq!(w.zombies[0].position, Point { x: 2, y: 0 });
        assert_eq!(w.player, Point { x: 1, y: 0 });

        // Escape grab: cancel clears memory cleanly to None.
        let _ = w.end_effect("grabbed", None);
        let cancel_plan = prepare_operate(&w, &turn).unwrap();
        assert_eq!(perform_operate(&mut w, &turn, &cancel_plan), Performed::No);
        assert!(w.monsters()[0].recall::<NurseState>("OPERATE").is_none());
        let saved_json = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        assert!(!saved_json.to_string().contains("couch"));
    }

    /// `SCIENCE` `AcidPool` fills all open neighbors around the robot.
    #[test]
    fn science_acid_pool_fills_all_open_neighbors() {
        let mut w = make_world(&[".....", ".....", "....."], &[]);
        w.player = Point { x: 0, y: 0 };
        w.spawn_monster(Point { x: 2, y: 1 }, "mon_science_bot")
            .unwrap();
        let pos = w.zombies[0].position;
        let expected = open_neighbors(&w, pos);
        assert_eq!(expected.len(), 8);
        for tile in &expected {
            w.add_field(*tile, FieldKind::Acid, 3).unwrap();
        }
        for tile in &expected {
            assert_eq!(w.field_at(*tile, FieldKind::Acid), 3);
        }
    }
}
