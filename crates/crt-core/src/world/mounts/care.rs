//! BN pet food and actual tack share a creature's lifetime. A native tack
//! slot stays in its immutable inventory until the first successful removal.
//! Any later saddle is a regular stored item with its original physical id.
use super::{Direction, Fingerprint, Monster, Outcome, StartingItem, World, MOVES_PER_TURN};
use crate::{ItemDefinition, ItemInstance};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const DAY: u64 = 86_400 * MOVES_PER_TURN as u64;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Care {
    // A past deadline still records permanent friendship after feeding.
    fed_until: u64,
    pub(in crate::world) tack: Option<u64>,
    pub(in crate::world) tack_removed: bool,
}

impl Care {
    /// The time inside a carrier does not use up a meal.
    pub(in crate::world) fn postpone(&mut self, caught: u64, by: u64) {
        if self.fed_until > caught {
            self.fed_until = self.fed_until.saturating_add(by);
        }
    }
}

/// A view of this animal for the current survivor. Food and tack are
/// selected in physical placement order, just as in the action itself.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct AnimalCare {
    pub tame: bool,
    pub well_fed_seconds: u64,
    pub weight_mg: u64,
    pub capacity_mg: u64,
    pub too_small: bool,
    pub food_id: Option<u64>,
    pub can_feed: bool,
    pub tack_id: Option<u64>,
    pub removable: bool,
}

impl Monster<'_> {
    /// Losing allegiance leaves any physical tack on the creature, so
    /// killing it later can still release exactly one copy of the item.
    pub(in crate::world) fn forget_feeding(&mut self) {
        if let Some(care) = &mut self.timers.care {
            care.fed_until = 0;
            if *care == Care::default() {
                self.timers.care = None;
            }
        }
    }
    pub(in crate::world) fn tamed_by_feeding(&self) -> bool {
        self.timers.care.is_some_and(|care| care.fed_until != 0)
    }

    pub(super) fn can_tame(&self) -> bool {
        self.summon.is_none()
            && self
                .definition
                .is_some_and(|def| def.animal_mount() && !def.petfood.food.is_empty())
    }

    pub(super) fn native_tack(&self) -> Option<&StartingItem> {
        let native = self.native.as_ref()?;
        native.items.get(native.tack_index?)
    }

    pub(in crate::world) fn accept_food(&mut self, now: u64) {
        if let Some(training) = &mut self.timers.pet_training {
            training.consumed_meal = false;
        }
        self.timers.friendly_until = None;
        self.timers.care.get_or_insert_with(Care::default).fed_until = now.saturating_add(DAY);
        self.last_seen = None;
        self.timers.release_grip();
    }

    /// True during the first minute after a pet accepted food or was tamed,
    /// so it does not immediately stroll away during feeding.
    pub(in crate::world) fn recently_fed(&self, now: u64) -> bool {
        let Some(fed_until) = self.timers.care.map(|c| c.fed_until) else {
            return false;
        };
        let fed_at = fed_until.saturating_sub(DAY);
        fed_until > now && now.saturating_sub(fed_at) < 60 * u64::from(MOVES_PER_TURN)
    }

    pub(in crate::world) fn well_fed_until(&self) -> u64 {
        if self.timers.pet_training.is_some_and(|t| t.consumed_meal) {
            return 0;
        }
        let native = self
            .native
            .as_ref()
            .and_then(|n| n.well_fed)
            .unwrap_or_default();
        // The imported time stood still inside a carrier.
        let native = match u64::from(native) * u64::from(MOVES_PER_TURN) {
            0 => 0,
            end => end + self.timers.held,
        };
        self.timers.care.unwrap_or_default().fed_until.max(native)
    }
}

fn tack(def: &ItemDefinition) -> bool {
    def.flags.contains("TACK") && !def.count_by_charges
}

fn food(def: &ItemDefinition) -> bool {
    def.kind == "COMESTIBLE" && def.use_actions.contains("PETFOOD") && !def.petfood.is_empty()
}

