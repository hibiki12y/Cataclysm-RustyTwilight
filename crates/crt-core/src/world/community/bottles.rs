//! Liquids in the stock of a shop. BN hands each of them out in its default
//! container, filled to the brim (`item::in_its_container`). A stock counts
//! these containers under the name of the liquid.
use super::super::{gates, items::fits_liquid, World};
use super::{Gift, NpcReport};
use crate::ItemDefinition;
use anyhow::{Context, Result};

/// One full container of a stock.
#[derive(Clone, Copy, Debug)]
pub struct Bottle<'a> {
    pub vessel: &'a ItemDefinition,
    pub liquid: &'a ItemDefinition,
    pub charges: u16,
}

impl Bottle<'_> {
    /// Milliliters and milligrams.
    pub(super) fn size(&self) -> (i64, i64) {
        let rigid = self.vessel.container.is_some_and(|slot| slot.rigid);
        let inside = if rigid {
            0
        } else {
            self.liquid.volume_for(self.charges)
        };
        let ml = self.vessel.volume_for(1).saturating_add(inside);
        let mg = (self.vessel.weight_for(1)).saturating_add(self.liquid.weight_for(self.charges));
        (
            i64::try_from(ml).unwrap_or(i64::MAX),
            i64::try_from(mg).unwrap_or(i64::MAX),
        )
    }
}

impl<'a> World<'a> {
    /// The container in which a shop sells this liquid. `None` for all other
    /// goods, for a liquid without a container that holds it, and in games
    /// whose shops have no liquids.
    pub fn bottle(&self, name: &str) -> Option<Bottle<'a>> {
        let data = self.map.catalog();
        let liquid = data.item_definition(name).filter(|d| d.liquid)?;
        let banned = |flag: &str| liquid.flags.contains(flag);
        if !self.in_wave(gates::NPC_TRADE_LIQUIDS) || banned("NO_DROP") || banned("TRADER_AVOID") {
            return None;
        }
        let vessel = data.item_definition(liquid.default_container.as_deref()?)?;
        let charges = liquid.charges_per_volume(vessel.container?.capacity_ml);
        fits_liquid(vessel, liquid, charges).then_some(Bottle {
            vessel,
            liquid,
            charges,
        })
    }

    /// Hand one pack of a stock over: a full container, or goods as they are.
    pub(super) fn hand_pack(&mut self, name: &str, report: &mut NpcReport) -> Result<()> {
        let bottle = self.bottle(name);
        let gift = Gift {
            item: name.to_owned(),
            count: bottle.map_or_else(|| self.pack_units(name), |b| b.charges),
            container: bottle.map(|b| b.vessel.id.clone()),
        };
        let Some(bottle) = bottle else {
            return self.pay_gifts(&[gift], report);
        };
        if self.give_sealed_drink(&gift, report)? {
            return Ok(());
        }
        let data = self.map.catalog();
        let kind = |id| data.item_kind(id).context("unknown goods");
        let (vessel, liquid) = (kind(&bottle.vessel.id)?, kind(name)?);
        let host = self.insert_items(vessel, 1, Some(self.player))?;
        self.place_liquid(host, liquid, bottle.charges)?;
        report.received.push(host);
        Ok(())
    }
}
