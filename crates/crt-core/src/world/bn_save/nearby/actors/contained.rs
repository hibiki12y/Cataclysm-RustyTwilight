//! Animal carriers store a serialized monster in an item variable. A quest
//! chicken cage keeps its last absolute square as mission evidence; general
//! carriers keep the creature inside until it is released.
use super::{Inventory, Monster, NativeMonster, Point};
use crate::{Catalog, CreatureSize, Monster as Actor, MonsterDefinition};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

// A BN occupant includes full body and equipment records. Bound the
// decoded string before parsing it in addition to the outer save limit.
const MAX_BYTES: usize = 256 * 1024;
const CAT: &str = "mon_cat";
// No local spawn exists. Never interpret the last absolute square as a
// position relative to the survivor's current map.
pub(in crate::world::bn_save) const UNPLACED: Point = Point { x: 0, y: 0 };

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::bn_save) struct ContainedCat {
    pub hp: u16,
    pub state: NativeMonster,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::bn_save) struct ContainedAnimal {
    pub hp: u16,
    pub state: NativeMonster,
}

fn nested_carrier(value: &Value) -> bool {
    match value {
        Value::Object(fields) => {
            fields.contains_key("contained_json") || fields.values().any(nested_carrier)
        }
        Value::Array(rows) => rows.iter().any(nested_carrier),
        _ => false,
    }
}

fn max_hp(def: &MonsterDefinition, training_level: u16) -> u16 {
    def.pet_training
        .as_ref()
        .map_or(def.hp, |p| p.max_hp(def.hp, training_level))
}

fn parse_raw(text: &str) -> Result<Monster> {
    ensure!(text.len() <= MAX_BYTES, "oversized BN cage contents");
    let raw: Value = serde_json::from_str(text).context("invalid BN cage contents")?;
    ensure!(
        raw.is_object()
            && raw["summon_time_limit"].is_null()
            && raw.get("mounted_player_id").map_or(true, |v| v == -1)
            && !nested_carrier(&raw),
        "unsupported BN cage contents"
    );
    let monster: Monster = serde_json::from_value(raw).context("invalid contained BN monster")?;
    ensure!(
        !monster.dead && !monster.hallucination,
        "unsupported contained BN monster"
    );
    super::super::origin(monster.pos_abs)?;
    Ok(monster)
}

impl ContainedCat {
    pub fn read(text: &str, inventory: &mut Inventory<'_>) -> Result<Self> {
        let cat = parse_raw(text)?;
        ensure!(
            cat.typeid == CAT && matches!(cat.friendly, -1 | 0),
            "unsupported contained BN monster"
        );
        let uid = cat
            .mission_id
            .filter(|&i| i > 0)
            .context("missing contained BN mission")?;
        let hp = cat.hp.try_into().context("invalid contained BN health")?;
        let mut state = inventory
            .without_carrier_path(|inv| cat.state.read(CAT, UNPLACED, cat.friendly, false, inv))?;
        state.mission = Some((uid, cat.pos_abs));
        let cat = Self { hp, state };
        ensure!(cat.valid(inventory.turn), "invalid contained BN cat state");
        cat.materialize(inventory.data, UNPLACED, None)?;
        Ok(cat)
    }

    /// Recheck the normalized representation when the original BN world
    /// is absent. A map spawn, rider or another species cannot be a cage.
    pub fn valid(&self, turn: u32) -> bool {
        let s = &self.state;
        self.hp > 0
            && s.mission
                .is_some_and(|(uid, at)| uid > 0 && super::super::origin(at).is_ok())
            && s.valid(UNPLACED, CAT, true)
            && s.evolution.is_some_and(|e| e.valid(turn))
            && !s.archived
            && s.spawn_center.is_none()
            && s.pet.is_none()
            && s.tack_index.is_none()
            && !s.docile
            && s.effects.is_some_and(|e| e.webbed == 0)
    }

