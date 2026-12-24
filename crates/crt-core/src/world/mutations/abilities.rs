//! Powered branches remain distinct from acquired traits. The activation
//! timestamp fixes every upkeep boundary even across partial turns and saves.
use super::{Catalog, Mutations, World};
use crate::{
    BodyPart, DamageType, DamageUnit, FieldKind, MutationAction, MutationPower, Outcome, SpawnKind,
    MOVES_PER_TURN,
};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeMap;

const TURN: u64 = MOVES_PER_TURN as u64;

/// The first payment at or after `from` of a power that pays at `due` and
/// then every `period` turns.
fn next_due(due: u64, from: u64, period: u64) -> u64 {
    due + from.saturating_sub(due).div_ceil(period) * period
}

impl Mutations {
    pub(super) fn validate_powers(
        &self,
        data: &Catalog,
        initial: &Self,
        elapsed: u64,
    ) -> Result<()> {
        ensure!(
            self.powered.is_some() == initial.powered.is_some(),
            "changed active mutation mode"
        );
        if let Some(on) = &self.powered {
            for (id, &since) in on {
                ensure!(
                    since <= elapsed
                        && self.active.contains(id)
                        && data
                            .mutation(id)
                            .and_then(|m| m.power.as_ref())
                            .is_some_and(MutationPower::toggle),
                    "invalid powered mutation {id}"
                );
            }
        }
        Ok(())
    }
}

