//! A ridden animal remains a live monster. Its immutable spawn slot survives
//! removals before it in the vector, and only this slot may share the player
//! square. Surface gates and permitted native stairs can transfer both
//! actors together. Other transfers still require dismounting first.
mod care;
mod companions;
mod husbandry;
mod mechs;
mod robots;
pub use husbandry::{AnimalProduct, AnimalWork, AnimalWorkReport, Livestock, MilkUse, MilkVessel};
pub(super) use husbandry::{Udder, Work};
pub(super) use mechs::MechChange;
pub use mechs::{MechAction, MechStatus};
pub(super) use robots::{Allegiance, PaidBotClock, ROBOT_FLAGS};
pub use robots::{
    BotPayment, RobotAmmo, RobotAmmoChange, RobotAmmoSlot, RobotCard, RobotReload, RobotShutdown,
};
mod fear;

pub(in crate::world) const FALL_DOWN_SECONDS: u16 = 5;
const RIDER_PENALTY: u32 = 4;
pub use fear::MountFall;
mod travel;
pub use care::AnimalCare;
pub(super) use care::Care;
pub use travel::MountStairBlock;

use super::{items::has_flag, Monster, Outcome, Posture, World};
use crate::{
    character::StartingItem, fingerprint::Fingerprint, Catalog, Direction, MonsterDefinition,
    Point, MOVES_PER_TURN,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

/// Recorded with native origin data. A previously ridden pet is free again
/// after dismounting, so rider is only consulted at campaign initialization.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Pet {
    pub(super) saddled: bool,
    pub(super) rider: bool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Mounts {
    rules: u64,
    height: u16,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    care: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    travel: bool,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    fear: Option<fear::FearRules>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    stairs: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    mounted_combat: bool,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    companions: Option<u64>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    companion_actions: Option<u64>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    robot_controls: Option<u64>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    robot_items: Option<u64>,
    /// Whether the survivor was riding at the last Character::reset_stats.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    rider_dodge: Option<bool>,
    // Keep the imported value even after a free stair transfer or trap
    // changes the live slot at elapsed time zero.
    #[serde(skip)]
    initial_rider_dodge: bool,
    slot: Option<usize>,
}

impl MonsterDefinition {
    pub(super) fn animal_mount(&self) -> bool {
        self.flags.contains("PET_MOUNTABLE")
            && !self.flags.contains("RIDEABLE_MECH")
            && !self.flags.contains("ELECTRONIC")
    }

    pub(super) fn capacity(&self) -> u64 {
        (u128::from(self.weight_mg.max(0) as u64) * u128::from(self.mount_ratio_millionths)
            / 1_000_000)
            .min(u128::from(u64::MAX)) as u64
    }
}

fn cargo(data: &Catalog, items: &[StartingItem]) -> u64 {
    items.iter().fold(0u64, |total, item| {
        let weight = |name: &str, charges: Option<u32>| {
            data.item_definition(name).map_or(0, |d| {
                let units = if d.count_by_charges {
                    charges
                        .unwrap_or(u32::from(d.default_charges))
                        .min(u32::from(u16::MAX)) as u16
                } else {
                    1
                };
                d.weight_for(units)
            })
        };
        let mut sum = weight(&item.id, item.charges);
        for id in item.container.iter().chain(&item.magazine) {
            sum = sum.saturating_add(weight(id, None));
        }
        if let Some(ammo) = &item.ammo {
            sum = sum.saturating_add(weight(ammo, item.charges));
        }
        total.saturating_add(
            sum.saturating_add(cargo(data, &item.contents))
                .saturating_mul(u64::from(item.count)),
        )
    })
}

impl Monster<'_> {
    fn pet(&self) -> Option<Pet> {
        self.definition.filter(|def| def.animal_mount())?;
        let native = self.native.as_ref().and_then(|n| n.pet);
        let born = self.offspring.is_some_and(|origin| origin.pet());
        let companion = self.starting_pet && self.bn_friendly() && self.bn_pet_effect();
        if native.is_none()
            && self.mission_pet.is_none()
            && !self.tamed_by_feeding()
            && !born
            && !companion
        {
            return None;
        }
        let care = self.timers.care.unwrap_or_default();
        Some(Pet {
            saddled: care.tack.is_some()
                || (!care.tack_removed
                    && (native.is_some_and(|p| p.saddled) || self.native_tack().is_some())),
            rider: native.is_some_and(|p| p.rider),
        })
    }

    pub fn is_animal_mount(&self) -> bool {
        self.pet().is_some()
    }

    pub fn saddled(&self) -> bool {
        self.pet().is_some_and(|pet| pet.saddled)
    }
}

