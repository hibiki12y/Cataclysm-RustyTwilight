//! Use the two BN mending methods for fault_bionic_nonsterile. The same
//! physical CBM becomes available for installation after a completed cycle.
use super::{gates, Operations, World, FAULT_NONSTERILE};
use crate::{Direction, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Cycle {
    end: u64,
    moves: u32,
    chemical: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Supplies {
    pouch: u64,
    liquid: u64,
    quantity: u16,
    battery: Option<u64>,
    chemical: bool,
}
impl Operations {
    pub(super) fn validate_cycles(&self, w: &World) -> Result<()> {
        ensure!(
            self.sterilized.is_empty() || w.map.catalog().implant_rules(),
            "unexpected sterilization"
        );
        let mut times = Vec::new();
        for (&id, cycle) in &self.sterilized {
            let source = self
                .history
                .iter()
                .find(|s| s.recovered == Some(id))
                .context("unknown recovery")?;
            let start = cycle
                .end
                .checked_sub(u64::from(cycle.moves))
                .context("invalid sterilization time")?;
            ensure!(
                source.success
                    && source.removal
                    && !w
                        .map
                        .catalog()
                        .bionic(&source.id)
                        .context("unknown recovered implant")?
                        .flags
                        .contains("BIONIC_FAULTY")
                    && source.end <= start
                    && cycle.end <= w.elapsed_moves
                    && cycle.moves > 0,
                "invalid sterilization"
            );
            times.push((start, cycle.end));
        }
        if !times.is_empty() {
            times.extend(
                self.history
                    .iter()
                    .map(|s| (s.end.saturating_sub(u64::from(s.moves)), s.end)),
            );
            times.sort_unstable();
            ensure!(
                times.windows(2).all(|v| v[0].1 <= v[1].0),
                "overlapping operations"
            );
        }
        Ok(())
    }
}
impl World<'_> {
    fn sterilization_supplies(&self, id: u64) -> Option<Supplies> {
        self.implant_fuel()?;
        if self.hp == 0 || !self.nonsterile_cbm(id) || self.instance(id)?.position.is_some() {
            return None;
        }
        let carried = |name: &str| {
            self.instances()
                .find(|it| {
                    self.in_bag_or_hand(it)
                        && self.item_id(it.kind) == name
                        && self.conjured_seconds(it.id).is_none()
                })
                .map(|it| it.id)
        };
        let liquid = |name: &str, units: u16| {
            self.instances()
                .find(|it| {
                    self.usable_here(it.id, it.position)
                        && self
                            .contents(it.id)
                            .is_some_and(|s| self.item_id(s.kind) == name && s.charges >= units)
                })
                .map(|it| it.id)
        };
        let pouch = carried("pouch_autoclave");
        if self.skill("firstaid") >= 3 && self.skill("electronics") >= 1 {
            let station = std::iter::once(self.player)
                .chain(
                    Direction::ALL
                        .into_iter()
                        .filter_map(|d| self.player.neighbor(d)),
                )
                .any(|p| {
                    self.map
                        .at(p)
                        .and_then(|c| c.furniture)
                        .is_some_and(|f| f.id == "f_autoclave")
                });
            let mut battery = None;
            if !station
                && self.instances().any(|it| {
                    self.item_id(it.kind) == "autoclave" && self.usable_here(it.id, it.position)
                })
            {
                battery = self
                    .instances()
                    .find(|it| {
                        self.usable_here(it.id, it.position)
                            && matches!(
                                self.item_id(it.kind),
                                "medium_storage_battery"
                                    | "storage_battery"
                                    | "large_storage_battery"
                            )
                            && self.battery(it.id).is_some_and(|b| b.charges >= 5000)
                    })
                    .map(|it| it.id);
            }
            if station || battery.is_some() {
                if let (Some(pouch), Some(liquid)) = (
                    pouch,
                    liquid("water", 8).or_else(|| liquid("water_clean", 8)),
                ) {
                    return Some(Supplies {
                        pouch,
                        liquid,
                        quantity: 8,
                        battery,
                        chemical: false,
                    });
                }
            }
        }
        if self.skill("firstaid") >= 6 {
            let pouch = pouch.or_else(|| carried("bag_plastic"))?;
            for (name, quantity) in [
                ("chem_formaldehyde", 1),
                ("chem_phenol", 250),
                ("chem_hydrogen_peroxide_conc", 1),
                ("chem_hydrogen_peroxide", 50),
                ("chem_ethanol", 1000),
                ("denat_alcohol", 1000),
            ] {
                if let Some(liquid) = liquid(name, quantity) {
                    return Some(Supplies {
                        pouch,
                        liquid,
                        quantity,
                        battery: None,
                        chemical: true,
                    });
                }
            }
        }
        None
    }

    pub fn sterilization_preview(&self, id: u64) -> Option<(&'static str, u32)> {
        let chemical = self.sterilization_supplies(id)?.chemical;
        let (method, minutes) = if chemical {
            ("chemical", 30)
        } else {
            ("autoclave", 10)
        };
        Some((method, self.elapsed_cost(minutes * 60 * MOVES_PER_TURN)))
    }
    pub fn sterilize_cbm(&mut self, id: u64) -> Result<bool> {
        let supplies = self
            .sterilization_supplies(id)
            .context("missing CBM sterilization supplies or skills")?;
        let (_, moves) = self.sterilization_preview(id).expect("supplies reserved");
        let start = self.elapsed_moves;
        let mut next = self.clone();
        next.running = false;
        next.reset_aim();
        next.advance_activity(moves)?;
        if next.hp == 0
            || next.elapsed_moves - start != u64::from(moves)
            || next.damage_taken != 0
            || next.blocked_damage != 0
            || next.sterilization_supplies(id) != Some(supplies)
        {
            *self = next;
            return Ok(false);
        }
        if let Some(cell) = supplies.battery {
            next.draw_autoclave_power(cell)?;
        }
        next.remove_liquid_portions(supplies.liquid, supplies.quantity);
        next.spend_portion(supplies.pouch);
        if next.in_wave(gates::ITEMS_CBM_FAULTS) {
            next.update_item_state(id, |s| {
                s.faults.remove(FAULT_NONSTERILE);
            })?;
            *self = next;
            return Ok(true);
        }
        let ops = next
            .bionics
            .as_mut()
            .and_then(|b| b.surgery.as_mut())
            .expect("enabled");
        ops.sterilized.insert(
            id,
            Cycle {
                end: next.elapsed_moves,
                moves,
                chemical: supplies.chemical,
            },
        );
        *self = next;
        Ok(true)
    }
}
