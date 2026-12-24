//! The BN save owns the original gear, stats and loot rolls. Keep an
//! immutable copy for release without serializing any of them in a trip.
use super::{CatTrip, World, CATS};
use crate::{
    character::StartingItem,
    fingerprint::Fingerprint,
    world::{
        bn_save::monsters::NativeMonster,
        community::{NativeTarget, QuestStatus},
        tactics::Timers,
    },
    Catalog, Item, Monster, Point, ZombieStats,
};
use anyhow::{ensure, Context, Result};
use std::{collections::BTreeMap, sync::Arc};

pub(in crate::world::community) type OriginalCats = BTreeMap<(i32, [i32; 3]), OriginalCat>;

#[derive(Clone, Debug)]
pub(in crate::world::community) struct OriginalCat {
    pub(super) initial: Option<Box<CatTrip>>,
    pub(super) zone: String,
    pub(super) carried_mg: u64,
    pub(super) slot: usize,
    native: Arc<NativeMonster>,
    stats: ZombieStats,
    loot: Vec<(Item, u16)>,
    held: Vec<(Item, u16)>,
}

impl OriginalCat {
    pub(super) fn read(
        m: &Monster<'_>,
        zone: &str,
        world: &World<'_>,
        hash: &mut Fingerprint,
    ) -> Result<Self> {
        let data = world.map.catalog();
        let native = m.native.as_ref().context("missing original cat identity")?;
        let carried_mg = native.carried_weight(world)?;
        hash.record(&(zone, m.spawn_index, native.as_ref(), m.stats, m.hp))?;
        for draw in [&m.loot, &m.held] {
            hash.record(&draw.len())?;
            for &(item, n) in draw {
                hash.record(&(data.item_id(item), n))?;
            }
        }
        Ok(Self {
            initial: None,
            carried_mg,
            zone: zone.into(),
            slot: m.spawn_index,
            native: native.clone(),
            stats: m.stats,
            loot: m.loot.clone(),
            held: m.held.clone(),
        })
    }

    pub(super) fn actor<'a>(&self, data: &'a Catalog, at: Point) -> Result<Monster<'a>> {
        let def = data
            .monster_definition("mon_cat")
            .context("missing cat definition")?;
        let mut cat = Monster::from_definition(self.slot, at, def);
        cat.stats = self.stats;
        cat.native = Some(self.native.clone());
        cat.loot.clone_from(&self.loot);
        cat.held.clone_from(&self.held);
        Ok(cat)
    }
}

pub(super) fn portable(timers: &Timers) -> bool {
    #[cfg(feature = "lua")]
    if timers.lua.is_some() {
        return false;
    }
    timers.webbed == 0
        && timers.care.is_none()
        && timers.leash.is_none()
        && timers.bag.is_none()
        && timers.pet_armor.is_none()
        && timers.pet_bond.is_none()
        && timers.pet_play.is_none()
        && timers.pet_training.is_none()
        && timers.mount_wait.is_none()
        && timers.stash_wait.is_none()
        && !timers.disarmed
        && !timers.docile
}

impl World<'_> {
    /// What the registered cats of the BN save carry, also those in a cage.
    pub(in crate::world) fn original_cat_items(&self) -> impl Iterator<Item = &StartingItem> {
        let cats = self
            .community
            .iter()
            .filter_map(|c| c.original_cats.as_ref());
        cats.flat_map(|cats| cats.values())
            .flat_map(|cat| &cat.native.items)
    }

    /// Register only the living cats assigned to an existing BN quest.
    /// Newly offered litters continue to use their generated wave records.
    pub fn enable_native_cat_carriers(&mut self) -> Result<()> {
        let c = self.community.as_ref().context("community disabled")?;
        let events = c.state.events.as_ref().context("mission events disabled")?;
        ensure!(
            self.elapsed_moves == 0
                && events.history.is_empty()
                && events.city_rules.is_some()
                && events.cat_rules.is_none()
                && self.lifecycle_enabled()
                && self.advanced_tactics_enabled(),
            "cat carriers require a new native campaign"
        );
        let mut cats = BTreeMap::new();
        let mut hash = Fingerprint::new();
        for zone in self.visited_zones() {
            let actors = if zone == self.active_zone() {
                self.monsters()
            } else {
                &self.zones.parked[zone].monsters
            };
            for m in actors.iter().filter(|m| m.kind.id() == "mon_cat") {
                let Some(native) = &m.native else { continue };
                let Some((uid, origin)) = native.mission else {
                    continue;
                };
                let Some(NativeTarget::Animal(origins)) = c.target_in(&c.state, uid) else {
                    continue;
                };
                if !origins.contains(&origin)
                    || !self.npcs().flat_map(|n| n.quests()).any(|q| {
                        q.id == CATS && q.status == QuestStatus::Active && q.native_uid == Some(uid)
                    })
                {
                    continue;
                }
                let cat = OriginalCat::read(m, zone, self, &mut hash)?;
                ensure!(
                    cats.insert((uid, origin), cat).is_none(),
                    "duplicate original cat"
                );
            }
        }
        let c = self.community.as_mut().expect("validated campaign");
        c.original_cats = Some(Arc::new(cats));
        c.state.events.as_mut().expect("enabled").cat_rules = Some(hash.finish());
        Ok(())
    }

    pub(super) fn check_cat_timers(
        &self,
        trip: &CatTrip,
        source: &Self,
        m: &Monster<'_>,
    ) -> Result<()> {
        let enabled = self
            .community
            .as_ref()
            .is_some_and(|c| c.original_cats.is_some());
        ensure!(trip.timers.is_some() == enabled, "invalid carrier rules");
        if let Some(timers) = &trip.timers {
            ensure!(portable(timers), "invalid captured cat state");
            timers.validate(
                m.definition,
                trip.caught_at,
                self.monster_tactics_enabled(),
                self.advanced_tactics_enabled(),
                self.combat_effects_enabled(),
                &source.map,
            )?;
            // A carrier cannot retain a grip or rally point on a previous map.
            let mut check = m.clone();
            check.timers = timers.clone();
            self.validate_pet_orders(&check)?;
            self.validate_burning_caught(&check, trip.caught_at)?;
            timers
                .state
                .validate(self, &source.map, &check, trip.caught_at)?;
            // The cage stores timers only. A positive balance from before
            // capture cannot coexist with a later unpaid step.
            check.credit = 0;
            // The dead have no species yet when a load reads the cages.
            self.validate_move_balance(&check, self.ended_lives())?;
            self.validate_gun_clocks(&check, self.elapsed_moves)?;
            check.clear_pursuit();
            ensure!(&check.timers == timers, "invalid captured pursuit");
            let def = m.definition.context("missing cat definition")?;
            for (&attack, _) in def.tactics.available(true, self.combat_effects_enabled()) {
                ensure!(
                    check.special_ready_at(attack) >= m.special_ready_at(attack),
                    "shortened original attack clock"
                );
            }
        }
        Ok(())
    }
}