impl<'a> World<'a> {
    /// DB-bound mass, size mutations and native gear are separate from the
    /// legacy monster fingerprint. Old saves retain their original rules.
    pub fn enable_animal_mounts(&mut self, height: u16) -> Result<()> {
        ensure!(
            self.hp > 0
                && self.elapsed_moves == 0
                && self.mounts.is_none()
                && self.mobility_enabled()
                && self.web_fields_enabled()
                && (1..=500).contains(&height),
            "mounts require a new mobile survivor with web contact"
        );
        let data = self.map.catalog();
        let mut hash = Fingerprint::new();
        for def in data.monster_definitions().filter(|d| d.animal_mount()) {
            hash.record(&(&def.id, def.capacity(), def.combat.size_penalty))?;
        }
        for m in data.mutations().filter(|m| m.body_size.is_some()) {
            hash.record(&(&m.id, &m.body_size))?;
        }
        for m in self
            .zombies
            .iter()
            .chain(self.zones.parked.values().flat_map(|z| &z.monsters))
        {
            if let Some(native) = m.native.as_ref().filter(|n| n.pet.is_some()) {
                hash.record(&(m.spawn_index, m.kind.id(), cargo(data, &native.items)))?;
            }
        }
        let slot = self
            .zombies
            .iter()
            .find(|m| {
                m.native
                    .as_ref()
                    .and_then(|n| n.pet)
                    .is_some_and(|p| p.rider)
            })
            .map(|m| m.spawn_index);
        self.mounts = Some(Mounts {
            rules: hash.finish(),
            height,
            care: None,
            travel: false,
            fear: None,
            stairs: None,
            mounted_combat: false,
            companions: None,
            companion_actions: None,
            robot_controls: None,
            robot_items: None,
            rider_dodge: None,
            initial_rider_dodge: false,
            slot,
        });
        let previous = self.ridden_index().map(|i| {
            let m = &mut self.zombies[i];
            (i, std::mem::take(&mut m.credit), m.last_seen.take())
        });
        if let Err(err) = self.validate_mount() {
            if let Some((i, credit, seen)) = previous {
                self.zombies[i].credit = credit;
                self.zombies[i].last_seen = seen;
            }
            self.mounts = None;
            return Err(err);
        }
        Ok(())
    }

    pub fn animal_mounts_enabled(&self) -> bool {
        self.mounts.is_some()
    }

    pub(super) fn ridden_slot(&self) -> Option<usize> {
        self.mounts?.slot
    }

    #[cfg(test)]
    pub(super) fn set_ridden_slot_for_test(&mut self, slot: Option<usize>) {
        self.mounts.as_mut().expect("mounts").slot = slot;
    }

    pub(super) fn ridden_index(&self) -> Option<usize> {
        let slot = self.ridden_slot()?;
        self.zombies
            .binary_search_by_key(&slot, |m| m.spawn_index)
            .ok()
    }

    pub fn is_riding(&self) -> bool {
        self.ridden_slot().is_some()
    }

