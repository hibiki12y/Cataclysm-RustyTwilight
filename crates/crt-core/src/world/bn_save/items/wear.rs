//! Damage, and what tailoring or the wearer changed on one garment.
use super::{Inventory, Row, Vars};
use crate::{
    character::{RobotItemState, StartingItem},
    crafting::{Alterations, GarmentSize},
    gates, Catalog, Side, Wave,
};
use anyhow::{ensure, Context, Result};
use serde_json::Value;

/// Whether an import keeps the thousandths of damage. A new import always
/// plays the current wave.
pub(super) fn exact() -> bool {
    Wave::CURRENT.reaches(gates::B_EXACT_WEAR)
}

/// Whether an import has the rules of `items-gun-upkeep-repair`. A new
/// import always plays the current wave.
pub(super) fn upkeep() -> bool {
    Wave::CURRENT.reaches(gates::ITEMS_GUN_UPKEEP_REPAIR)
}

impl Row<'_> {
    /// BN thousandths. Negative damage is a reinforcement.
    fn damage(&self) -> Result<i32> {
        // Older saves have `damage` in whole steps, which wins over `damaged`.
        // Only guns and their mods read it so; other items keep the old rule.
        let gun = upkeep() && matches!(self.def.kind.as_str(), "GUN" | "GUNMOD");
        if let Some(steps) = self.raw.get("damage").filter(|_| gun) {
            let steps: f64 =
                serde_json::from_value(steps.clone()).context("invalid BN item damage")?;
            let most = self.def.gun_durability.map_or(4, |d| d.max_damage);
            let most = f64::from(most) * 1000.;
            return Ok((steps * 1000.).clamp(-1000., most) as i32);
        }
        self.raw
            .get("damaged")
            .or_else(|| self.raw.get("damage"))
            .map_or(Ok(0), |n| {
                serde_json::from_value(n.clone()).context("invalid BN item damage")
            })
    }

    /// A robot item keeps the raw damage that monster::to_item computed.
    pub(super) fn robot_damage(&self) -> Result<Option<u32>> {
        let n = self.damage()?;
        Ok(u32::try_from(n)
            .ok()
            .filter(|n| self.robot && (1..=RobotItemState::MAX_DAMAGE).contains(n)))
    }
}