impl World<'_> {
    pub fn enable_animal_care(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && !self.animal_care_enabled(),
            "animal care requires a new campaign"
        );
        let data = self.map.catalog();
        let mut hash = Fingerprint::new();
        for def in data.monster_definitions().filter(|def| def.animal_mount()) {
            hash.record(&(&def.id, &def.petfood))?;
        }
        for def in data.item_definitions().filter(|def| food(def) || tack(def)) {
            hash.record(&(
                &def.id,
                &def.petfood,
                food(def),
                tack(def),
                def.weight_mg,
                def.default_charges,
            ))?;
        }
        self.mounts.as_mut().context("animal mounts disabled")?.care = Some(hash.finish());
        Ok(())
    }

    pub fn animal_care_enabled(&self) -> bool {
        self.mounts.is_some_and(|m| m.care.is_some())
    }

    fn animal_supply(&self, suitable: impl Fn(&ItemDefinition) -> bool) -> Option<ItemInstance> {
        self.instances().find(|item| {
            item.position.is_none()
                && !item.equipped
                && item.count == 1
                && self.conjured_seconds(item.id).is_none()
                && self.item_definition(item.kind).is_some_and(&suitable)
        })
    }

    pub fn animal_care(&self, m: &Monster) -> Option<AnimalCare> {
        if !self.animal_care_enabled()
            || !(m.can_tame() || m.is_animal_mount())
            || !self.can_see(m.position)
        {
            return None;
        }
        let def = m.definition?;
        let diet = &def.petfood;
        let care = m.timers.care.unwrap_or_default();
        let food_id = self
            .animal_supply(|d| food(d) && !d.petfood.is_disjoint(&diet.food))
            .map(|it| it.id);
        let can_feed = food_id.is_some()
            && !self.has_mutation("PROF_FERAL")
            && diet
                .tamer_traits
                .iter()
                .all(|group| group.iter().any(|id| self.has_mutation(id)))
            && i32::from(self.skill(diet.tame_skill.as_deref().unwrap_or("survival")))
                >= diet.tame_min_skill;
        let tack_id = if m.saddled() {
            care.tack
        } else {
            self.animal_supply(tack).map(|item| item.id)
        };
        Some(AnimalCare {
            tame: m.is_animal_mount(),
            well_fed_seconds: m
                .well_fed_until()
                .saturating_sub(self.elapsed_moves)
                .div_ceil(u64::from(MOVES_PER_TURN)),
            weight_mg: self.riding_weight(m),
            capacity_mg: def.capacity(),
            too_small: def.combat.size_penalty >= self.rider_size().0,
            food_id,
            can_feed,
            tack_id,
            removable: m.saddled()
                && (care.tack.is_some() || (!care.tack_removed && m.native_tack().is_some())),
        })
    }

    /// iuse::petfood spends one second and refreshes the well_fed timer.
    /// The food never enters the survivor's stomach.
    pub fn feed_animal(&mut self, dir: Direction) -> Result<()> {
        let index = self.adjacent_animal(dir)?;
        let info = self
            .animal_care(&self.zombies[index])
            .context("not a riding animal")?;
        let id = info.food_id.context("no matching pet food")?;
        ensure!(info.can_feed, "animal will not accept food");
        if self.native_pet_feeding_enabled() {
            return self.feed_pet(dir, id, false).map(|_| ());
        }
        let load = self.load();
        let speed = self.speed_with_load(load);
        self.zombies[index].accept_food(self.elapsed_moves);
        self.consume_pet_food(id);
        self.clear_action_feedback();
        self.reset_aim();
        self.advance_clock(
            Outcome::Waited,
            MOVES_PER_TURN,
            super::super::movement::elapsed_at_speed(MOVES_PER_TURN, speed),
            load,
        );
        Ok(())
    }

    /// monexamine requires Survival 1 only for putting tack on. Never turn
    /// a legacy saddled effect without a physical item into free equipment.
    pub fn toggle_animal_tack(&mut self, dir: Direction) -> Result<()> {
        let index = self.adjacent_animal(dir)?;
        let m = &self.zombies[index];
        ensure!(
            self.animal_care_enabled() && m.is_animal_mount(),
            "not a tame riding animal"
        );
        let mut care = m.timers.care.unwrap_or_default();
        if m.saddled() {
            // Pickup can fail due to bulk, weight or a blocked tile. Commit
            // both inventories only after a real pickup succeeds.
            let mut next = self.clone();
            if let Some(id) = care.tack.take() {
                next.retrieve_cargo(id)?;
            } else {
                let item = m.native_tack().context("no physical saddle")?;
                let ids = next.place_bn_stack(self.player, std::slice::from_ref(item))?;
                ensure!(
                    ids.len() == 1 && matches!(next.pickup(ids[0]), Outcome::PickedUp(_)),
                    "cannot carry saddle"
                );
                care.tack_removed = true;
            }
            *self = next;
        } else {
            ensure!(self.skill("survival") >= 1, "Survival 1 required");
            let item = self.animal_supply(tack).context("no carried tack")?;
            self.store_cargo(item.id)?;
            care.tack = Some(item.id);
        }
        self.zombies[index].timers.care = (care != Care::default()).then_some(care);
        self.clear_action_feedback();
        self.reset_aim();
        Ok(())
    }

    /// Include each saddle in the same ownership check as parked vehicle
    /// compartments, companions and items stored on other floors.
    pub(in crate::world) fn validate_animal_care(&self, cargo: &mut BTreeSet<u64>) -> Result<()> {
        for m in self
            .zombies
            .iter()
            .chain(self.zones.parked.values().flat_map(|z| &z.monsters))
            .chain(self.contained_creatures())
        {
            let Some(care) = m.timers.care else { continue };
            ensure!(
                care != Care::default()
                    && m.summon.is_none()
                    && (self.animal_care_enabled()
                        && (m.is_animal_mount()
                            || care.fed_until == 0
                                && self.fungal_monsters_enabled()
                                && m.definition.is_some_and(
                                    |d| d.species.contains("FUNGUS") && d.animal_mount()
                                ))
                        || self.native_pet_feeding_enabled()
                            && care.tack.is_none()
                            && !care.tack_removed)
                    && (care.fed_until == 0
                        || ((m.can_tame()
                            || self.native_pet_feeding_enabled() && m.can_accept_pet_food())
                            && (DAY..self.elapsed_moves.saturating_add(DAY))
                                .contains(&care.fed_until)))
                    && (!care.tack_removed || m.native_tack().is_some()),
                "invalid animal care"
            );
            if let Some(id) = care.tack {
                let item = self.cargo_item(id).context("missing animal tack")?;
                let original = m
                    .native
                    .as_ref()
                    .and_then(|n| n.pet)
                    .is_some_and(|p| p.saddled)
                    || m.native_tack().is_some();
                ensure!(
                    cargo.insert(id)
                        && (care.tack_removed || !original)
                        && item.count == 1
                        && self.item_definition(item.kind).is_some_and(tack),
                    "invalid animal tack"
                );
            }
        }
        Ok(())
    }
}
