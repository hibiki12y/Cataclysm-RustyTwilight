//! A contained animal has no map spawn in the BN file. Give it one
//! regeneration slot on the initial inventory's map. A release elsewhere
//! then uses the same visitor table as a cat caught during play.
use super::{
    originals::{portable, OriginalCat},
    CatTrip, State, World, CAGE, CATS,
};
use crate::{
    fingerprint::Fingerprint,
    world::community::{NativeTarget, QuestStatus},
    Monster,
};
use anyhow::{ensure, Context, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

// Leave ordinary spawns, all current packs and horde waves disjoint.
const END: usize = super::super::FIRST;
const START: usize = END - 16_384;

impl<'a> World<'a> {
    /// Return the mission and HP for an occupied physical cage. An empty
    /// lookalike in the same inventory never inherits its contents.
    pub fn caged_cat(&self, instance: u64) -> Option<(i32, u16)> {
        let state = &self.community.as_ref()?.state;
        state.events.as_ref()?.contained_rules?;
        state.cat_trips.iter().find_map(|(&uid, trip)| {
            (trip.cage == instance && trip.released.is_none()).then_some((uid, trip.hp))
        })
    }

    /// Batch mass is the shell plus the actual occupant of each physical
    /// item in the batch. Its exterior volume is unaffected.
    pub(in crate::world) fn carried_cat_weight(&self, first: u64, count: u16) -> u64 {
        if !self.items.profile_cages.is_empty() {
            return self
                .items
                .profile_cages
                .values()
                .filter(|pending| {
                    pending
                        .instance
                        .is_some_and(|id| id >= first && id - first < u64::from(count))
                })
                .fold(0u64, |total, pending| {
                    total.saturating_add(pending.weight_mg)
                });
        }
        let Some(c) = &self.community else { return 0 };
        if !c
            .state
            .events
            .as_ref()
            .is_some_and(|e| e.contained_rules.is_some())
        {
            return 0;
        }
        c.state
            .cat_trips
            .iter()
            .filter(|(_, t)| {
                t.released.is_none() && t.cage >= first && t.cage - first < u64::from(count)
            })
            .fold(0u64, |total, (&uid, t)| {
                total.saturating_add(self.cat_weight(uid, t.origin))
            })
    }

    fn cat_weight(&self, uid: i32, origin: [i32; 3]) -> u64 {
        let body = self
            .map
            .catalog()
            .monster_definition("mon_cat")
            .map_or(0, |d| d.life.weight_mg);
        let gear = self
            .community
            .as_ref()
            .and_then(|c| c.original_cats.as_ref())
            .and_then(|cats| cats.get(&(uid, origin)))
            .map_or(0, |cat| cat.carried_mg);
        body.saturating_add(gear)
    }

    /// Filling a wielded cage can make it two-handed. A spare in the
    /// pack is still an eligible carrier even with a shield equipped.
    pub(super) fn empty_cat_carrier(&self, uid: i32, origin: [i32; 3]) -> Option<u64> {
        let weigh = self
            .community
            .as_ref()?
            .state
            .events
            .as_ref()?
            .contained_rules
            .is_some();
        self.instances()
            .find(|i| {
                i.position.is_none()
                    && self.item_id(i.kind) == CAGE
                    && self.conjuration(i.id).is_none()
                    && !self.occupied_carrier(i.id)
                    && (!weigh
                        || self.weapon_instance() != Some(i.id)
                        || !self.hands_restricted()
                        || !self.needs_two_hands(
                            *i,
                            self.dimensions(*i)
                                .0
                                .saturating_add(self.cat_weight(uid, origin)),
                        ))
            })
            .map(|i| i.id)
    }

    /// Validate the whole manifest before changing either the initial
    /// roster or the inventory. Refuse unsupported payloads explicitly.
    pub(in crate::world) fn enable_imported_cat_carriers(
        &mut self,
        mut captured: Vec<(u64, Monster<'a>)>,
    ) -> Result<()> {
        let c = self.community.as_ref().context("community disabled")?;
        let events = c.state.events.as_ref().context("mission events disabled")?;
        let originals = c.original_cats.as_ref().context("cat carriers disabled")?;
        ensure!(
            self.elapsed_moves == 0
                && c.state.cat_trips.is_empty()
                && events.contained_rules.is_none()
                && captured.len() <= END - START,
            "import contained cats once before playing"
        );
        captured.sort_unstable_by_key(|(id, _)| *id);
        let mut items = BTreeSet::new();
        let mut trips = BTreeMap::new();
        let mut register = BTreeMap::new();
        let mut hash = Fingerprint::new();
        for (index, (cage, mut m)) in captured.into_iter().enumerate() {
            ensure!(
                items.insert(cage)
                    // Overflow from the initial outfit can land at the
                    // survivor's feet. Only the exact profile item qualifies.
                    && self.instance(cage).is_some_and(|i| {
                        (i.position.is_none() || self.items.profile_cages.values().any(|pending| pending.instance == Some(cage)))
                            && i.count == 1
                            && self.item_id(i.kind) == CAGE
                    })
                    && self.conjuration(cage).is_none(),
                "invalid occupied BN chicken cage"
            );
            ensure!(
                m.kind.id() == "mon_cat"
                    && m.definition.is_some_and(|d| d.id == "mon_cat")
                    && (1..=m.stats.hp).contains(&m.hp)
                    && m.summon.is_none()
                    && m.mission_pet.is_none()
                    && m.spell_effects.is_empty()
                    && m.bleeding == 0
                    && m.bleed_seconds == 0
                    && portable(&m.timers),
                "unsupported contained BN creature or condition"
            );
            let (uid, origin) = m
                .native
                .as_ref()
                .and_then(|n| n.mission)
                .context("contained cat has no BN mission")?;
            ensure!(
                !originals.contains_key(&(uid, origin))
                    && matches!(c.target_in(&c.state, uid), Some(NativeTarget::Animal(origins))
                        if origins.iter().filter(|&&at| at == origin).count() == 1)
                    && self
                        .npcs()
                        .flat_map(|n| n.quests())
                        .any(|q| q.native_uid == Some(uid)
                            && q.status == QuestStatus::Active
                            && q.id == CATS
                            && q.accepted_at == Some(0)),
                "unassigned or duplicate contained BN cat"
            );
            m.spawn_index = START + index;
            m.clear_pursuit();
            let trip = CatTrip {
                slot: m.spawn_index,
                origin,
                cage,
                hp: m.hp,
                caught_at: 0,
                released: None,
                timers: Some(m.timers.clone()),
            };
            self.check_cat_timers(&trip, self, &m)?;
            let mut cat = OriginalCat::read(&m, self.active_zone(), self, &mut hash)?;
            hash.record(&(uid, &trip))?;
            cat.initial = Some(Box::new(trip.clone()));
            ensure!(
                trips.insert(uid, trip).is_none(),
                "multiple occupied cages for one BN mission"
            );
            register.insert((uid, origin), cat);
        }
        let c = self.community.as_mut().expect("validated campaign");
        Arc::make_mut(c.original_cats.as_mut().expect("enabled")).extend(register);
        c.state.cat_trips = trips;
        c.state.events.as_mut().expect("enabled").contained_rules = Some(hash.finish());
        Ok(())
    }

    /// Recreate the inventory's initial animals before subtracting held
    /// cats and replaying migrations. Only the release may change over time.
    pub(in crate::world::community::events::horde) fn restore_initial_cats(
        &self,
        saved: &State,
        zones: &mut BTreeMap<&str, Self>,
    ) -> Result<usize> {
        let Some(cats) = self
            .community
            .as_ref()
            .and_then(|c| c.original_cats.as_deref())
        else {
            return Ok(0);
        };
        let mut count = 0;
        for (&(uid, _), cat) in cats {
            let Some(initial) = &cat.initial else {
                continue;
            };
            let trip = saved
                .cat_trips
                .get(&uid)
                .context("missing original occupied cage")?;
            ensure!(
                trip.slot == initial.slot
                    && trip.origin == initial.origin
                    && trip.cage == initial.cage
                    && trip.hp == initial.hp
                    && trip.caught_at == 0
                    && trip.timers == initial.timers,
                "changed contents of an original BN cage"
            );
            let source = zones
                .get_mut(cat.zone.as_str())
                .context("missing original carrier area")?;
            let mut actor = cat.actor(self.map.catalog(), source.player)?;
            actor.hp = initial.hp;
            actor.timers = initial
                .timers
                .clone()
                .context("missing initial attack clock")?;
            super::super::super::place(&mut source.zombies, vec![actor])?;
            count += 1;
        }
        Ok(count)
    }
}
