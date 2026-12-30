//! Battery packs keep their full u32 charge and physical id in cargo.
//! A mech's built-in gun is part of the frame and never becomes loot.
use super::{Direction, Monster, Posture, World};
use crate::{GunStats, Item, RangedWeaponState};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct MechChange {
    cell: Option<u64>,
    mode: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MechAction {
    Insert(u64),
    Remove,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct MechStatus {
    pub battery: String,
    pub cell: Option<u64>,
    pub charges: Option<u32>,
    pub capacity: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_charge: Option<crate::CellRecharge>,
    pub defensive: bool,
    pub strength_bonus: u16,
    pub weapon: Option<String>,
    pub shot_cost: Option<u32>,
    pub mode: Option<String>,
}

impl Monster<'_> {
    /// Native hostile/inactive machines cannot be piloted as pets. A card
    /// swipe makes an imported frame a pet at runtime. From v0.200.0 the
    /// world also asks for the BN `pet` effect; see `World::pilotable`.
    pub fn is_mech(&self) -> bool {
        self.definition.is_some_and(|d| d.rideable_mech())
            && match self.timers.allegiance {
                Some(state) => state.friendly && state.pet.is_some(),
                None => {
                    self.bn_friendly()
                        && (self.starting_pet
                            || self.deployed.is_some() && self.bn_pet_effect()
                            || self.native.as_ref().is_some_and(|n| n.pet.is_some()))
                }
            }
    }

    pub(in crate::world) fn mech_cell(&self) -> Option<u64> {
        self.timers.mech.as_ref()?.cell
    }
}

impl<'a> World<'a> {
    /// Materialize the native battery slot just once, before the first
    /// action. Loose cells of the same type in inv remain independent.
    pub(super) fn install_native_cells(&mut self) -> Result<()> {
        // Spawn slots are local to a floor. Both floors can have a mech
        // in slot zero with independent batteries and different charges.
        let floors = std::iter::once((None, &self.zombies)).chain(
            self.zones
                .parked
                .iter()
                .map(|(id, zone)| (Some(id), &zone.monsters)),
        );
        let equipped: Vec<_> = floors
            .flat_map(|(floor, actors)| {
                actors.iter().enumerate().filter_map(move |(index, m)| {
                    let n = m.native.as_ref()?;
                    Some((
                        floor.cloned(),
                        index,
                        n.items.get(n.battery_index?)?.clone(),
                        n.mech_mode.clone(),
                    ))
                })
            })
            .collect();
        for (floor, index, item, mode) in equipped {
            let ids = self.place_bn_stack(self.player, &[item])?;
            let [id] = ids.as_slice() else {
                anyhow::bail!("invalid mech battery slot")
            };
            self.store_cargo(*id)?;
            let actors = if let Some(floor) = floor {
                let zone = self
                    .zones
                    .parked
                    .get_mut(&floor)
                    .context("missing mech floor")?;
                &mut std::sync::Arc::make_mut(zone).monsters
            } else {
                &mut self.zombies
            };
            actors[index].timers.mech = Some(MechChange {
                cell: Some(*id),
                mode,
            });
        }
        Ok(())
    }

    pub(in crate::world) fn validate_mechs(&self, claimed: &mut BTreeSet<u64>) -> Result<()> {
        for m in self
            .zombies
            .iter()
            .chain(self.zones.parked.values().flat_map(|z| &z.monsters))
            .chain(self.contained_creatures())
        {
            let original = m.native.as_ref().is_some_and(|n| n.battery_index.is_some());
            let Some(state) = &m.timers.mech else {
                ensure!(
                    !original || !self.native_companions_enabled(),
                    "unassigned native mech cell"
                );
                continue;
            };
            ensure!(
                self.native_companions_enabled()
                    && m.definition.is_some_and(|d| d.rideable_mech())
                    && (original || self.pilotable(m) && state.cell.is_some()),
                "invalid saved mech"
            );
            if let Some(id) = state.cell {
                let cell = self.cargo_item(id).context("missing mech cell")?;
                ensure!(
                    claimed.insert(id)
                        && cell.count == 1
                        && m.definition.and_then(|def| def.mech_battery.as_deref())
                            == Some(self.item_id(cell.kind))
                        && self.item_definition(cell.kind).is_some_and(|d| d
                            .flags
                            .contains("MECH_BAT")
                            && d.battery
                                .zip(self.cargo_charge(id))
                                .is_some_and(|(b, n)| n <= b.capacity)),
                    "invalid or duplicate installed mech cell"
                );
            }
            if let Some(mode) = &state.mode {
                ensure!(
                    self.ridden_animal()
                        .is_some_and(|ridden| std::ptr::eq(m, ridden))
                        && mode != "DEFAULT"
                        && self
                            .mech_gun()
                            .is_some_and(|(_, g)| g.modes.contains_key(mode)),
                    "invalid mech fire mode"
                );
            }
        }
        Ok(())
    }

    /// BN reaches the battery and pilot entries only through pet_menu,
    /// which needs the `pet` effect. The import keeps its rideable state
    /// for any friendly frame, so test the effect itself. A frame the
    /// survivor already pilots stays a mech until the survivor leaves it.
    pub(in crate::world) fn pilotable(&self, m: &Monster<'_>) -> bool {
        m.is_mech()
            && (!self.native_robot_controls_enabled()
                || m.bn_pet_effect()
                || self
                    .ridden_animal()
                    .is_some_and(|ridden| std::ptr::eq(m, ridden)))
    }

    pub(super) fn valid_mech_rider(&self, m: &Monster<'_>) -> bool {
        if !self.pilotable(m) {
            return false;
        }
        if !self.native_companions_enabled() {
            // Initial mount setup precedes activation of the new revision.
            return self.elapsed_moves == 0
                && m.native
                    .as_ref()
                    .is_some_and(|n| n.pet.is_some_and(|p| p.rider) && n.battery_index.is_some());
        }
        m.mech_cell().and_then(|id| self.cargo_charge(id)).is_some()
            && m.definition.is_some_and(|d| {
                d.mech_weapon.as_ref().map_or(true, |id| {
                    self.weapon_instance().is_none()
                        && self.implant_weapon().is_none()
                        && self.map.catalog().mech_gun(id).is_some()
                })
            })
    }

    pub fn mech_status(&self, m: &Monster<'_>) -> Option<MechStatus> {
        if !self.native_companions_enabled() || !self.pilotable(m) || !self.can_see(m.position) {
            return None;
        }
        let def = m.definition?;
        let battery = def.mech_battery.as_ref()?;
        let data = self.map.catalog();
        let capacity = data.item_definition(battery)?.battery?.capacity;
        let cell = m.mech_cell();
        let gun = def.mech_weapon.as_deref().and_then(|id| data.mech_gun(id));
        Some(MechStatus {
            battery: battery.clone(),
            capacity,
            cell,
            charges: cell.and_then(|id| self.cargo_charge(id)),
            next_charge: cell.and_then(|id| self.next_mech_charge(id)),
            defensive: m.has_monster_flag("MECH_DEFENSIVE"),
            strength_bonus: def.mech_str_bonus,
            weapon: def.mech_weapon.clone(),
            shot_cost: gun.map(|(cost, _)| cost),
            mode: gun
                .filter(|_| self.ridden_slot() == Some(m.spawn_index))
                .map(|_| self.mech_fire_mode().to_owned()),
        })
    }

    pub fn mech_actions(&self, dir: Direction) -> Vec<MechAction> {
        let Some(m) = self
            .adjacent_companion(dir)
            .and_then(|i| self.mech_status(&self.zombies[i]))
        else {
            return vec![];
        };
        if m.cell.is_some() {
            return self
                .can_drop_at(self.player)
                .then_some(MechAction::Remove)
                .into_iter()
                .collect();
        }
        self.instances()
            .filter(|it| {
                it.position.is_none()
                    && it.count == 1
                    && self.conjured_seconds(it.id).is_none()
                    && (!it.equipped
                        || self.drop_cost(it.id, 1).is_ok() && self.can_drop_at(self.player))
                    && self.item_id(it.kind) == m.battery
                    && self.battery(it.id).is_some()
                    && self
                        .item_definition(it.kind)
                        .is_some_and(|d| d.flags.contains("MECH_BAT"))
            })
            .map(|it| MechAction::Insert(it.id))
            .collect()
    }

    /// BN monexamine pays no moves for either operation. Never silently
    /// select a spare, or drop the pack on the machine's square.
    pub fn change_mech_battery(&mut self, dir: Direction, action: MechAction) -> Result<u64> {
        ensure!(
            self.mech_actions(dir).contains(&action),
            "battery action unavailable"
        );
        let i = self.adjacent_companion(dir).context("missing mech")?;
        let mut next = self.clone();
        let m = &self.zombies[i];
        let id = match action {
            MechAction::Insert(id) => {
                if self.instance(id).is_some_and(|it| it.equipped) {
                    ensure!(
                        matches!(
                            next.drop_item(id, 1, self.player),
                            crate::Outcome::Dropped(_)
                        ),
                        "cannot detach cell"
                    );
                }
                next.store_cargo(id)?;
                next.zombies[i].timers.mech = Some(MechChange {
                    cell: Some(id),
                    mode: None,
                });
                id
            }
            MechAction::Remove => {
                let id = m.mech_cell().context("missing installed cell")?;
                next.drop_stored_items(self.active_zone(), self.player, std::iter::once(id));
                next.zombies[i].timers.mech = m
                    .native
                    .as_ref()
                    .is_some_and(|n| n.battery_index.is_some())
                    .then(MechChange::default);
                id
            }
        };
        next.clear_action_feedback();
        next.reset_aim();
        *self = next;
        Ok(id)
    }

    pub fn piloting_mech(&self) -> bool {
        self.native_companions_enabled() && self.ridden_animal().is_some_and(Monster::is_mech)
    }

    pub fn mech_charge(&self) -> Option<u32> {
        self.cargo_charge(self.ridden_animal()?.mech_cell()?)
    }

    /// BN uses the frame's strength in place of the pilot's for both
    /// throwing range and impact. The assist consumes three charges.
    pub(in crate::world) fn throw_assist(&self) -> Option<u8> {
        self.piloting_mech().then_some(())?;
        let bonus = self.ridden_animal()?.definition?.mech_str_bonus;
        (bonus != 0).then_some(bonus.min(u16::from(u8::MAX)) as u8)
    }

    pub(in crate::world) fn mount_powered(&self) -> bool {
        !self.piloting_mech() || self.mech_charge().is_some_and(|charge| charge > 0)
    }

    /// BN `MF_MECH_RECON_VISION`: piloting a powered recon mech grants night
    /// vision range 10.0 and IR vision (`Character::night_vision_sight_range`,
    /// `Character::recalc_sight_limits`).
    pub(in crate::world) fn mech_recon_vision(&self) -> bool {
        self.in_wave(crate::world::gates::LUA_MECH_VISION)
            && self.piloting_mech()
            && self.mount_powered()
            && self
                .ridden_animal()
                .is_some_and(|m| m.has_monster_flag("MECH_RECON_VISION"))
    }

    pub(in crate::world) fn mech_step_cost(&self) -> u32 {
        if self.running {
            3
        } else if self.posture() == Posture::Crouching {
            1
        } else {
            2
        }
    }

    pub(in crate::world) fn spend_mech_power(&mut self, amount: u32) {
        if let Some(id) = self.ridden_animal().and_then(Monster::mech_cell) {
            self.drain_cargo_cell(id, amount);
        }
    }

    pub fn mech_weapon(&self) -> Option<&'a str> {
        if !self.piloting_mech() {
            return None;
        }
        self.ridden_animal()?.definition?.mech_weapon.as_deref()
    }

    pub(in crate::world) fn mech_gun(&self) -> Option<(u32, &'a GunStats)> {
        self.map.catalog().mech_gun(self.mech_weapon()?)
    }

    pub(in crate::world) fn mech_ranged(&self) -> Option<RangedWeaponState> {
        let (cost, gun) = self.mech_gun()?;
        let data = self.map.catalog();
        let weapon: Item = data.item_kind(self.mech_weapon()?)?;
        let cell = self.ridden_animal()?.mech_cell()?;
        let capacity = self
            .item_definition(self.cargo_item(cell)?.kind)?
            .battery?
            .capacity;
        let shots = |power: u32| (power / cost).min(u32::from(u16::MAX)) as u16;
        Some(RangedWeaponState {
            weapon,
            magazine: None,
            magazine_id: None,
            ammo: Some(weapon),
            rounds: shots(self.mech_charge()?),
            capacity: shots(capacity),
            range: gun.powered_shot().range,
        })
    }

    pub fn mech_fire_mode(&self) -> &str {
        self.ridden_animal()
            .and_then(|m| m.timers.mech.as_ref()?.mode.as_deref())
            .unwrap_or("DEFAULT")
    }

    pub(in crate::world) fn set_mech_mode(&mut self, mode: Option<String>) {
        let i = self.ridden_index().expect("mech");
        self.zombies[i]
            .timers
            .mech
            .as_mut()
            .expect("installed battery")
            .mode = mode;
    }

    pub(super) fn clear_mech_mode(&mut self) {
        if self.piloting_mech() {
            self.set_mech_mode(None);
        }
    }
}