    fn materialize<'a>(
        &self,
        data: &'a Catalog,
        at: Point,
        seed: Option<u64>,
    ) -> Result<Actor<'a>> {
        let def = data.monster_definition(CAT).context("missing BN cat")?;
        ensure!(
            (1..=max_hp(def, self.state.training_level)).contains(&self.hp) && def.attack_cost > 0,
            "invalid contained BN health"
        );
        let mut actor = match seed {
            Some(seed) => Actor::spawned(0, at, def, data, seed)?,
            None => Actor::from_definition(0, at, def),
        };
        actor.hp = self.hp;
        self.state.apply(&mut actor, data, false, None)?;
        ensure!(
            actor.bleeding == 0 && actor.bleed_seconds == 0,
            "unsupported bleeding BN occupant"
        );
        Ok(actor)
    }

    /// Roll the actor's ordinary drops on the caller's private stream.
    /// Applying native state last preserves no_extra_death_drops and gear.
    pub fn actor<'a>(&self, data: &'a Catalog, at: Point, seed: u64) -> Result<Actor<'a>> {
        self.materialize(data, at, Some(seed))
    }
}

impl ContainedAnimal {
    /// Read one animal held inside a general carrier (not a quest cat cage).
    pub fn read(text: &str, inventory: &mut Inventory<'_>, capacity: CreatureSize) -> Result<Self> {
        let animal = parse_raw(text)?;
        ensure!(
            animal.friendly >= -1 && animal.mission_id.map_or(true, |i| i == -1),
            "unsupported contained BN monster"
        );
        let def = inventory
            .data
            .monster_definition(&animal.typeid)
            .with_context(|| format!("unknown contained BN monster {}", animal.typeid))?;
        ensure!(
            def.creature_size() <= capacity,
            "contained BN monster too large for carrier"
        );
        let hp = animal
            .hp
            .try_into()
            .context("invalid contained BN health")?;
        let state = inventory.without_carrier_path(|inv| {
            animal
                .state
                .read(&animal.typeid, UNPLACED, animal.friendly, false, inv)
        })?;
        let animal = Self { hp, state };
        ensure!(
            animal.valid(inventory.turn, inventory.data, capacity),
            "invalid contained BN animal state"
        );
        animal.materialize(inventory.data, UNPLACED, 0, None)?;
        Ok(animal)
    }

    /// Recheck the normalized occupant after the original BN save is gone.
    pub fn valid(&self, turn: u32, data: &Catalog, capacity: CreatureSize) -> bool {
        self.valid_structure(turn)
            && data
                .monster_definition(self.state.kind())
                .is_some_and(|def| {
                    def.creature_size() <= capacity
                        && def.attack_cost > 0
                        && self.hp <= max_hp(def, self.state.training_level)
                })
    }

    /// Structural checks that do not require the catalog.
    pub fn valid_structure(&self, turn: u32) -> bool {
        let s = &self.state;
        self.hp > 0
            && s.mission.is_none()
            && s.valid(UNPLACED, s.kind(), true)
            && s.evolution.is_some_and(|e| e.valid(turn))
            && !s.archived
            && s.spawn_center.is_none()
            && s.pet.map_or(true, |p| !p.rider)
            && s.tack_index.is_none()
    }

    fn materialize<'a>(
        &self,
        data: &'a Catalog,
        at: Point,
        slot: usize,
        seed: Option<u64>,
    ) -> Result<Actor<'a>> {
        let def = data
            .monster_definition(self.state.kind())
            .with_context(|| format!("unknown contained BN monster {}", self.state.kind()))?;
        ensure!(
            (1..=max_hp(def, self.state.training_level)).contains(&self.hp) && def.attack_cost > 0,
            "invalid contained BN health"
        );
        let mut actor = match seed {
            Some(seed) => Actor::spawned(slot, at, def, data, seed)?,
            None => Actor::from_definition(slot, at, def),
        };
        actor.hp = self.hp;
        self.state.apply(&mut actor, data, false, None)?;
        Ok(actor)
    }

    /// Materialize the occupant with an allocated monster slot and private seed.
    pub fn actor<'a>(
        &self,
        data: &'a Catalog,
        at: Point,
        slot: usize,
        seed: u64,
    ) -> Result<Actor<'a>> {
        self.materialize(data, at, slot, Some(seed))
    }
}

#[cfg(test)]
mod tests;
