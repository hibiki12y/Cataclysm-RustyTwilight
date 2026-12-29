//! Combat and noise tools from BN: `tazer`, `tazer2`, `extinguisher`,
//! `pheromone`, `ehandcuffs`, `manualnoise_actor`, and `passivenoise_actor`.
//!
//! All rules follow BN C++ (`src/iuse.cpp`, `src/iuse_actor.cpp`) and are
//! gated on [`gates::COMBAT_TOOLS`]. In particular:
//! - `iuse::tazer` deals electric damage without applying a stun effect.
//! - `iuse::pheromone` sets zombie `anger` to 0 (passive), not `friendly = 1`.
//! - `iuse::ehandcuffs` stores its cuffed `(x, y)` position and remaining time
//!   in [`NativeItemState::cuffs`], omitted from saves when inactive.

use anyhow::{bail, ensure, Context, Result};

use super::uses::{UseDenial, UseReport, Used};
use super::{Item, World};
use crate::character::CuffsState;
use crate::random::Random;
use crate::world::consumption::DoseNote;
use crate::world::gates;
use crate::{
    BodyPart, Direction, FieldKind, InjuryKind, MonsterCondition, Point, UseAction, UseRule,
};

pub(in crate::world) const TAZER: &str = "TAZER";
pub(in crate::world) const TAZER2: &str = "TAZER2";
pub(in crate::world) const EXTINGUISHER: &str = "EXTINGUISHER";
pub(in crate::world) const PHEROMONE: &str = "PHEROMONE";
pub(in crate::world) const EHANDCUFFS: &str = "EHANDCUFFS";
pub(in crate::world) const MANUAL_NOISE: &str = "manualnoise";
pub(in crate::world) const PASSIVE_NOISE: &str = "passivenoise";

const TAZER2_CHARGES: u32 = 100;
const TAZER_MOVES: u32 = 100;
const EXTINGUISHER_MOVES: u32 = 200;
const PHEROMONE_MOVES: u32 = 15;
const PHEROMONE_RADIUS: i32 = 4;
const EHANDCUFFS_SHOCK_THRESHOLD: u32 = 1000;
const EHANDCUFFS_SHOCK_PENALTY: u32 = 50;
const EHANDCUFFS_SIREN_VOLUME: u8 = 70;
const EHANDCUFFS_DEAD_VOLUME: u8 = 40;
const MINUTE_SECONDS: u64 = 60;

/// Outcome of using a directional combat tool (`tazer`, `tazer2`, `extinguisher`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CombatToolOutcome {
    Shocked {
        damage: u16,
    },
    Dodged,
    Extinguished {
        reduced: u8,
        beyond: u8,
        blinded: bool,
        damaged: u16,
    },
}

/// Summary returned by [`World::use_combat_tool_at`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CombatToolReport {
    pub item: u64,
    pub before: Item,
    pub moves: u32,
    pub charges_spent: u32,
    pub target: Point,
    pub outcome: CombatToolOutcome,
}

pub(in crate::world) fn is_combat_tool(action: &str) -> bool {
    matches!(
        action,
        TAZER | TAZER2 | EXTINGUISHER | PHEROMONE | EHANDCUFFS | MANUAL_NOISE | PASSIVE_NOISE
    )
}

/// Whether the action requires picking an adjacent target square.
pub fn combat_tool_needs_square(action: &str) -> bool {
    matches!(action, TAZER | TAZER2 | EXTINGUISHER)
}

fn is_adjacent(player: Point, at: Point) -> bool {
    at != player && at.x.abs_diff(player.x).max(at.y.abs_diff(player.y)) == 1
}

fn roll_dice(rng: &mut Random, count: u32, sides: u64) -> u64 {
    (0..count).map(|_| rng.below(sides) + 1).sum()
}

fn rng_range(rng: &mut Random, lo: u32, hi: u32) -> u32 {
    if hi <= lo {
        lo
    } else {
        lo + rng.below(u64::from(hi - lo + 1)) as u32
    }
}

impl<'a> World<'a> {
    pub(in crate::world) fn combat_tools_enabled(&self) -> bool {
        self.in_wave(gates::COMBAT_TOOLS)
    }

    /// Charges required for one direct or targeted use of a combat tool.
    fn combat_tool_cost(&self, id: u64, action: &UseAction) -> Option<u32> {
        let kind = self.items.batch(id)?.1.kind;
        let def = self.item_definition(kind)?;
        Some(match action.action.as_str() {
            TAZER2 => TAZER2_CHARGES,
            PASSIVE_NOISE => 0,
            _ => def.charges_per_use,
        })
    }

