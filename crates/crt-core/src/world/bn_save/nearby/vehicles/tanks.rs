//! A BN fluid tank owns one charge-counted liquid. Only the actual tank
//! switch can refrigerate it, even if a cargo freezer shares its mount.
use super::super::BnSave;
use super::{children, Inventory, Parked, World};
use crate::{
    vehicles::TankLiquid,
    world::{items::serving_poison, Marks},
};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::Value;

pub(super) fn read(row: &Value, inv: &Inventory<'_>) -> Result<Option<TankLiquid>> {
    let id = row["typeid"].as_str().context("missing BN tank liquid")?;
    let item = inv
        .data
        .item_definition(id)
        .context("unknown BN tank liquid")?;
    ensure!(
        item.liquid && item.count_by_charges && children(row)?.is_empty(),
        "invalid BN tank liquid"
    );
    let tags = row
        .get("item_tags")
        .map(Vec::<String>::deserialize)
        .transpose()?
        .unwrap_or_default();
    ensure!(
        !tags
            .iter()
            .any(|s| matches!(s.as_str(), "NO_INGEST" | "INEDIBLE")),
        "unsupported BN tank contamination"
    );
    let marks = Marks::of_tags(&tags);
    let poison = row
        .get("poison")
        .map(u32::deserialize)
        .transpose()?
        .map_or(0, |n| serving_poison(n.min(u8::MAX.into()) as i32));
    let check = row
        .get("last_rot_check")
        .map(u32::deserialize)
        .transpose()?;
    let food = inv.data.item_kind(id).and_then(|k| inv.data.food_stats(k));
    let perishable = food.is_some_and(|f| f.spoils_seconds > 0);
    // BN `item::calc_rot` can give food of the first days a negative rot.
    // A tank has no freshness bonus in CRT, so such a liquid is just fresh.
    let age = match row.get("rot") {
        Some(rot) if perishable && rot.as_i64().is_some_and(|n| n < 0) => {
            i32::deserialize(rot)?;
            Some(0)
        }
        rot => rot.map(u32::deserialize).transpose()?,
    };
    // Non-food fuel keeps BN's turn-zero default. The writer emits it
    // when the cataclysm started later, even though the fuel never ages.
    let inert = food.is_none() && age.unwrap_or(0) == 0 && check.unwrap_or(0) == 0;
    if poison == 0 && marks.is_none() && (inert || age.is_none() && check.is_none() && !perishable)
    {
        return Ok(None);
    }
    let now = u64::from(inv.turn);
    let default_check = u64::try_from(inv.cataclysm.clamp(0, i64::from(inv.turn))).unwrap_or(0);
    let liquid = TankLiquid {
        poison,
        marks,
        rot_seconds: u64::from(age.unwrap_or(0)),
        last_rot_check: check.map_or(default_check, u64::from),
    };
    ensure!(
        liquid.valid_source(inv.data, id, now, true),
        "invalid BN tank poison or food clock"
    );
    Ok(Some(liquid))
}

impl Parked {
    /// `taint` tells whether the import has the rules of `b-tainted-food`.
    pub(in crate::world::bn_save::nearby) fn validate_tanks(
        &self,
        turn: u32,
        taint: bool,
    ) -> Result<()> {
        ensure!(
            self.tank_cooling.windows(2).all(|pair| pair[0] < pair[1])
                && self
                    .tank_cooling
                    .iter()
                    .all(|i| self.parts.get(*i).is_some_and(|p| p.hp > 0)
                        && !self.cooling_parts.contains(i))
                && self
                    .parts
                    .iter()
                    .all(|p| p.liquid.map_or(true, |liquid| p.charges > 0
                        && p.hp > 0
                        && p.fuel.as_deref().is_some_and(|name| liquid.valid(
                            name,
                            u64::from(turn),
                            taint
                        )))),
            "invalid original vehicle tank"
        );
        Ok(())
    }

    pub(super) fn validate_tank_switches(&self, world: &World<'_>) -> Result<()> {
        if self.tank_cooling.is_empty() && self.cooling_parts.is_empty() {
            return Ok(());
        }
        let data = world.map.catalog().vehicle_catalog()?;
        ensure!(
            (self.tank_cooling.is_empty() || world.tank_liquids_enabled())
                && self.tank_cooling.iter().all(|&index| self
                    .parts
                    .get(index)
                    .and_then(|p| data.parts().get(&p.part))
                    .is_some_and(|d| d.flags.contains("FLUIDTANK") && d.cooler().is_some()))
                && self.cooling_parts.iter().all(|&index| self
                    .parts
                    .get(index)
                    .and_then(|p| data.parts().get(&p.part))
                    .is_some_and(|d| !d.flags.contains("FLUIDTANK"))),
            "invalid BN tank cooling switch"
        );
        Ok(())
    }

    pub(super) fn enabled_coolers(&self) -> impl Iterator<Item = usize> + '_ {
        self.cooling_parts.iter().chain(&self.tank_cooling).copied()
    }
}

impl BnSave {
    pub fn has_tank_liquids(&self) -> bool {
        self.native_areas().any(|a| {
            a.fleet
                .iter()
                .flat_map(Parked::all_decks)
                .any(|v| !v.tank_cooling.is_empty() || v.parts.iter().any(|p| p.liquid.is_some()))
        })
    }
}
