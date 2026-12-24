//! BN rolls 0..=100 twice. A failed attempt leaves the part loose and
//! spends the same time and tool charges as a successful installation.
use super::{GunModError, Item, Outcome, Point, Result, World};
use crate::{Direction, Posture};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GunModKit {
    Firearm,
    Gunsmith,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GunModFailure {
    Unchanged,
    Damaged,
    Destroyed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct GunModOdds {
    /// Displayed thresholds. Damage is checked only after a failed roll.
    pub success: u8,
    pub damage: u8,
    pub charges: u32,
    pub source: Option<u64>,
}

impl World<'_> {
    pub fn prepare_advanced_gun_mods(&mut self) -> Result<()> {
        anyhow::ensure!(
            self.elapsed_moves == 0 && self.gun_mods_enabled && !self.advanced_gun_mods,
            "advanced gunmods require a new campaign with gun modifications"
        );
        self.advanced_gun_mods = true;
        Ok(())
    }

    pub fn advanced_gun_mods_enabled(&self) -> bool {
        self.advanced_gun_mods && self.gun_mods_enabled()
    }

    /// The same method powers the inventory hint and actual action.
    pub fn gun_mod_odds(&self, id: u64, kit: Option<GunModKit>) -> Result<GunModOdds, Outcome> {
        let plan = self.plan_gun_mod(id, false)?;
        self.installation_odds(plan.weapon, plan.kind, kit)
    }

    pub(super) fn installation_odds(
        &self,
        weapon: u64,
        kind: Item,
        kit: Option<GunModKit>,
    ) -> Result<GunModOdds, Outcome> {
        let data = self.map.catalog();
        let part = data.gun_mod_stats(kind).expect("validated part");
        let mut odds = GunModOdds {
            success: 100,
            damage: 0,
            charges: 0,
            source: None,
        };
        if self.advanced_gun_mods_enabled()
            && part.needs_installation_roll(self.burst_fire_enabled())
        {
            let gun = data
                .gun_stats(self.instance(weapon).expect("held gun").kind)
                .expect("validated gun");
            let skill: u32 = part
                .skills
                .iter()
                .map(|(name, &required)| {
                    let skill = self.skill(if name == "weapon" { &gun.skill } else { name });
                    u32::from(skill.saturating_sub(required))
                })
                .sum();
            let focus = self.training().map_or(100, |t| t.focus).clamp(60, 140);
            let dex = self.spell_survivor().expect("gun user").dexterity;
            let int =
                self.effective_intelligence(self.training().map_or(8, |t| t.stats.intelligence));
            let wear = self.weapon_condition(weapon).map_or(0, |w| w.level);
            let roll = ((1 + skill.min(4)) * 100 / 6) as i32
                + (i32::from(focus) - 100) / 4
                + (i32::from(dex) + i32::from(int) - 24) * 2
                - i32::from(wear) * 10;
            odds.success = roll.clamp(0, 100) as u8;
            let durability = if self.gun_reliability_enabled() {
                gun.reliability.durability
            } else {
                gun.legacy_durability
            };
            odds.damage =
                (f64::from(100 - odds.success) * (f64::from(10 - durability.min(9)) / 10.0)) as u8;
        }
        if let Some(kit) = kit {
            let missing = Outcome::GunModBlocked(GunModError::ToolRequired);
            if odds.success == 100 {
                return Err(missing);
            }
            let (tool, charges, scale) = match kit {
                GunModKit::Firearm => ("small_repairkit", 100, 2),
                GunModKit::Gunsmith => ("large_repairkit", 25, 3),
            };
            let carried = || self.instances().filter(|it| it.position.is_none());
            let kits = || carried().filter(|it| self.item_id(it.kind) == tool);
            kits().next().ok_or(missing)?;
            // The BN kits take a medium cell. CRT imports these detachable
            // cells as separate physical objects. A kit with its own power
            // goes first, and any carried kit serves, as the BN player picks.
            let own = kits().find_map(|kit| {
                let integral = self.tool_charges(kit.id).is_some_and(|c| c >= charges);
                integral
                    .then_some(kit.id)
                    .or_else(|| self.inner_cell(kit.id, charges))
            });
            let loose = || {
                let cell = carried().find(|it| {
                    let fits = if self.toolmods_enabled() {
                        kits().any(|kit| self.tool_takes(kit.id, it.kind))
                    } else {
                        self.item_id(it.kind) == "medium_battery_cell"
                    };
                    fits && self.battery(it.id).is_some_and(|b| b.charges >= charges)
                });
                cell.map(|it| it.id)
            };
            let source = own.or_else(loose).ok_or(missing)?;
            odds.source = Some(source);
            odds.charges = charges;
            odds.success = odds.success.saturating_mul(scale).min(100);
            odds.damage = if scale == 2 { odds.damage / 2 } else { 0 };
        }
        Ok(odds)
    }

    pub(super) fn attempt_installation(
        &mut self,
        weapon: u64,
        odds: GunModOdds,
    ) -> Option<GunModFailure> {
        if let Some(cell) = odds.source.filter(|&id| self.is_nested(id)) {
            let paid = self.draw_cell(cell, odds.charges);
            debug_assert!(paid, "checked power");
        } else if let Some(id) = odds.source {
            let before = self
                .tool_charges(id)
                .or_else(|| self.battery(id).map(|b| b.charges))
                .expect("checked power");
            self.items.isolate(id).stored_charges = Some(before - odds.charges);
        }
        if odds.success == 100 {
            return None;
        }
        let rolls = &mut self.ranged.as_mut().expect("enabled").rolls;
        if rolls.below(101) <= u64::from(odds.success) {
            return None;
        }
        if rolls.below(101) > u64::from(odds.damage) {
            return Some(GunModFailure::Unchanged);
        }
        Some(match self.wear_weapon(weapon, false) {
            Some(true) => GunModFailure::Destroyed,
            Some(false) => GunModFailure::Damaged,
            None => GunModFailure::Unchanged,
        })
    }

    /// Only the <= 5 threshold of mapbuffer::climb_difficulty matters for
    /// supporting a bipod. Adjacent climbable obstacles also help.
    fn low_obstacle(&self, p: Point) -> bool {
        let Some(cell) = self.map.at(p) else {
            return false;
        };
        let flag = super::super::has_flag;
        if flag(cell, "LADDER") {
            return true;
        }
        let mut limit = if ["RAMP", "RAMP_UP", "RAMP_DOWN"]
            .iter()
            .any(|f| flag(cell, f))
        {
            7
        } else {
            10
        };
        let mut blocked = 0;
        for q in std::iter::once(p).chain(Direction::ALL.into_iter().filter_map(|d| p.neighbor(d)))
        {
            let Some(tile) = self.map.at(q) else {
                continue;
            };
            if flag(tile, "CLIMBABLE") {
                return true;
            }
            if tile.move_cost().is_none() {
                blocked += 1;
            } else if self.vehicle_at(q).is_some() {
                limit = 7;
            }
        }
        limit - blocked <= 5
    }

    pub fn bipod_fitted(&self, id: u64) -> bool {
        self.instance(id).is_some_and(|it| {
            self.map
                .catalog()
                .integral_mods(it.kind)
                .chain(self.gun_mods(id).map(|(_, k)| k))
                .any(|part| {
                    self.item_definition(part)
                        .is_some_and(|d| d.flags.contains("BIPOD"))
                })
        })
    }

    pub fn gun_support_available(&self) -> bool {
        self.posture() == Posture::Prone
            || std::iter::once(self.player)
                .chain(
                    Direction::ALL
                        .into_iter()
                        .filter_map(|d| self.player.neighbor(d)),
                )
                .any(|p| {
                    self.map.at(p).is_some_and(|cell| {
                        let passable = cell.move_cost().is_some() && !self.vehicle_obstacle(p);
                        super::super::has_flag(cell, "MOUNTABLE")
                            && (passable || self.low_obstacle(p))
                            || passable && self.vehicle_mount_flag(p, "MOUNTABLE")
                    })
                })
    }
}