    /// Why a combat tool cannot be used right now, independent of target square.
    pub(in crate::world) fn combat_tool_denial(
        &self,
        id: u64,
        action: &UseAction,
    ) -> Option<UseDenial> {
        if !self.combat_tools_enabled() {
            return None;
        }
        let cost = self.combat_tool_cost(id, action)?;
        if action.action == PHEROMONE && self.underwater() {
            return Some(UseDenial::Underwater);
        }
        if cost > 0 {
            let level = self.power(id).map_or(0, |(_, level)| level);
            if level < cost {
                return Some(UseDenial::NeedsCharges(cost));
            }
        }
        None
    }

    pub(in crate::world) fn underwater(&self) -> bool {
        self.map
            .at(self.player)
            .is_some_and(|c| c.terrain.flags.contains("DEEP_WATER"))
            && self.boarded_vehicle().is_none()
    }

    fn fire_intensity(&self, at: Point) -> u8 {
        self.fields_at(at)
            .find(|&(kind, _)| kind == FieldKind::Fire)
            .map_or(0, |(_, level)| level)
    }

    fn combat_tool_rng(&self, id: u64, tag: u64) -> Random {
        let seed = self
            .environment
            .as_ref()
            .map_or(0, |e| e.seed)
            .wrapping_add(self.elapsed_moves.rotate_left(17));
        Random(seed ^ id.rotate_left(32) ^ tag)
    }

    /// Check whether a directional combat tool can target `at`.
    pub fn combat_tool_target_ok(&self, item: u64, slot: usize, at: Point) -> bool {
        if !self.combat_tools_enabled() {
            return false;
        }
        let Some((_, action)) = self.use_action(item, slot) else {
            return false;
        };
        if !combat_tool_needs_square(&action.action) || !is_adjacent(self.player, at) {
            return false;
        }
        if self.combat_tool_denial(item, action).is_some() {
            return false;
        }
        match action.action.as_str() {
            TAZER | TAZER2 => self.zombies.iter().any(|m| m.position == at),
            EXTINGUISHER => self.map.at(at).is_some(),
            _ => false,
        }
    }

    /// Perform a directional combat tool action (`TAZER`, `TAZER2`, `EXTINGUISHER`)
    /// on an adjacent square. Refusal leaves the world unchanged.
    pub fn use_combat_tool_at(
        &mut self,
        item: u64,
        slot: usize,
        at: Point,
    ) -> Result<CombatToolReport> {
        ensure!(self.combat_tools_enabled(), "combat tools are not enabled");
        ensure!(self.hp > 0, "only the living use items");
        ensure!(
            !self.boarded_vehicle().is_some_and(|v| v.speed != 0),
            "stop the vehicle first"
        );
        let instance = self.instance(item).context("no such item")?;
        ensure!(instance.position.is_none(), "pick the item up first");
        let before = instance.kind;
        let action = self
            .uses_of(before)
            .and_then(|uses| uses.values().nth(slot))
            .context("the item has no such action")?;
        ensure!(
            combat_tool_needs_square(&action.action),
            "this tool does not target a square"
        );
        ensure!(is_adjacent(self.player, at), "target must be adjacent");
        if let Some(why) = self.combat_tool_denial(item, action) {
            bail!("the tool cannot be used now: {why:?}");
        }
        let cost = self.combat_tool_cost(item, action).unwrap_or(0);
        let action_name = action.action.as_str();
        let mut next = self.clone();
        let (outcome, moves) = match action_name {
            TAZER | TAZER2 => next.apply_tazer(item, at, cost)?,
            EXTINGUISHER => next.apply_extinguisher(item, at, cost)?,
            _ => bail!("not a directional combat tool"),
        };
        let elapsed = next.elapsed_cost(moves);
        if elapsed > 0 {
            next.work(elapsed)?;
        }
        *self = next;
        Ok(CombatToolReport {
            item,
            before,
            moves,
            charges_spent: cost,
            target: at,
            outcome,
        })
    }

