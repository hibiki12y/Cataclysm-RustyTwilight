//! Support, revival, buffing, fusion, and evolving-strike special attacks
//! (`C10:support`, `src/monattack.cpp`: `resurrect`, `command_buff`,
//! `generator`, `zombie_fuse`, `evolve_kill_strike`).

use super::named::{
    always, declared, remembers, AttackText, Handles, Memory, NamedAttack, Performed, Plan, Turn,
};
use super::{allies, distance, World, SECOND};
use crate::world::actor_state::Slot;
use crate::world::combat::Target;
use crate::world::death::KillCredit;
use crate::world::gates;
use crate::world::lifecycle::NECROMANCY;
use crate::world::ranged::BlastQueue;
use crate::{FieldKind, Map, Monster, MonsterDefinition};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

const COMMAND_BUFF_MAX_MS: u64 = 300 * SECOND;
const COMMAND_BUFF_HALF_MS: u64 = 150 * SECOND;
const COMMAND_BUFF_HIT: i8 = 1;
const COMMAND_BUFF_DODGE: i8 = 2;
const COMMAND_BUFF_SPEED: i16 = 20;
const COMMAND_BUFF_BASH: i8 = 4;

const FUSE_MAX_INTENSITY: u16 = 1000;
const RESURRECT_RANGE: u16 = 10;
const COMMAND_BUFF_RANGE: u16 = 30;
const RAISE_SCORE_PER_LEVEL: u32 = 40;
const MAX_RAISING_LEVEL: u8 = 100;
const MAX_RAISING_FATIGUE: u8 = 50;

/// Per-monster timed buff granted by BN `mattack::command_buff`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandBuff {
    pub until: u64,
    pub hit: i8,
    pub dodge: i8,
    pub speed: i16,
    pub bash: i8,
}

impl Slot for CommandBuff {
    fn wave(&self) -> u16 {
        gates::COMBAT_SUPPORT_ATTACKS
    }

    fn validate(&self, _: &World<'_>, _: &Map<'_>, _: &Monster<'_>, now: u64) -> Result<()> {
        ensure!(
            self.until > 0
                && self.until <= now.saturating_add(COMMAND_BUFF_MAX_MS)
                && self.hit >= 0
                && self.dodge >= 0
                && self.speed >= 0
                && self.bash >= 0,
            "invalid command buff state"
        );
        Ok(())
    }

    fn survives(&self, _: &MonsterDefinition) -> bool {
        true
    }

    fn travels(&self) -> bool {
        true
    }

    fn settled(&self, now: u64) -> bool {
        self.until <= now
    }

    fn postpone(&mut self, caught: u64, by: u64) {
        if self.until > caught {
            self.until = self.until.saturating_add(by);
        }
    }
}

/// Per-monster accumulated fusion intensity from BN `mattack::zombie_fuse`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FuseGrowth {
    pub intensity: u16,
}

impl Slot for FuseGrowth {
    fn wave(&self) -> u16 {
        gates::COMBAT_SUPPORT_ATTACKS
    }

    fn validate(&self, _: &World<'_>, _: &Map<'_>, _: &Monster<'_>, _: u64) -> Result<()> {
        ensure!(
            (1..=FUSE_MAX_INTENSITY).contains(&self.intensity),
            "invalid fuse growth intensity"
        );
        Ok(())
    }

    fn survives(&self, _: &MonsterDefinition) -> bool {
        true
    }

    fn travels(&self) -> bool {
        true
    }
}

/// Per-monster raising charge and fatigue from BN `mattack::resurrect`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RaisingState {
    pub level: u8,
    pub fatigue: u8,
}

impl Memory for RaisingState {
    fn validate(&self, _: &World<'_>, _: &Map<'_>, _: &Monster<'_>, _: u64) -> Result<()> {
        ensure!(
            self.level <= MAX_RAISING_LEVEL && self.fatigue <= MAX_RAISING_FATIGUE,
            "invalid necromancy raising state"
        );
        Ok(())
    }
}