impl<'a> World<'a> {
    /// Grant compatible starter traits before spending a turn. An ability
    /// already acquired in BN remains purifiable when listed again.
    pub fn add_starting_powers<'b>(
        &mut self,
        ids: impl IntoIterator<Item = &'b str>,
    ) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && self.hp > 0 && !self.mutation_progression(),
            "starting powers require a new survivor"
        );
        let data = self.map.catalog();
        let mut next = self.mutations.clone().context("mutation rules disabled")?;
        for id in ids {
            let branch = data
                .mutation(id)
                .filter(|m| m.power.is_some())
                .with_context(|| format!("missing power {id}"))?;
            if next.active.contains(id) {
                continue;
            }
            ensure!(
                next.base
                    .iter()
                    .chain(&next.imported)
                    .filter_map(|name| data.mutation(name))
                    .all(|other| {
                        other.id != id
                            && !other.changes_to.contains(id)
                            && !branch.changes_to.contains(&other.id)
                            && !other.cancels.contains(id)
                            && !branch.cancels.contains(&other.id)
                            && other.types.is_disjoint(&branch.types)
                    }),
                "conflicting mutation {id}"
            );
            next.base.insert(id.to_owned());
        }
        next.rebuild(data)?;
        self.mutations = Some(next);
        self.resize_reserve();
        self.invalidate_visibility();
        self.observe();
        Ok(())
    }

    pub fn enable_mutation_powers(&mut self) -> Result<()> {
        let data = self.map.catalog();
        ensure!(
            self.mutation_progression()
                && self.elapsed_moves == 0
                && self.hp > 0
                && !self.mutation_powers_enabled(),
            "powers require a new survivor with mutation progression"
        );
        let state = self.mutations.as_mut().expect("enabled");
        state.rules = data.mutation_power_hash()?;
        // What a BN save left on goes on from the first turn.
        let web = self.environment.is_some();
        state.powered = Some(
            state
                .resumed
                .keys()
                .filter(|id| web || id.as_str() != "WEB_WEAVER")
                .map(|id| (id.clone(), 0))
                .collect(),
        );
        self.invalidate_visibility();
        self.observe();
        Ok(())
    }
    /// Keep what a BN save left switched on. The powers with upkeep wait for
    /// [`World::enable_mutation_powers`].
    pub(in crate::world) fn import_powers(&mut self, powers: &BTreeMap<String, u32>) -> Result<()> {
        if powers.is_empty() {
            return Ok(());
        }
        let data = self.map.catalog();
        let state = self.mutations.as_mut().context("mutation rules disabled")?;
        for (id, &charge) in powers {
            // The trait may have been left out of the import.
            if !state.active.contains(id) {
                continue;
            }
            match data.mutation(id).and_then(|m| m.power.as_ref()) {
                Some(power) if power.toggle() => {
                    let last = u64::from(power.cost.time).saturating_sub(1);
                    state
                        .resumed
                        .insert(id.clone(), u64::from(charge).min(last) + 1);
                }
                _ => state.body_powers.resume(id),
            }
        }
        Ok(())
    }
    pub fn mutation_powers_enabled(&self) -> bool {
        self.mutations.as_ref().is_some_and(|s| s.powered.is_some())
    }
    pub fn mutation_powers(&self) -> impl Iterator<Item = (&'a str, &'a MutationPower)> + '_ {
        self.mutations()
            .filter(move |_| self.mutation_powers_enabled())
            .filter_map(|m| Some((m.id.as_str(), m.power.as_ref()?)))
    }
    fn mutation_power(&self, id: &str) -> Option<&'a MutationPower> {
        if !self.mutation_powers_enabled() || !self.has_mutation(id) {
            return None;
        }
        self.map.catalog().mutation(id)?.power.as_ref()
    }
    fn powered_since(&self, id: &str) -> Option<u64> {
        self.mutations.as_ref()?.powered.as_ref()?.get(id).copied()
    }
    pub fn mutation_powered(&self, id: &str) -> bool {
        self.powered_since(id).is_some()
    }
    /// Moves left until the next maintenance tick. Turning a power off
    /// discards this interval and turning it back on pays the initial cost.
    pub fn mutation_upkeep_in(&self, id: &str) -> Option<u64> {
        let since = self.powered_since(id)?;
        let interval = u64::from(self.mutation_power(id)?.cost.time);
        if interval == 0 {
            return None;
        }
        let now = self.elapsed_moves / TURN;
        let next = match self.mutations.as_ref()?.resumed.get(id) {
            Some(&due) => next_due(due, now + 1, interval),
            None => now + interval - (now - since / TURN) % interval,
        };
        Some((next - now) * TURN - self.elapsed_moves % TURN)
    }
    fn can_power(&self, power: &MutationPower) -> bool {
        let c = &power.cost;
        let Some(n) = self.needs() else { return false };
        (!c.hunger || (n.stored_kcal >= n.healthy_kcal / 2 && n.stored_kcal > power.kcal()))
            && (!c.thirst || n.thirst < 480)
            && (!c.fatigue || n.fatigue < 575)
            && (!c.stamina
                || self
                    .survivor
                    .is_some_and(|s| s.stamina > 1000 && s.stamina >= u32::from(c.cost)))
    }
    pub fn mutation_use_cost(&self, id: &str) -> Option<u32> {
        let power = self.mutation_power(id)?;
        if self.hp == 0 {
            return None;
        }
        if self.mutation_powered(id) {
            return Some(0);
        }
        if !self.can_power(power) {
            return None;
        }
        let ready = match &power.action {
            MutationAction::Web | MutationAction::Bloom => {
                self.environment.is_some() && self.boarded_vehicle().is_none()
            }
            MutationAction::Shell { storage, .. } => {
                let load = self.load();
                self.boarded_vehicle().is_none()
                    && !self.is_riding()
                    && !self.swimming()
                    && (!self.manual_pickup()
                        || load.volume_ml <= load.storage_ml.saturating_sub(*storage))
            }
            MutationAction::Vomit => self
                .needs()
                .is_some_and(|n| n.stomach_kcal > 0 || n.thirst < 0),
            MutationAction::Produce(item) => {
                self.can_drop_at(self.player)
                    && self.map.catalog().spawn_enabled(SpawnKind::Item, item)
                    && self
                        .map
                        .catalog()
                        .item_definition(item)
                        .is_some_and(|d| !d.liquid)
            }
            _ => true,
        };
        ready.then(|| {
            if power.moves() == 0 {
                0
            } else {
                self.elapsed_cost(power.moves())
            }
        })
    }
    pub fn use_mutation(&mut self, id: &str) -> Result<()> {
        let moves = self.mutation_use_cost(id).context("mutation unavailable")?;
        let power = self.mutation_power(id).expect("checked mutation");
        let mut next = self.clone();
        next.clear_action_feedback();
        next.reset_aim();
        if next.mutation_powered(id) {
            next.switch_mutation(id, false);
        } else {
            next.pay_mutation(power, false);
            if power.toggle() {
                next.switch_mutation(id, true)
            }
            match &power.action {
                MutationAction::Shell { .. } => next.running = false,
                MutationAction::Web => next.add_field(next.player, FieldKind::Web, 1)?,
                MutationAction::Bloom => next.mutation_bloom(),
                MutationAction::Vomit => {
                    next.needs.as_mut().expect("enabled").vomit();
                    next.vomit_drugs();
                }
                MutationAction::Produce(item) => {
                    let mut ids = Vec::new();
                    next.make_product(item, 1, next.player, None, &mut ids)?;
                    for id in ids {
                        if matches!(next.pickup_preview(id), Outcome::PickedUp(_)) {
                            next.pickup(id);
                        }
                    }
                }
                _ => {}
            }
        }
        next.invalidate_visibility();
        if moves > 0 && next.hp > 0 {
            next.advance_time(moves)?
        }
        next.observe();
        #[cfg(feature = "lua")]
        next.lua_mutation_used(id, power.toggle());
        *self = next;
        Ok(())
    }
    fn switch_mutation(&mut self, id: &str, on: bool) {
        let state = self.mutations.as_mut().expect("enabled");
        // A switch starts a new interval.
        state.resumed.remove(id);
        let powers = state.powered.as_mut().expect("enabled");
        if on {
            powers.insert(id.into(), self.elapsed_moves);
        } else {
            powers.remove(id);
        }
        self.invalidate_visibility();
    }
    fn pay_mutation(&mut self, power: &MutationPower, maintenance: bool) {
        let c = &power.cost;
        let cost = i32::from(c.cost);
        let kcal = if maintenance {
            power.upkeep_kcal()
        } else {
            power.kcal()
        };
        let n = self.needs.as_mut().expect("needs enabled");
        n.charge_needs(
            kcal,
            if c.thirst { cost } else { 0 },
            if c.fatigue { cost } else { 0 },
        );
        if n.death.is_some() {
            self.die_from_needs()
        }
        if !maintenance && c.stamina {
            let s = self.survivor.as_mut().expect("survivor");
            s.stamina = s.stamina.saturating_sub(u32::from(c.cost));
        }
    }
    pub(in crate::world) fn advance_mutation_powers(&mut self, start: u64) {
        let Some(on) = self
            .mutations
            .as_ref()
            .and_then(|s| s.powered.as_ref())
            .filter(|on| !on.is_empty())
        else {
            return;
        };
        let end = self.elapsed_moves / TURN;
        let first = start / TURN + 1;
        if first > end {
            return;
        }
        let active: Vec<_> = on.iter().map(|(id, t)| (id.clone(), *t / TURN)).collect();
        for (id, since) in active {
            if self.hp == 0 {
                break;
            }
            let power = self.mutation_power(&id).expect("validated power");
            let period = u64::from(power.cost.time);
            let mut last = end;
            if period > 0 {
                let resumed = self.mutations.as_ref().and_then(|s| s.resumed.get(&id));
                let mut due = match resumed {
                    Some(&due) => next_due(due, first, period),
                    None => first + (period - (first - since) % period) % period,
                };
                while due <= end {
                    if self.can_power(power) {
                        self.pay_mutation(power, true)
                    }
                    if self.hp == 0 || !self.can_power(power) {
                        self.switch_mutation(&id, false);
                        last = due - 1;
                        break;
                    }
                    due += period;
                }
            }
            if last < first || self.hp == 0 {
                continue;
            }
            match power.action {
                MutationAction::Web if self.boarded_vehicle().is_none() => {
                    self.weave_web((last - first + 1).min(3) as u8);
                }
                MutationAction::Wings(_) => {
                    // Only noises from the last three turns can still be heard.
                    for turn in first.max(last.saturating_sub(2))..=last {
                        self.noise(self.player, 60, turn * TURN)
                    }
                }
                _ => {}
            }
        }
    }
    pub(in crate::world) fn mutation_light(&self) -> u16 {
        if !self.mutation_powers_enabled() {
            return 0;
        }
        self.mutation_powers()
            .filter_map(|(id, p)| match p.action {
                MutationAction::Light(n) if self.mutation_powered(id) => Some(n),
                _ => None,
            })
            .max()
            .unwrap_or(0)
    }
    pub(in crate::world) fn wing_rate(&self) -> f32 {
        if self.mutation_powered("WINGS_INSECT") {
            if let Some(MutationAction::Wings(factor)) =
                self.mutation_power("WINGS_INSECT").map(|p| &p.action)
            {
                return *factor;
            }
        }
        1.
    }
    pub(in crate::world) fn shell_storage(&self) -> u64 {
        if self.mutation_powered("SHELL2") {
            return 0;
        }
        match self.mutation_power("SHELL2").map(|p| &p.action) {
            Some(MutationAction::Shell { storage, .. }) => *storage,
            _ => 0,
        }
    }
    pub(in crate::world) fn shell_protect(
        &self,
        part: BodyPart,
        unit: &mut DamageUnit,
        percent: u16,
    ) {
        let Some(MutationAction::Shell {
            bash, cut, bullet, ..
        }) = self.mutation_power("SHELL2").map(|p| &p.action)
        else {
            return;
        };
        if part != BodyPart::Torso && !self.mutation_powered("SHELL2") {
            return;
        }
        let resistance = match unit.kind {
            DamageType::Bash => u32::from(*bash),
            DamageType::Cut => u32::from(*cut),
            DamageType::Stab => u32::from(*cut) * 4 / 5,
            DamageType::Bullet => u32::from(*bullet),
            _ => return,
        };
        unit.mitigate(resistance * u32::from(percent) / 100);
    }
}