    pub fn ridden_animal(&self) -> Option<&Monster<'a>> {
        self.zombies.get(self.ridden_index()?)
    }

    pub fn enable_native_mounted_combat(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.combat_enabled()
                && self.native_mount_stairs_enabled()
                && self.native_pet_stash_activity_enabled()
                && !self.native_mounted_combat_enabled(),
            "mounted combat requires a new native campaign with mounted travel and pet stash activities"
        );
        let state = self.mounts.as_mut().expect("mounted travel");
        state.mounted_combat = true;
        state.initial_rider_dodge = self
            .imported_effects
            .and_then(|e| e.rider_change)
            .map_or(state.slot.is_some(), |c| c.fallen);
        state.rider_dodge = Some(state.initial_rider_dodge);
        Ok(())
    }

    pub fn native_mounted_combat_enabled(&self) -> bool {
        self.mounts.is_some_and(|state| state.mounted_combat)
    }

    /// BN updates its rider penalty in process_turn, after the monsters
    /// act. Mounting, dismounting or falling does not reset it mid-turn.
    pub fn mounted_dodge_penalty(&self) -> u32 {
        u32::from(self.mounts.and_then(|state| state.rider_dodge) == Some(true)) * RIDER_PENALTY
    }

    /// Penalty at the next stat refresh if the riding state stays the same.
    pub fn next_mounted_dodge_penalty(&self) -> u32 {
        u32::from(self.native_mounted_combat_enabled() && self.is_riding()) * RIDER_PENALTY
    }

    pub(super) fn refresh_mounted_dodge(&mut self) {
        if let Some(state) = self.mounts.as_mut().filter(|m| m.mounted_combat) {
            state.rider_dodge = Some(state.slot.is_some());
        }
    }

    pub fn riding_speed(&self) -> Option<u16> {
        Some(self.monster_speed(self.ridden_animal()?, self.elapsed_moves))
    }

    pub fn animal_at(&self, p: Point) -> Option<&Monster<'a>> {
        self.mounts?;
        self.zombies.iter().find(|m| {
            m.position == p
                && (m.pet().is_some()
                    || self.native_companions_enabled() && self.pilotable(m)
                    || (self.animal_care_enabled() && m.can_tame()))
        })
    }

    pub fn mount_webbed(&self) -> u8 {
        self.ridden_animal().map_or(0, Monster::webbed)
    }

    pub(super) fn release_mount(&mut self) {
        if let Some(state) = &mut self.mounts {
            state.slot = None;
        }
    }

    pub(super) fn restore_mounts(&mut self, saved: Option<Mounts>) -> Result<()> {
        let setup = |state: Mounts| {
            (
                state.height,
                state.rules,
                state.care,
                state.travel,
                state.fear.map(|f| f.rules),
                state.stairs,
                state.mounted_combat,
                state.companions,
                state.companion_actions,
                state.robot_controls,
                state.robot_items,
            )
        };
        ensure!(
            self.mounts.map(setup) == saved.map(setup),
            "changed animal mount rules"
        );
        if let (Some(initial), Some(mut restored)) = (self.mounts, saved) {
            restored.initial_rider_dodge = initial.initial_rider_dodge;
            self.mounts = Some(restored);
        }
        Ok(())
    }

    pub(super) fn validate_mount(&self) -> Result<()> {
        self.validate_mount_feedback()?;
        if let Some(state) = self.mounts {
            ensure!(
                state.mounted_combat == state.rider_dodge.is_some()
                    && (self.elapsed_moves != 0
                        || state.rider_dodge.unwrap_or_default() == state.initial_rider_dodge),
                "invalid mounted dodge state"
            );
        }
        if let Some(slot) = self.ridden_slot() {
            let m = self.ridden_animal().context("missing ridden animal")?;
            ensure!(
                m.spawn_index == slot
                    && m.position == self.player
                    && (m.pet().is_some() || self.valid_mech_rider(m))
                    && (!self.pet_leashes || !m.leash_state().tied)
                    && m.credit == 0
                    && m.last_seen.is_none()
                    && ((!self.running && self.posture() == Posture::Standing)
                        || self.piloting_mech() && self.posture() != Posture::Prone)
                    && !self.swimming()
                    && self.boarded_vehicle().is_none()
                    && !self.mutation_powered("SHELL2"),
                "invalid ridden animal"
            );
        }
        Ok(())
    }

    // Character::height scales integral centimeters by creature_size before
    // Character::bodyweight applies BN's fixed BMI of 25.
    pub(super) fn rider_size(&self) -> (i16, u64) {
        let height = u64::from(self.mounts.expect("mount rules").height);
        let tall = match self.size_penalty() {
            30 => height / 2,
            15 => height * 3 / 4,
            -10 => height * 3 / 2,
            -20 => height * 2,
            _ => height,
        };
        (self.size_penalty(), tall)
    }

    /// BN's size_melee_penalty of the survivor.
    pub(super) fn size_penalty(&self) -> i16 {
        match self
            .mutations()
            .filter_map(|m| m.body_size.as_deref())
            .last()
        {
            Some("TINY") => 30,
            Some("SMALL") => 15,
            Some("LARGE") => -10,
            Some("HUGE") => -20,
            _ => 0,
        }
    }

    pub(super) fn animal_gear_weight(&self, m: &Monster) -> u64 {
        let data = self.map.catalog();
        let gear = m.native.as_ref().map_or(&[][..], |native| {
            // monster::get_carried_weight excludes tether and battery.
            if self.pet_leashes {
                native.carried_items()
            } else {
                native.items.as_slice()
            }
        });
        let mut carried = gear
            .iter()
            .enumerate()
            .filter(|(i, _)| m.owns_native_slot(*i))
            .fold(0u64, |sum, (_, item)| {
                sum.saturating_add(cargo(data, std::slice::from_ref(item)))
            });
        for id in m
            .timers
            .care
            .and_then(|c| c.tack)
            .into_iter()
            .chain(m.timers.bag.as_ref().and_then(|b| b.fitted))
            .chain(m.bag_item_ids())
            .chain(m.timers.pet_armor.and_then(|a| a.fitted))
        {
            if let Some((weight, _)) = self.cargo_dimensions(id) {
                carried = carried.saturating_add(weight);
            }
        }
        carried
    }

    /// The limit of BN `suffer_while_awake` for the rider.
    pub(super) fn overloads(&self, m: &Monster) -> bool {
        let limit = m.definition.map(|def| def.capacity().saturating_mul(4));
        limit.is_some_and(|limit| self.riding_weight(m) > limit)
    }

    fn riding_weight(&self, m: &Monster) -> u64 {
        let (_, cm) = self.rider_size();
        let body = if self.has_mutation("DEBUG_WEIGHTLESSNESS") {
            0
        } else {
            (cm * cm * 2500).saturating_add(self.load().weight_mg)
        };
        body.saturating_add(self.animal_gear_weight(m))
    }

    pub(super) fn riding_cost_params(&self) -> Option<(u64, u128)> {
        let m = self.ridden_animal()?;
        let excess = self
            .riding_weight(m)
            .saturating_sub(m.definition?.capacity());
        let speed = u128::from(self.riding_speed()?.max(1));
        Some((excess, speed))
    }

    pub(super) fn riding_moves(base: u32, excess: u64, speed: u128) -> u32 {
        let numerator = u128::from(base) * 100 * 5_000_000 + u128::from(excess) * speed;
        numerator
            .div_ceil(speed * 5_000_000)
            .min(u128::from(u32::MAX)) as u32
    }

    /// BN game::walk_move charges ceil(terrain × 100 / speed + excess / 5kg).
    pub(super) fn riding_cost(&self, base: u32) -> Option<u32> {
        let (excess, speed) = self.riding_cost_params()?;
        Some(Self::riding_moves(base, excess, speed))
    }

    pub(super) fn can_ride_to(&self, p: Point) -> bool {
        !self.is_riding()
            || (!(self.deep(p)
                // BN: nobody boards a vehicle while riding.
                || self.in_wave(super::gates::VEH_ACCESS_DOORS) && self.vehicle_at(p).is_some())
                && self.map.at(p).is_some_and(|cell| self.can_ride_on(cell)))
    }

    /// A native stair preview checks the actual destination floor before
    /// modifying its population. Vertical::available excludes deep water.
    pub(super) fn can_ride_on(&self, cell: crate::Cell<'_>) -> bool {
        let Some(m) = self.ridden_animal() else {
            return false;
        };
        let def = m.definition.expect("mountable animal");
        self.mount_powered()
            && !m.cannot_act(self.elapsed_moves)
            && self.monster_speed(m, self.elapsed_moves) > 0
            && def.allows_water_depth(cell)
            && !(def.combat.size_penalty < 0 && has_flag(cell, "SMALL_PASSAGE"))
            && (def.flags.contains("MOUNTABLE_OBSTACLES")
                || ![
                    "MOUNTABLE",
                    "BARRICADABLE_DOOR",
                    "OPENCLOSE_INSIDE",
                    "BARRICADABLE_DOOR_DAMAGED",
                    "BARRICADABLE_DOOR_REINFORCED",
                ]
                .iter()
                .any(|flag| has_flag(cell, flag)))
    }

    fn adjacent_animal(&self, dir: Direction) -> Result<usize> {
        ensure!(
            self.hp > 0
                && self.mounts.is_some()
                && !self.is_riding()
                && self.boarded_vehicle().is_none()
                && !self.swimming()
                && !self.grabbed()
                && !self.mutation_powered("SHELL2"),
            "cannot mount in this state"
        );
        let p = self.player.neighbor(dir).context("no adjacent square")?;
        ensure!(
            self.map.step_cost(self.player, p, self.distance).is_some()
                && !self.deep(p)
                && self.vehicle_at(p).is_none()
                && self.can_see(p),
            "animal out of reach"
        );
        let i = self
            .zombies
            .iter()
            .position(|m| m.position == p)
            .context("no adjacent animal")?;
        Ok(i)
    }

    fn mount_target(&self, dir: Direction) -> Result<usize> {
        ensure!(!self.knocked_down(), "stand before mounting");
        let i = self.adjacent_animal(dir)?;
        let m = &self.zombies[i];
        if self.pilotable(m) && self.native_companions_enabled() {
            ensure!(
                self.valid_mech_rider(m)
                    && !m.cannot_act(self.elapsed_moves)
                    && self.monster_speed(m, self.elapsed_moves) > 0,
                "mech needs a battery and free hands for its built-in weapon"
            );
            return Ok(i);
        }
        let pet = m.pet().context("not a tame riding animal")?;
        let def = m.definition.expect("mountable animal");
        ensure!(
            self.skill("survival") >= if pet.saddled { 1 } else { 4 },
            "insufficient survival skill"
        );
        ensure!(
            def.combat.size_penalty < self.rider_size().0,
            "animal too small"
        );
        ensure!(
            self.riding_weight(m) <= def.capacity().saturating_mul(4),
            "animal overloaded"
        );
        ensure!(
            !m.cannot_act(self.elapsed_moves) && self.monster_speed(m, self.elapsed_moves) > 0,
            "animal unable to move"
        );
        Ok(i)
    }

    pub fn can_mount(&self, dir: Direction) -> bool {
        self.mount_target(dir).is_ok()
    }

    pub fn mount_animal(&mut self, dir: Direction) -> Result<()> {
        let index = self.mount_target(dir)?;
        if self.native_mount_fear_enabled() {
            self.zombies[index].set_mount_wait(0);
        }
        let m = &mut self.zombies[index];
        if self.pet_leashes {
            m.untie_for_mount();
        }
        self.mounts.as_mut().expect("mount rules").slot = Some(m.spawn_index);
        m.credit = 0;
        m.last_seen = None;
        let at = m.position;
        self.change_riding(at);
        Ok(())
    }

    pub fn dismount_animal(&mut self, dir: Direction) -> Result<()> {
        let p = self.player.neighbor(dir).context("no adjacent square")?;
        ensure!(
            self.hp > 0
                && self.is_riding()
                && !self.grabbed()
                && self.free_square(p)
                && !self.deep(p)
                && self.map.step_cost(self.player, p, self.distance).is_some(),
            "no safe dismount here"
        );
        self.wait_after_dismount(self.elapsed_moves);
        self.clear_mech_mode();
        self.release_mount();
        self.change_riding(p);
        Ok(())
    }

    fn change_riding(&mut self, at: Point) {
        self.drop_furniture_grip();
        self.clear_action_feedback();
        self.reset_aim();
        self.running = false;
        self.mobility.as_mut().expect("mount rules").posture = Posture::Standing;
        let load = self.load();
        let speed = self.speed_with_load(load);
        let departure = self.player;
        self.arrive(at);
        // Mounting and dismounting advance as Waited, without a
        // footstep. Keep the live scent field in sync with a reload.
        self.rider_scent(departure);
        let cost = MOVES_PER_TURN.saturating_add(self.trap_delay());
        self.advance_clock(
            Outcome::Waited,
            cost,
            super::movement::elapsed_at_speed(cost, speed),
            load,
        );
    }
}