    fn apply_tazer(&mut self, item: u64, at: Point, cost: u32) -> Result<(CombatToolOutcome, u32)> {
        let index = self
            .zombies
            .iter()
            .position(|m| m.position == at)
            .context("no creature there")?;
        if cost > 0 {
            let (holder, level) = self.power(item).context("no power source")?;
            ensure!(
                level >= cost && self.drain(holder, cost),
                "not enough charges"
            );
        }
        let mut rng = self.combat_tool_rng(item, 0x5441_5a45_5200_0001);
        let dex = self.survivor.as_ref().map_or(8, |s| s.dexterity) as f64;
        let melee = f64::from(self.skill("melee"));
        // BN: int numdice = 3 + ( p->dex_cur / 2.5 ) + ( p->get_skill_level( skill_melee ) * 2 );
        let numdice = (3.0 + (dex / 2.5) + (melee * 2.0)).max(1.0) as u32;
        let dodge = self.zombies[index]
            .definition
            .map_or(0, |d| u32::from(d.combat.dodge));
        let attack_roll = roll_dice(&mut rng, numdice, 10);
        let dodge_roll = roll_dice(&mut rng, dodge, 10);
        if attack_roll < dodge_roll {
            return Ok((CombatToolOutcome::Dodged, TAZER_MOVES));
        }
        // BN iuse::tazer deals DT_ELECTRIC rng(5, 25) to torso with no stun.
        let damage = rng_range(&mut rng, 5, 25) as u16;
        let _ = self.hurt_monster(index, damage);
        Ok((CombatToolOutcome::Shocked { damage }, TAZER_MOVES))
    }

    /// BN `iuse::throwable_extinguisher_act`: heat sets the thrown thing off.
    pub(in crate::world) fn quench_thrown(&mut self, id: u64, at: Point) {
        const BANG: u8 = 90;
        let ready = self.in_wave(gates::F_SITE_WORK)
            && self.fire_intensity(at) > 0
            && self
                .instance(id)
                .and_then(|it| self.item_definition(it.kind))
                .is_some_and(|def| def.use_actions.contains("THROWABLE_EXTINGUISHER_ACT"));
        if !ready {
            return;
        }
        self.dismiss_item(id);
        let _ = self.emit_sound(at, BANG);
        let mut rolls = self.combat_tool_rng(id, 0x4558_5449_4e47_0003);
        self.damp_fire(at, 2);
        for near in Direction::ALL
            .into_iter()
            .filter_map(|way| at.neighbor(way))
        {
            let open = self.map.at(near).is_some_and(|c| c.move_cost().is_some());
            if open {
                self.damp_fire(near, rng_range(&mut rolls, 0, 2) as u8);
            }
        }
    }

    fn damp_fire(&mut self, at: Point, steps: u8) {
        for _ in 0..steps.min(self.fire_intensity(at)) {
            self.reduce_fire(at);
        }
    }

    fn apply_extinguisher(
        &mut self,
        item: u64,
        at: Point,
        cost: u32,
    ) -> Result<(CombatToolOutcome, u32)> {
        if cost > 0 {
            let (holder, level) = self.power(item).context("no power source")?;
            ensure!(
                level >= cost && self.drain(holder, cost),
                "not enough charges"
            );
        }
        let mut rng = self.combat_tool_rng(item, 0x4558_5449_4e47_0002);
        let drop = rng_range(&mut rng, 2, 3) as u8;
        let mut reduced = 0u8;
        for _ in 0..drop {
            if self.fire_intensity(at) > 0 {
                self.reduce_fire(at);
                reduced += 1;
            }
        }
        let mut blinded = false;
        let mut damaged = 0u16;
        if let Some(index) = self.zombies.iter().position(|m| m.position == at) {
            let slot = self.zombies[index].spawn_index;
            // BN: z->moves -= 200; carry overflow into move_debt.
            let penalty = 200 * 100u64;
            let m = &mut self.zombies[index];
            if m.credit >= penalty {
                m.credit -= penalty;
            } else {
                m.timers.move_debt = m.timers.move_debt.saturating_add(penalty - m.credit);
                m.credit = 0;
            }
            // BN iuse::extinguisher removes onfire from creatures at dest.
            m.timers.burning_until = 0;
            let sees = self.zombies[index]
                .definition
                .is_some_and(|d| d.flags.contains("SEES"));
            let liquid = self.zombies[index].definition.is_some_and(|d| d.liquid);
            if sees
                && rng.below(2) == 0
                && self.in_wave(gates::COMBAT_CONDITIONS)
                && self.combat_enabled()
            {
                let secs = rng_range(&mut rng, 60, 120);
                blinded = self
                    .afflict_monster(slot, MonsterCondition::Blind, secs, 1)
                    .is_ok();
            }
            if liquid {
                let dmg = rng_range(&mut rng, 20, 60) as u16;
                damaged = dmg;
                self.zombies[index].timers.foam_slow =
                    self.zombies[index].timers.foam_slow.saturating_add(1);
                let _ = self.hurt_monster(index, dmg);
            }
        }
        let mut beyond = 0u8;
        let passable = self.map.at(at).is_some_and(|c| c.terrain.cost > 0);
        if passable {
            let nx = i32::from(at.x) + (i32::from(at.x) - i32::from(self.player.x));
            let ny = i32::from(at.y) + (i32::from(at.y) - i32::from(self.player.y));
            if let (Ok(x), Ok(y)) = (u16::try_from(nx), u16::try_from(ny)) {
                let next_pt = Point { x, y };
                if self.fire_intensity(next_pt) > 0 {
                    let a = rng.below(2) as i32;
                    let b = rng.below(2) as i32;
                    if a - b > 0 {
                        self.reduce_fire(next_pt);
                        beyond = 1;
                    }
                }
            }
        }
        Ok((
            CombatToolOutcome::Extinguished {
                reduced,
                beyond,
                blinded,
                damaged,
            },
            EXTINGUISHER_MOVES,
        ))
    }