impl Inventory<'_> {
    pub(super) fn read_wear(&mut self, row: &Row<'_>, gear: &mut StartingItem) -> Result<()> {
        gear.alterations = alterations(row);
        let n = row.damage()?;
        let gun = upkeep() && row.def.kind == "GUN";
        let bonus = row.raw.get("dispersion_bonus").and_then(Value::as_i64);
        if gun && bonus.is_some_and(|b| b != 0) {
            self.warnings
                .insert("Unsupported item wear or reinforcement was omitted.".into());
        }
        // BN writes an accurized gun and a reinforced weapon as negative
        // damage, -1000 for the one step that its kits give.
        let weapon = !row.robot && self.data.weapon_reinforceable(row.kind);
        if n < 0 && (gun || weapon) {
            if n != -1000 {
                self.warnings
                    .insert("Partial item wear was rounded to whole CRT increments.".into());
            }
            gear.alterations = Some(Alterations {
                reinforced: true,
                ..Default::default()
            });
        } else if n != 0 && row.robot_damage()?.is_none() {
            if let Some((units, rest)) = self.whole_damage(row, n)? {
                gear.damage = Some(units);
                if rest != 0 {
                    gear.native.get_or_insert_with(Default::default).wear = rest;
                }
            }
        }
        Ok(())
    }

    /// The highest damage in whole increments that any use of the item has.
    fn wear_limit(&self, row: &Row<'_>) -> u32 {
        let (data, def) = (self.data, row.def);
        data.combat_durability(row.kind)
            .or_else(|| def.fist_weapon.map(|(_, d)| d))
            .map_or(0, |d| d.max_damage)
            .max(data.armor_profile(row.kind).map_or(0, |d| d.max_damage))
            .max(
                data.split_armor(row.kind)
                    .map_or(0, |s| s.profile.max_damage),
            )
            .max(def.gun_durability.map_or(0, |d| d.max_damage))
            .max(def.pet_armor.as_ref().map_or(0, |a| a.max_damage))
            .max(
                data.respirator(row.kind)
                    .filter(|_| self.native_world && def.use_actions.contains("GASMASK"))
                    .map_or(0, |(_, d, _)| d.max_damage),
            )
            .max(
                data.blocking_armor(row.kind)
                    .map_or(0, |(_, d)| d.max_damage),
            )
            // An import always has the rules of this release.
            .max(
                if Wave::CURRENT.reaches(gates::W_LOCKS) && data.pick_wears(row.id) {
                    def.max_damage
                } else {
                    0
                },
            )
            // A magazine and a watertight vessel keep their wear.
            .max(
                if exact()
                    && (def.kind == "MAGAZINE" || def.container.is_some_and(|s| s.watertight))
                {
                    def.max_damage
                } else {
                    0
                },
            )
    }

    fn whole_damage(&mut self, row: &Row<'_>, n: i32) -> Result<Option<(u32, i16)>> {
        let max = self.wear_limit(row);
        if let Some(limit) = self
            .data
            .wreck_limit(row.id)
            .filter(|_| self.native_world && n > 0)
        {
            ensure!(n as u32 <= limit, "excessive BN wreck damage");
            return Ok(Some((n as u32, 0)));
        }
        if let Some(part) = self
            .data
            .gun_mod_stats(row.kind)
            .and_then(|p| p.wear)
            .filter(|_| n > 0)
        {
            ensure!(n as u32 <= part.max_damage, "excessive BN gunmod damage");
            return Ok(Some((n as u32, 0)));
        }
        // A stick is counted by charges, but BN wears its stack.
        if n < 0 || max == 0 || (row.def.count_by_charges && !row.def.stackable) || row.def.liquid {
            self.warnings
                .insert("Unsupported item wear or reinforcement was omitted.".into());
            return Ok(None);
        }
        let n = n as u32;
        let limit = max.checked_mul(1000).context("invalid wear limit")?;
        ensure!(n <= limit, "excessive BN item damage");
        // Keep the damage_level tier, then choose the nearest whole
        // increment. A tiny nick must not become undamaged.
        let (units, rest) = crate::world::items::split_wear(n, max);
        if exact() {
            return Ok(Some((units, rest)));
        }
        if n % 1000 != 0 {
            self.warnings
                .insert("Partial item wear was rounded to whole CRT increments.".into());
        }
        Ok(Some((units, 0)))
    }
}

/// The fit and the size that BN keeps as tags on one garment.
fn alterations(row: &Row<'_>) -> Option<Alterations> {
    let def = row.def;
    if !matches!(def.kind.as_str(), "ARMOR" | "TOOL_ARMOR") || def.count_by_charges {
        return None;
    }
    let fitted =
        row.tagged(&["FIT"]) && def.flags.contains("VARSIZE") && !def.flags.contains("FIT");
    let size = [
        ("UNDERSIZE", GarmentSize::Undersize),
        ("resized_small", GarmentSize::ResizedSmall),
        ("OVERSIZE", GarmentSize::Oversize),
        ("resized_large", GarmentSize::ResizedLarge),
    ]
    .into_iter()
    .find_map(|(tag, size)| row.tagged(&[tag]).then_some(size));
    (fitted || size.is_some()).then_some(Alterations {
        fitted,
        size,
        reinforced: false,
    })
}

/// item::set_side stores the side enum as a decimal string in `item_vars` and
/// erases it when the side is unspecified. Only a worn shield has one in CRT,
/// which then replaces the variable.
pub(in crate::world::bn_save) fn read_shield_side(
    raw: &Value,
    data: &Catalog,
    gear: &mut StartingItem,
) -> Result<()> {
    if data
        .item_kind(&gear.id)
        .filter(|&kind| data.shield_gear(kind).is_some() || data.splint(kind).is_some())
        .is_none()
    {
        return Ok(());
    }
    Vars::well_formed(raw, "invalid BN shield variables")?;
    if let Some(side) = Vars::read(raw).get("lateral") {
        gear.shield_side = match side.as_str() {
            Some("1") => Some(Side::Left),
            Some("2") => Some(Side::Right),
            Some("0") => None,
            _ => anyhow::bail!("invalid BN shield side"),
        };
        gear.native = gear.native.take().and_then(|mut state| {
            state.vars.remove("lateral");
            state.nonempty()
        });
    }
    Ok(())
}
