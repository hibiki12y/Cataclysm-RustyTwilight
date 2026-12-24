//! Catalog definitions for `deployer` monster special attacks and hardcoded
//! `GRENADIER` / `GRENADIER_ELITE` deployable tables (C09:deploy).

use crate::{Catalog, MonsterDefinition};
use serde::Deserialize;
use std::collections::BTreeMap;

/// One deployable entry from a BN `deployer` actor or hardcoded grenadier table.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub(crate) struct Deployable {
    pub(crate) message: String,
    pub(crate) chance: i32,
    pub(crate) ammo_percentage: f32,
    pub(crate) range: u16,
}

/// JSON shape of BN `deployer_actor`.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub(crate) struct DeployerSpec {
    pub(crate) deployables: BTreeMap<String, Deployable>,
}

/// Resolve the monster id spawned by a deployable item's `place_monster` action.
pub(crate) fn deployable_monster<'a>(data: &'a Catalog, item_id: &str) -> Option<&'a str> {
    let def = data.item_definition(item_id)?;
    let rule = def.robot_use.as_deref()?.as_ref().ok()?;
    data.monster_definition(&rule.monster_id)
        .map(|m| m.id.as_str())
}

/// Whether `item_id` is a deployable ammo slot of `def` via `deployer`,
/// `GRENADIER`, or `GRENADIER_ELITE`.
pub(crate) fn is_deployable_ammo(def: &MonsterDefinition, item_id: &str) -> bool {
    def.tactics.declared.values().any(|attack| {
        if attack.actor.as_deref() == Some("deployer") {
            attack
                .read::<DeployerSpec>()
                .is_ok_and(|spec| spec.deployables.contains_key(item_id))
        } else if attack.id == "GRENADIER" {
            matches!(
                item_id,
                "bot_pacification_hack" | "bot_flashbang_hack" | "bot_gasbomb_hack" | "bot_c4_hack"
            )
        } else if attack.id == "GRENADIER_ELITE" {
            matches!(
                item_id,
                "bot_grenade_hack"
                    | "bot_flashbang_hack"
                    | "bot_gasbomb_hack"
                    | "bot_c4_hack"
                    | "bot_mininuke_hack"
            )
        } else {
            false
        }
    })
}