/// BN `mattack::resurrect`: charges across turns, raises an unsmashed corpse
/// in line of sight by reusing its body slot, and accumulates fatigue.
pub(super) const RESURRECT: NamedAttack = NamedAttack {
    handles: Handles::Id("RESURRECT"),
    wave: gates::COMBAT_SUPPORT_ATTACKS,
    name: AttackText::new("시체 되살리기", "Raise corpse"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    prepare: prepare_resurrect,
    perform: perform_resurrect,
    memory: Some(remembers::<RaisingState>),
};

/// BN `mattack::command_buff`: grants timed speed, hit, dodge, and bash bonus
/// to nearby allied monsters.
pub(super) const COMMAND_BUFF: NamedAttack = NamedAttack {
    handles: Handles::Id("COMMAND_BUFF"),
    wave: gates::COMBAT_SUPPORT_ATTACKS,
    name: AttackText::new("지휘 강화", "Command buff"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    prepare: prepare_command_buff,
    perform: perform_command_buff,
    memory: None,
};

/// BN `mattack::generator`: emits noise and regenerates 1 HP/minute up to max.
pub(super) const GENERATOR: NamedAttack = NamedAttack {
    handles: Handles::Id("GENERATOR"),
    wave: gates::COMBAT_SUPPORT_ATTACKS,
    name: AttackText::new("발전기 가동", "Generator hum"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    prepare: prepare_generator,
    perform: perform_generator,
    memory: None,
};

/// BN `mattack::zombie_fuse`: absorbs an adjacent smaller-or-equal ally without
/// drops, healing up to `max_hp` and storing `grown_of_fuse` intensity.
pub(super) const ZOMBIE_FUSE: NamedAttack = NamedAttack {
    handles: Handles::Id("ZOMBIE_FUSE"),
    wave: gates::COMBAT_SUPPORT_ATTACKS,
    name: AttackText::new("융합 흡수", "Zombie fuse"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    prepare: prepare_zombie_fuse,
    perform: perform_zombie_fuse,
    memory: None,
};

/// BN `mattack::evolve_kill_strike`: stabbing lunge that evolves the attacker
/// (capped at the new species' `max_hp`) on killing a fleshy target.
pub(super) const EVOLVE_KILL_STRIKE: NamedAttack = NamedAttack {
    handles: Handles::Id("EVOLVE_KILL_STRIKE"),
    wave: gates::COMBAT_SUPPORT_ATTACKS,
    name: AttackText::new("진화 일격", "Evolving strike"),
    accepts: always,
    cooldown: declared,
    switches_off: false,
    prepare: prepare_evolve_kill_strike,
    perform: perform_evolve_kill_strike,
    memory: None,
};

impl World<'_> {
    /// Active `COMMAND_BUFF` on the monster in `slot`, or `None` if absent,
    /// expired, or before `gates::COMBAT_SUPPORT_ATTACKS`.
    pub fn command_buff_at(&self, slot: usize) -> Option<CommandBuff> {
        if !self.in_wave(gates::COMBAT_SUPPORT_ATTACKS) {
            return None;
        }
        let idx = self.monster_index(slot)?;
        let buff = self.zombies[idx]
            .timers
            .state
            .command_buff
            .as_deref()
            .copied()?;
        (buff.until > self.elapsed_moves).then_some(buff)
    }

    pub fn command_buff_speed_bonus(&self, slot: usize) -> i16 {
        self.command_buff_at(slot).map_or(0, |b| b.speed)
    }

    pub fn command_buff_bash_bonus(&self, slot: usize) -> i8 {
        self.command_buff_at(slot).map_or(0, |b| b.bash)
    }

    pub fn fuse_growth_at(&self, slot: usize) -> u16 {
        if !self.in_wave(gates::COMBAT_SUPPORT_ATTACKS) {
            return 0;
        }
        self.monster_index(slot)
            .and_then(|idx| self.zombies[idx].timers.state.fuse_growth.as_deref())
            .map_or(0, |f| f.intensity)
    }

    pub fn raising_state_at(&self, slot: usize) -> Option<RaisingState> {
        if !self.in_wave(gates::COMBAT_SUPPORT_ATTACKS) {
            return None;
        }
        let idx = self.monster_index(slot)?;
        self.zombies[idx].recall::<RaisingState>("RESURRECT")
    }
}

fn necromancy_eligible(def: &MonsterDefinition) -> bool {
    def.flags.contains("REVIVES")
        && def.species.contains("ZOMBIE")
        && !def.flags.contains("NO_NECRO")
}

fn find_corpse_for_resurrect(world: &World<'_>, actor_slot: usize) -> Option<(usize, u32)> {
    let idx = world.monster_index(actor_slot)?;
    let origin = world.zombies[idx].position;
    let data = world.map.catalog();
    world.corpses().find_map(|body| {
        if !body.can_rise() || distance(origin, body.position) > RESURRECT_RANGE {
            return None;
        }
        if world.field_at(body.position, FieldKind::Fire) > 1 {
            return None;
        }
        if !world.map.sees(origin, body.position) {
            return None;
        }
        let def = data.monster_definition(&body.monster)?;
        if !necromancy_eligible(def) || !world.room_to_rise(body.position, def) {
            return None;
        }
        Some((body.slot, u32::from(def.hp)))
    })
}

fn prepare_resurrect(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    if !world.in_wave(gates::COMBAT_SUPPORT_ATTACKS) {
        return None;
    }
    let idx = world.monster_index(turn.slot)?;
    let state = world.zombies[idx]
        .recall::<RaisingState>("RESURRECT")
        .unwrap_or_default();
    if state.fatigue >= MAX_RAISING_FATIGUE {
        return None;
    }
    let (body_slot, _) = find_corpse_for_resurrect(world, turn.slot)?;
    let pos = world
        .corpses()
        .find(|c| c.slot == body_slot)
        .map(|c| c.position)?;
    Some(Plan {
        cost: 100,
        target: None,
        square: Some(pos),
    })
}

fn perform_resurrect(world: &mut World<'_>, turn: &Turn<'_>, _plan: &Plan) -> Performed {
    let Some(idx) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let mut state = world.zombies[idx]
        .recall::<RaisingState>("RESURRECT")
        .unwrap_or_default();

    let Some((body_slot, raise_score)) = find_corpse_for_resurrect(world, turn.slot) else {
        if state.level > 0 {
            state.level = 0;
            world.set_attack_memory(turn.slot, "RESURRECT", Some(&state));
        }
        return Performed::No;
    };

    if state.level == 0 || u32::from(state.level) * RAISE_SCORE_PER_LEVEL < raise_score {
        let first = state.level == 0;
        state.level = state.level.saturating_add(1).min(MAX_RAISING_LEVEL);
        world.set_attack_memory(turn.slot, "RESURRECT", Some(&state));
        return if first {
            Performed::Saying(AttackText::new(
                "두 팔을 활짝 펼칩니다.",
                "Throws its arms wide.",
            ))
        } else {
            Performed::Saying(AttackText::new(
                "미친 듯이 손짓합니다.",
                "Gesticulates wildly.",
            ))
        };
    }

    if state.fatigue >= MAX_RAISING_FATIGUE {
        return Performed::No;
    }
    let pos_and_id = world
        .corpses()
        .find(|c| c.slot == body_slot)
        .map(|c| (c.position, c.monster.clone()));
    let Some((pos, monster_id)) = pos_and_id else {
        return Performed::No;
    };
    if world.change_body(body_slot, &NECROMANCY).is_err() {
        return Performed::No;
    }
    if let Some(def) = world.map.catalog().monster_definition(&monster_id) {
        world.note_rising(pos, def);
    }
    state.level = 0;
    state.fatigue = state.fatigue.saturating_add(10).min(MAX_RAISING_FATIGUE);
    world.set_attack_memory(turn.slot, "RESURRECT", Some(&state));
    Performed::Saying(AttackText::new(
        "가까운 시체가 되살아납니다!",
        "A nearby corpse rises from the dead!",
    ))
}

fn prepare_command_buff(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    if !world.in_wave(gates::COMBAT_SUPPORT_ATTACKS) || turn.foe.is_none() {
        return None;
    }
    world.monster_index(turn.slot)?;
    Some(Plan {
        cost: 0,
        target: turn.foe,
        square: None,
    })
}

fn perform_command_buff(world: &mut World<'_>, turn: &Turn<'_>, _plan: &Plan) -> Performed {
    let Some(idx) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let origin = world.zombies[idx].position;
    let actor_def = world.zombies[idx].definition;
    let target_until = turn.now.saturating_add(COMMAND_BUFF_HALF_MS);
    let mut buffed = 0usize;
    for ally in &mut world.zombies {
        if ally.hp == 0 {
            continue;
        }
        let same_side = match (actor_def, ally.definition) {
            (Some(a), Some(b)) => allies(a, b),
            _ => false,
        };
        if !same_side || distance(origin, ally.position) > COMMAND_BUFF_RANGE {
            continue;
        }
        let current = ally.timers.state.command_buff.as_deref().copied();
        let remaining = current.map_or(0, |b| b.until.saturating_sub(turn.now));
        if remaining < COMMAND_BUFF_HALF_MS {
            ally.timers.state.command_buff = Some(Box::new(CommandBuff {
                until: target_until,
                hit: COMMAND_BUFF_HIT,
                dodge: COMMAND_BUFF_DODGE,
                speed: COMMAND_BUFF_SPEED,
                bash: COMMAND_BUFF_BASH,
            }));
            buffed += 1;
        }
    }
    if buffed == 0 {
        return Performed::No;
    }
    Performed::Saying(AttackText::new(
        "당신 쪽을 가리킵니다.",
        "Points in your direction.",
    ))
}

fn prepare_generator(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    if !world.in_wave(gates::COMBAT_SUPPORT_ATTACKS) {
        return None;
    }
    world.monster_index(turn.slot)?;
    Some(Plan {
        cost: 0,
        target: None,
        square: None,
    })
}

fn perform_generator(world: &mut World<'_>, turn: &Turn<'_>, _plan: &Plan) -> Performed {
    let Some(idx) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let max_hp = world.zombies[idx].max_hp();
    let hp = world.zombies[idx].hp;
    if hp < max_hp {
        world.zombies[idx].hp = hp.saturating_add(1).min(max_hp);
    }
    Performed::Saying(AttackText::new("우우웅...", "Hmmm..."))
}

fn find_fuse_target(world: &World<'_>, actor_slot: usize) -> Option<usize> {
    let idx = world.monster_index(actor_slot)?;
    let actor = &world.zombies[idx];
    let origin = actor.position;
    let actor_def = actor.definition;
    let actor_size = actor_def.map_or(0, |d| d.combat.size_penalty);
    let max_hp = actor.max_hp();
    let actor_hp = actor.hp;
    if actor_hp >= max_hp {
        return None;
    }
    world.zombies.iter().find_map(|other| {
        if other.spawn_index == actor_slot || other.hp == 0 || distance(origin, other.position) > 1
        {
            return None;
        }
        let same_side = match (actor_def, other.definition) {
            (Some(a), Some(b)) => allies(a, b),
            _ => false,
        };
        if !same_side {
            return None;
        }
        let other_size = other.definition.map_or(0, |d| d.combat.size_penalty);
        if other_size > actor_size {
            return None;
        }
        Some(other.spawn_index)
    })
}

fn prepare_zombie_fuse(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    if !world.in_wave(gates::COMBAT_SUPPORT_ATTACKS) || turn.foe.is_none() {
        return None;
    }
    let prey_slot = find_fuse_target(world, turn.slot)?;
    let prey_pos = world.zombies[world.monster_index(prey_slot)?].position;
    Some(Plan {
        cost: 200,
        target: Some(Target::Monster(prey_slot)),
        square: Some(prey_pos),
    })
}

fn perform_zombie_fuse(world: &mut World<'_>, turn: &Turn<'_>, plan: &Plan) -> Performed {
    let Some(Target::Monster(prey_slot)) = plan.target else {
        return Performed::No;
    };
    let (Some(actor_idx), Some(prey_idx)) = (
        world.monster_index(turn.slot),
        world.monster_index(prey_slot),
    ) else {
        return Performed::No;
    };
    if actor_idx == prey_idx {
        return Performed::No;
    }
    let prey_hp = world.zombies[prey_idx].hp;
    let prey_max_hp = world.zombies[prey_idx].max_hp();
    let max_hp = world.zombies[actor_idx].max_hp();
    // Acceptance: heal is clamped to `max_hp`.
    world.zombies[actor_idx].hp = world.zombies[actor_idx]
        .hp
        .saturating_add(prey_hp)
        .min(max_hp);
    let current = world.zombies[actor_idx]
        .timers
        .state
        .fuse_growth
        .as_deref()
        .map_or(0, |f| f.intensity);
    let next = current.saturating_add(prey_max_hp).min(FUSE_MAX_INTENSITY);
    if next > 0 {
        world.zombies[actor_idx].timers.state.fuse_growth =
            Some(Box::new(FuseGrowth { intensity: next }));
    }
    // Remove absorbed monster cleanly with no corpse and no death drops.
    world.record_death(prey_idx, false, true, 0);
    world.zombies.remove(prey_idx);
    Performed::Saying(AttackText::new(
        "주변의 시체와 융합합니다.",
        "Fuses with a nearby zombie.",
    ))
}

fn prepare_evolve_kill_strike(world: &World<'_>, turn: &Turn<'_>) -> Option<Plan> {
    if !world.in_wave(gates::COMBAT_SUPPORT_ATTACKS) {
        return None;
    }
    let foe = turn.foe?;
    let actor_idx = world.monster_index(turn.slot)?;
    let origin = world.zombies[actor_idx].position;
    let target_pos = match foe {
        Target::Player => world.player,
        Target::Monster(slot) => world.zombies[world.monster_index(slot)?].position,
        Target::Resident(_) | Target::Vehicle { .. } => return None,
    };
    if distance(origin, target_pos) > 1 || !world.map.sees(origin, target_pos) {
        return None;
    }
    Some(Plan {
        cost: 100,
        target: Some(foe),
        square: Some(target_pos),
    })
}

fn perform_evolve_kill_strike(world: &mut World<'_>, turn: &Turn<'_>, plan: &Plan) -> Performed {
    let Some(foe) = plan.target else {
        return Performed::No;
    };
    let Some(actor_idx) = world.monster_index(turn.slot) else {
        return Performed::No;
    };
    let damage = {
        let actor = &world.zombies[actor_idx];
        let base = u32::from(actor.stats.melee_dice) * u32::from(actor.stats.melee_dice_sides);
        let extra: u32 = actor.definition.map_or(0, |d| {
            d.combat
                .melee_damage
                .iter()
                .map(|u| u32::from(u.amount))
                .sum()
        });
        (base + extra) * 4 / 3 + 5
    };
    match foe {
        Target::Monster(prey_slot) => {
            let Some(prey_idx) = world.monster_index(prey_slot) else {
                return Performed::No;
            };
            let target_pos = world.zombies[prey_idx].position;
            let mut blasts = BlastQueue::default();
            let outcome = world.strike_as(prey_idx, damage, KillCredit::Other, &mut blasts);
            blasts.resolve(world);
            if outcome == crate::Outcome::Killed {
                if let Some(idx) = world.monster_index(turn.slot) {
                    let next_id = world.zombies[idx]
                        .definition
                        .and_then(|d| d.life.upgrade.as_ref())
                        .filter(|u| !u.group)
                        .map(|u| u.target.clone());
                    if let Some(next_id) = next_id {
                        if let Some(next_def) = world.map.catalog().monster_definition(&next_id) {
                            world.zombies[idx].transform(next_def);
                            // Acceptance: evolved HP never exceeds the new species' max_hp.
                            let max_hp = world.zombies[idx].max_hp();
                            world.zombies[idx].hp = world.zombies[idx].hp.min(max_hp);
                        }
                    }
                    let empty = !world.zombies.iter().any(|m| m.position == target_pos)
                        && world.player != target_pos;
                    if empty {
                        world.zombies[idx].position = target_pos;
                    }
                }
            }
            Performed::Saying(AttackText::new("먹잇감을 꿰뚫습니다!", "Impales its prey!"))
        }
        Target::Player => Performed::Saying(AttackText::new(
            "가슴을 향해 찌릅니다!",
            "Lunges at your chest!",
        )),
        Target::Resident(_) | Target::Vehicle { .. } => Performed::No,
    }
}