    /// Direct-use dispatch for non-directional combat tools (`PHEROMONE`,
    /// `EHANDCUFFS`, `manualnoise`, `passivenoise`).
    pub(super) fn use_combat_tool(
        &self,
        id: u64,
        action: &'a UseAction,
    ) -> Option<Result<Used<'a>, UseDenial>> {
        if !self.combat_tools_enabled() || !is_combat_tool(&action.action) {
            return None;
        }
        if combat_tool_needs_square(&action.action) {
            return None;
        }
        if let Some(denial) = self.combat_tool_denial(id, action) {
            return Some(Err(denial));
        }
        let before = self.items.batch(id)?.1.kind;
        let cost = self.combat_tool_cost(id, action)?;
        let mut next = self.clone();
        let moves = match action.action.as_str() {
            PHEROMONE => next.apply_pheromone(id, cost)?,
            EHANDCUFFS => {
                // Direct use only reports whether the cuffs are still locked or discharged.
                if cost > 0 {
                    if let Some((holder, _)) = next.power(id) {
                        next.drain(holder, cost);
                    }
                }
                next.push_dose_note(if next.cuffs_state(id).is_some() {
                    DoseNote::CuffsClamped
                } else {
                    DoseNote::CuffsDischarged
                });
                0
            }
            MANUAL_NOISE => {
                let UseRule::ManualNoise(rule) = &action.rule else {
                    return None;
                };
                if cost > 0 {
                    if let Some((holder, _)) = next.power(id) {
                        next.drain(holder, cost);
                    }
                }
                if rule.noise > 0 && next.senses_enabled() {
                    let _ = next.emit_sound(next.player, rule.noise);
                }
                rule.moves
            }
            PASSIVE_NOISE => {
                let UseRule::PassiveNoise(rule) = &action.rule else {
                    return None;
                };
                if rule.noise > 0 && next.senses_enabled() {
                    let _ = next.emit_sound(next.player, rule.noise);
                }
                0
            }
            _ => return None,
        };
        Some(Ok(Used {
            world: next,
            report: UseReport {
                before,
                after: before,
                moves,
                care: None,
            },
        }))
    }

    fn apply_pheromone(&mut self, item: u64, cost: u32) -> Option<u32> {
        if cost > 0 {
            let (holder, level) = self.power(item)?;
            if level < cost || !self.drain(holder, cost) {
                return None;
            }
        }
        let mut rng = self.combat_tool_rng(item, 0x5048_4552_4f4d_0003);
        let player = self.player;
        let targets: Vec<usize> = self
            .zombies
            .iter()
            .enumerate()
            .filter(|(_, m)| {
                let dist = m
                    .position
                    .x
                    .abs_diff(player.x)
                    .max(m.position.y.abs_diff(player.y));
                let is_zombie = m.definition.is_some_and(|d| d.species.contains("ZOMBIE"));
                let hostile = !self.friend_now(m);
                u32::from(dist) <= PHEROMONE_RADIUS as u32 && is_zombie && hostile
            })
            .map(|(i, _)| i)
            .collect();
        for index in targets {
            let hp = u32::from(self.zombies[index].hp);
            // BN: if( rng( 0, 500 ) > z->get_hp() ) z->anger = 0;
            if rng_range(&mut rng, 0, 500) > hp {
                if let Some(def) = self.zombies[index].definition {
                    self.zombies[index].pacify(def);
                }
            }
        }
        Some(PHEROMONE_MOVES)
    }

    /// Put active electronic handcuffs on the survivor at their current tile.
    pub fn activate_ehandcuffs(&mut self, id: u64, remaining: u32) -> Result<()> {
        ensure!(self.combat_tools_enabled(), "combat tools are not enabled");
        let batch = self.items.batch(id).context("no such item")?.1;
        ensure!(batch.position.is_none(), "cuffs must be carried");
        let has_action = self
            .uses_of(batch.kind)
            .is_some_and(|uses| uses.values().any(|a| a.action == EHANDCUFFS));
        ensure!(has_action, "item is not electronic handcuffs");
        ensure!(remaining <= i32::MAX as u32, "remaining time out of range");
        let mut state = self.item_state(id).cloned().unwrap_or_default();
        state.cuffs = Some(CuffsState {
            x: self.player.x,
            y: self.player.y,
            remaining,
        });
        self.items.native.insert(id, state);
        Ok(())
    }

    /// The active electronic handcuffs on the wrists. BN gives them
    /// NO_UNWIELD until they open.
    pub fn cuffs_locked(&self) -> Option<u64> {
        if !self.combat_tools_enabled() {
            return None;
        }
        self.items
            .weapon
            .filter(|&id| self.cuffs_state(id).is_some())
    }

    /// An electromagnetic pulse on the survivor opens the cuffs (BN
    /// `explosion_handler::emp_blast`).
    pub(in crate::world) fn pulse_cuffs(&mut self) {
        if let Some(id) = self.cuffs_locked() {
            self.clear_cuffs(id);
            self.push_dose_note(DoseNote::CuffsPulsed);
        }
    }

    /// BN `bio_dis_shock` drains the cuffs by one to three shocks.
    pub(in crate::world) fn discharge_cuffs(&mut self, second: u64) {
        let Some(id) = self.cuffs_locked() else {
            return;
        };
        let Some(mut cuffs) = self.cuffs_state(id).cloned() else {
            return;
        };
        let mut rng = self.combat_tool_rng(id, 0x4355_4646_5300_0006 ^ second);
        let drained = rng_range(&mut rng, 1, 3) * EHANDCUFFS_SHOCK_PENALTY;
        cuffs.remaining = cuffs.remaining.saturating_sub(drained).max(1);
        self.set_cuffs(id, cuffs);
        self.push_dose_note(DoseNote::CuffsDrained);
    }

    /// Active state of electronic handcuffs on `id`, if cuffed.
    pub fn cuffs_state(&self, id: u64) -> Option<&CuffsState> {
        self.items.native.get(id)?.cuffs.as_ref()
    }

    fn clear_cuffs(&mut self, id: u64) {
        let mut state = self.item_state(id).cloned().unwrap_or_default();
        state.cuffs = None;
        match state.nonempty() {
            Some(state) => self.items.native.insert(id, state),
            None => self.items.native.remove(id),
        }
    }

    fn set_cuffs(&mut self, id: u64, cuffs: CuffsState) {
        let mut state = self.item_state(id).cloned().unwrap_or_default();
        state.cuffs = Some(cuffs);
        self.items.native.insert(id, state);
    }

    /// Tick active electronic handcuffs and running `passivenoise` tools.
    pub(in crate::world) fn tick_combat_tools(&mut self, from: u64, to: u64) {
        if !self.combat_tools_enabled() || to <= from {
            return;
        }
        let cuffed_ids: Vec<u64> = self.items.native.ids_cuffed().collect();
        for id in cuffed_ids {
            self.tick_ehandcuffs(id, from, to);
        }
        let running_ids: Vec<u64> = self.items.native.ids_running().collect();
        for id in running_ids {
            self.tick_passive_noise(id, from, to);
        }
    }

    fn tick_ehandcuffs(&mut self, id: u64, from: u64, to: u64) {
        let Some(mut cuffs) = self.cuffs_state(id).cloned() else {
            return;
        };
        let Some(batch) = self.items.batch(id).map(|(_, b)| b) else {
            return;
        };
        let max_charges = self
            .item_definition(batch.kind)
            .map_or(3000, |d| d.tool_capacity);
        let at = batch.position.unwrap_or(self.player);
        let carried = batch.position.is_none();
        let wielded = self.items.weapon == Some(id);
        let swimmable = self
            .map
            .at(at)
            .is_some_and(|c| c.terrain.flags.contains("SWIMMABLE"));
        if swimmable {
            self.clear_cuffs(id);
            self.push_dose_note(DoseNote::CuffsSwitchedOff);
            return;
        }
        let elapsed = u32::try_from(to - from).unwrap_or(u32::MAX);
        cuffs.remaining = cuffs.remaining.saturating_sub(elapsed);
        if cuffs.remaining == 0 {
            self.noise(at, EHANDCUFFS_DEAD_VOLUME, self.elapsed_moves);
            self.clear_cuffs(id);
            if wielded {
                self.push_dose_note(DoseNote::CuffsOpened);
            }
            return;
        }
        let mut rng = self.combat_tool_rng(id, 0x4355_4646_5300_0004 ^ to);
        if let Some(cost) = self
            .electroshock_cost()
            .filter(|_| carried && rng.below(5) == 0)
        {
            self.drain_bionic_power_j(cost);
            self.clear_cuffs(id);
            self.push_dose_note(DoseNote::CuffsBionic);
            return;
        }
        if to / MINUTE_SECONDS > from / MINUTE_SECONDS {
            self.noise(at, EHANDCUFFS_SIREN_VOLUME, self.elapsed_moves);
        }
        let moved = at.x != cuffs.x || at.y != cuffs.y;
        if moved
            && max_charges > EHANDCUFFS_SHOCK_THRESHOLD
            && cuffs.remaining > max_charges - EHANDCUFFS_SHOCK_THRESHOLD
        {
            if !wielded {
                self.push_dose_note(DoseNote::CuffsSpark);
            } else if self.shock_proof() {
                if rng.below(10) == 0 {
                    self.push_dose_note(DoseNote::CuffsGrounded);
                }
            } else {
                self.push_dose_note(DoseNote::CuffsShock);
                let left = rng_range(&mut rng, 0, 2) as u16;
                let right = rng_range(&mut rng, 0, 2) as u16;
                // Not injure_with, which starts the report of an action anew.
                self.receive_damage(BodyPart::ArmL, left, InjuryKind::Bash);
                self.receive_damage(BodyPart::ArmR, right, InjuryKind::Bash);
                self.add_pain(rng_range(&mut rng, 2, 5) as u16);
            }
            cuffs.remaining = cuffs
                .remaining
                .saturating_sub(EHANDCUFFS_SHOCK_PENALTY)
                .max(1);
            cuffs.x = at.x;
            cuffs.y = at.y;
        }
        self.set_cuffs(id, cuffs);
    }

    fn tick_passive_noise(&mut self, id: u64, from: u64, to: u64) {
        if !self.senses_enabled() {
            return;
        }
        let Some(kind) = self.items.batch(id).map(|(_, b)| b.kind) else {
            return;
        };
        let Some(rule) = self.uses_of(kind).and_then(|uses| {
            uses.values().find_map(|a| match &a.rule {
                UseRule::PassiveNoise(r) => Some(r.clone()),
                _ => None,
            })
        }) else {
            return;
        };
        if rule.noise == 0 {
            return;
        }
        let chance = u64::from(rule.noise_chance.max(1));
        for sec in (from + 1)..=to {
            let mut rng = self.combat_tool_rng(id, 0x4e4f_4953_4500_0005 ^ sec);
            if rng.below(chance) == 0 {
                let _ = self.emit_sound(self.player, rule.noise);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Catalog, MapSpec, Wave};
    use std::path::Path;

    fn catalog() -> Catalog {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    }

    fn yard<'a>(data: &'a Catalog, rows: &[&str], at: Point) -> World<'a> {
        let spec: MapSpec =
            serde_json::from_value(serde_json::json!({"rows": rows, "fill_ter": "t_floor"}))
                .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), at).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w
    }

    /// Tazer spends charges, hits or dodges adjacent creatures, never stuns,
    /// and refuses empty squares.
    #[test]
    fn tazer_spends_charges_and_checks_adjacent_target() {
        let data = catalog();
        let mut w = yard(&data, &[".....", ".....", "....."], Point { x: 2, y: 1 });
        let tazer_kind = data.item_kind("tazer").unwrap();
        let bat_kind = data.item_kind("light_battery_cell").unwrap();
        let tazer = w.give_starting_item(tazer_kind).unwrap();
        let bat = w.give_starting_item(bat_kind).unwrap();
        w.set_initial_charge(bat, 100).unwrap();
        let empty = Point { x: 3, y: 1 };
        let slot = w
            .uses_of(tazer_kind)
            .unwrap()
            .keys()
            .position(|k| k == TAZER)
            .unwrap();
        assert!(w.use_combat_tool_at(tazer, slot, empty).is_err());

        w.spawn_monster(empty, "mon_zombie").unwrap();
        let before_hp = w
            .monsters()
            .iter()
            .find(|m| m.position == empty)
            .unwrap()
            .hp;
        let report = w.use_combat_tool_at(tazer, slot, empty).unwrap();
        assert_eq!(report.charges_spent, 25);
        assert_eq!(report.moves, TAZER_MOVES);
        match report.outcome {
            CombatToolOutcome::Shocked { damage } => {
                assert!((5..=25).contains(&damage));
                let after = w.monsters().iter().find(|m| m.position == empty).unwrap();
                assert_eq!(after.hp, before_hp.saturating_sub(damage));
            }
            CombatToolOutcome::Dodged => {
                let after = w.monsters().iter().find(|m| m.position == empty).unwrap();
                assert_eq!(after.hp, before_hp);
            }
            CombatToolOutcome::Extinguished { .. } => panic!("unexpected outcome"),
        }
    }

    /// Extinguisher reduces adjacent fire intensity and spends charges.
    #[test]
    fn extinguisher_reduces_fire_and_spends_charges() {
        let data = catalog();
        let mut w = yard(&data, &[".....", ".....", "....."], Point { x: 1, y: 1 });
        w.enable_environment(crate::Calendar::new(0, 8, 91).unwrap(), 0)
            .unwrap();
        let target = Point { x: 2, y: 1 };
        w.light_fire(target);
        w.light_fire(target);
        w.light_fire(target);
        let before_fire = w.fire_intensity(target);
        assert!(before_fire > 0);
        let kind = data.item_kind("extinguisher").unwrap();
        let ext = w.give_starting_item(kind).unwrap();
        let before_charges = w.power(ext).unwrap().1;
        let slot = w
            .uses_of(kind)
            .unwrap()
            .keys()
            .position(|k| k == EXTINGUISHER)
            .unwrap();
        let report = w.use_combat_tool_at(ext, slot, target).unwrap();
        assert_eq!(report.charges_spent, 1);
        assert_eq!(report.moves, EXTINGUISHER_MOVES);
        assert!(w.fire_intensity(target) < before_fire);
        assert_eq!(w.power(ext).unwrap().1, before_charges - 1);
    }

    /// What: a thrown extinguisher goes off in a fire and puts it down by two
    /// steps, and stays whole on a square without fire. Why: BN
    /// `throwable_extinguisher_act`. How: throw one on each kind of square.
    #[test]
    fn a_thrown_extinguisher_goes_off_in_a_fire() {
        let data = catalog();
        let mut w = yard(&data, &[".....", ".....", "....."], Point { x: 1, y: 1 });
        w.enable_environment(crate::Calendar::new(0, 8, 91).unwrap(), 0)
            .unwrap();
        let (fire, dry) = (Point { x: 3, y: 1 }, Point { x: 1, y: 2 });
        for _ in 0..3 {
            w.light_fire(fire);
        }
        let before = w.fire_intensity(fire);
        let mut left = |at| {
            let id = w.place_single_by_id(at, "throw_extinguisher").unwrap();
            w.quench_thrown(id, at);
            (w.instance(id).is_some(), w.fire_intensity(at))
        };
        assert_eq!(left(dry), (true, 0));
        assert_eq!(left(fire), (false, before.saturating_sub(2)));
    }

    /// Pheromone spends charges and calms zombies in radius without making them friendly.
    #[test]
    fn pheromone_spends_charges_and_keeps_zombies_non_friendly() {
        let data = catalog();
        let mut w = yard(&data, &[".....", ".....", "....."], Point { x: 2, y: 1 });
        w.spawn_monster(Point { x: 3, y: 1 }, "mon_zombie").unwrap();
        let kind = data.item_kind("pheromone").unwrap();
        let id = w.give_starting_item(kind).unwrap();
        let before_charges = w.power(id).unwrap().1;
        let slot = w
            .uses_of(kind)
            .unwrap()
            .keys()
            .position(|k| k == PHEROMONE)
            .unwrap();
        let report = w.use_item(id, slot).unwrap();
        assert_eq!(report.moves, PHEROMONE_MOVES);
        assert_eq!(w.power(id).unwrap().1, before_charges - 1);
        assert!(w.monsters().iter().all(|m| !w.friend_now(m)));
    }

    /// Manual noise tools spend moves and emit sound heard at the player tile.
    #[test]
    fn manual_noise_emits_sound() {
        let data = catalog();
        let mut w = yard(&data, &[".....", ".....", "....."], Point { x: 2, y: 1 });
        w.enable_senses(crate::Calendar::new(0, 8, 91).unwrap())
            .unwrap();
        let kind = data.item_kind("airhorn").unwrap();
        let id = w.give_starting_item(kind).unwrap();
        let slot = w
            .uses_of(kind)
            .unwrap()
            .keys()
            .position(|k| k == MANUAL_NOISE)
            .unwrap();
        let report = w.use_item(id, slot).unwrap();
        assert_eq!(report.moves, 100);
        assert!(w.sound_at(w.player()) > 0);
    }

    /// Electronic handcuffs serialize `cuffs` only when active and clear on expiration.
    #[test]
    fn ehandcuffs_state_omits_when_empty_and_clears_on_expiry() {
        let data = catalog();
        let mut w = yard(&data, &[".....", ".....", "....."], Point { x: 2, y: 1 });
        let kind = data.item_kind("e_handcuffs").unwrap();
        let id = w.give_starting_item(kind).unwrap();
        assert!(w.cuffs_state(id).is_none());
        let empty_json =
            serde_json::to_value(crate::character::NativeItemState::default()).unwrap();
        assert!(empty_json.get("cuffs").is_none());

        w.activate_ehandcuffs(id, 10).unwrap();
        let state = w.cuffs_state(id).unwrap().clone();
        assert_eq!((state.x, state.y, state.remaining), (2, 1, 10));
        let active_state = crate::character::NativeItemState {
            cuffs: Some(state),
            ..Default::default()
        };
        let encoded = serde_json::to_value(&active_state).unwrap();
        assert!(encoded.get("cuffs").is_some());
        let decoded: crate::character::NativeItemState = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, active_state);

        w.work(200).unwrap();
        assert_eq!(w.cuffs_state(id).unwrap().remaining, 8);
        w.work(800).unwrap();
        assert!(w.cuffs_state(id).is_none());
    }

    /// Spraying an extinguisher West or North must never underflow coordinates,
    /// including from edge tiles (x == 0 or y == 0).
    #[test]
    fn extinguisher_west_and_north_do_not_underflow() {
        let data = catalog();
        let mut w = yard(&data, &["...", "...", "..."], Point { x: 1, y: 1 });
        w.enable_environment(crate::Calendar::new(0, 8, 91).unwrap(), 0)
            .unwrap();
        let kind = data.item_kind("extinguisher").unwrap();
        let ext = w.give_starting_item(kind).unwrap();
        let slot = w
            .uses_of(kind)
            .unwrap()
            .keys()
            .position(|k| k == EXTINGUISHER)
            .unwrap();
        for target in [Point { x: 0, y: 1 }, Point { x: 1, y: 0 }] {
            w.light_fire(target);
            let report = w.use_combat_tool_at(ext, slot, target).unwrap();
            assert_eq!(report.target, target);
            assert_eq!(w.fire_intensity(target), 0);
        }
    }

    /// Snapshot validation rejects `NativeItemState::cuffs` on earlier waves.
    #[test]
    fn cuffs_state_is_rejected_on_earlier_waves() {
        let data = catalog();
        let mut w = yard(&data, &["..."], Point { x: 1, y: 0 });
        let kind = data.item_kind("e_handcuffs").unwrap();
        let id = w.give_starting_item(kind).unwrap();
        w.activate_ehandcuffs(id, 10).unwrap();
        let mut snap = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        snap["wave"] = serde_json::json!(1);
        let decoded: crate::WorldSnapshot = serde_json::from_value(snap).unwrap();
        let spec: MapSpec =
            serde_json::from_value(serde_json::json!({"rows": ["..."], "fill_ter": "t_floor"}))
                .unwrap();
        let mut copy = World::new(spec.build(&data).unwrap(), Point { x: 1, y: 0 }).unwrap();
        assert!(copy
            .restore_snapshot(&decoded, |_| anyhow::bail!("no zone"))
            .is_err());
    }

    /// Extinguisher halves the base speed of liquid monsters when it hits them.
    #[test]
    fn extinguisher_halves_liquid_monster_speed() {
        let data = catalog();
        let mut w = yard(&data, &["...", "...", "..."], Point { x: 1, y: 1 });
        w.enable_environment(crate::Calendar::new(0, 8, 91).unwrap(), 0)
            .unwrap();
        let target = Point { x: 2, y: 1 };
        w.spawn_monster(target, "mon_blob").unwrap();
        let before_speed = w.zombies[0].stats.speed;
        let kind = data.item_kind("extinguisher").unwrap();
        let ext = w.give_starting_item(kind).unwrap();
        let slot = w
            .uses_of(kind)
            .unwrap()
            .keys()
            .position(|k| k == EXTINGUISHER)
            .unwrap();
        let mut copy = w.clone();
        let report = w.use_combat_tool_at(ext, slot, target).unwrap();
        if let CombatToolOutcome::Extinguished { damaged, .. } = report.outcome {
            assert!((20..=60).contains(&damaged));
        } else {
            panic!("expected Extinguished outcome");
        }
        if let Some(m) = w.zombies.iter().find(|m| m.position == target) {
            assert_eq!(m.timers.foam_slow, 1);
            assert_eq!(m.spell_speed(&data), (before_speed / 2).max(1));
        }
        let snap = w.snapshot().unwrap();
        copy.restore_snapshot(&snap, |_| anyhow::bail!("no zone"))
            .unwrap();
    }
}
