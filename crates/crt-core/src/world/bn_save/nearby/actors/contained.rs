//! Chicken cages store a serialized monster in an item variable. Its last
//! absolute square is mission evidence and need not be on any loaded map.
use super::{Inventory, Monster, NativeMonster, Point};
use crate::{Catalog, Monster as Actor};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

// A BN occupant includes full body and equipment records. Bound the
// decoded string before parsing it in addition to the outer save limit.
const MAX_BYTES: usize = 256 * 1024;
const CAT: &str = "mon_cat";
// No local spawn exists. Never interpret the last absolute square as a
// position relative to the survivor's current map.
const UNPLACED: Point = Point { x: 0, y: 0 };

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::bn_save) struct ContainedCat {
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

impl ContainedCat {
    pub fn read(text: &str, inventory: &mut Inventory<'_>) -> Result<Self> {
        ensure!(text.len() <= MAX_BYTES, "oversized BN cage contents");
        let raw: Value = serde_json::from_str(text).context("invalid BN cage contents")?;
        ensure!(
            raw.is_object()
                && raw["summon_time_limit"].is_null()
                && raw.get("mounted_player_id").map_or(true, |v| v == -1)
                && !nested_carrier(&raw),
            "unsupported BN cage contents"
        );
        let cat: Monster = serde_json::from_value(raw).context("invalid contained BN monster")?;
        ensure!(
            cat.typeid == CAT && !cat.dead && !cat.hallucination && matches!(cat.friendly, -1 | 0),
            "unsupported contained BN monster"
        );
        let uid = cat
            .mission_id
            .filter(|&i| i > 0)
            .context("missing contained BN mission")?;
        super::super::origin(cat.pos_abs)?;
        let hp = cat.hp.try_into().context("invalid contained BN health")?;
        let mut state = cat
            .state
            .read(CAT, UNPLACED, cat.friendly, false, inventory)?;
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
            (1..=def
                .pet_training
                .as_ref()
                .map_or(def.hp, |p| p.max_hp(def.hp, self.state.training_level)))
                .contains(&self.hp)
                && def.attack_cost > 0,
            "invalid contained BN health"
        );
        let mut actor = Actor::revived(0, at, def);
        actor.hp = self.hp;
        if let Some(seed) = seed {
            actor.loot = data.monster_loot(CAT, seed)?;
            actor.held = data.held_loot(def, seed)?;
        }
        self.state.apply(&mut actor, data)?;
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

#[cfg(test)]
mod tests;
