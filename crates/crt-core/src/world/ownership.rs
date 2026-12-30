//! Whose things lie about, after BN `item::handle_pickup_ownership`,
//! `avatar_funcs::handle_theft_witnesses` and `vehicle::handle_potential_theft`.
//!
//! Only somebody else's thing keeps an owner: one that is the survivor's or
//! nobody's carries no record, so it stacks and saves as before. A carried
//! thing never has an owner. It can keep `old_owner`, the mark of a theft that
//! somebody saw, until the talk about it ends.
//!
//! The things of a faction get an owner when BN marks them: an import keeps
//! the saved one, ground that a report or a map hands to a faction marks what
//! lies there, and a dead resident leaves their gear to their faction.
use super::{
    features::subsystem::Subsystem,
    gates,
    vehicles::{Vehicle, VehicleIdentity},
    Item, Point, World,
};
use crate::Action;
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// BN's factions that hold nothing against the survivor taking it.
const FREE: [&str; 3] = ["your_followers", "no_faction", "NULL"];
/// BN stops caring about thefts from a faction that attacks on sight.
const ENEMY: i16 = -10;
/// BN angers the witnesses at the fourth warning of one faction.
const WARNINGS: u32 = 3;
/// BN `handle_potential_theft`: an unseen vehicle is yours after this long.
const VEHICLE_TURNS: i64 = 15 * 60;

/// BN `THIEF_MODE` with `THIEF_MODE_KEEP`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ThiefMode {
    #[default]
    Ask,
    /// "Never": leave other people's things alone without asking.
    Never,
    /// "Always": take them without asking.
    Always,
}

impl ThiefMode {
    fn asks(&self) -> bool {
        *self == Self::Ask
    }
}

/// Whether a saved faction id names somebody else than the survivor.
pub(super) fn foreign_faction(id: &str) -> bool {
    !id.is_empty() && !FREE.contains(&id)
}

/// What a game remembers about theft.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Ownership {
    #[serde(default, skip_serializing_if = "ThiefMode::asks")]
    mode: ThiefMode,
    /// BN `avatar::warning_record`: how often each faction saw a theft.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    warnings: BTreeMap<String, u32>,
    /// The resident who wants the stolen goods back, BN
    /// `NPCATT_RECOVER_GOODS`.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    recovering: Option<u32>,
}

impl Subsystem for Ownership {
    fn wave() -> u16 {
        gates::ITEMS_OWNERSHIP
    }

    /// Runs after every action, so no way of taking a thing keeps its owner.
    fn pass(world: &mut World<'_>, _start: u64) {
        world.settle_theft();
    }

    fn validate(&self, world: &World<'_>, _initial: &World<'_>) -> Result<()> {
        ensure!(*self != Self::default(), "empty state");
        ensure!(
            self.warnings.iter().all(|(id, &n)| !id.is_empty() && n > 0),
            "invalid theft warning"
        );
        ensure!(
            self.recovering.map_or(true, |id| world.npc(id).is_some()),
            "unknown resident wants goods back"
        );
        Ok(())
    }
}

/// What an action would take.
pub(super) enum Stake {
    Item(u64, String),
    Vehicle(u32),
}

/// What lasts only until the client has seen it.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct Caught {
    /// The player agreed to this one theft.
    consent: bool,
    reports: Vec<TheftReport>,
}

/// Somebody saw a theft.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TheftReport {
    pub witness: String,
    /// The witnesses attack after this one.
    pub angry: bool,
}

impl World<'_> {
    pub fn ownership_enabled(&self) -> bool {
        self.in_wave(gates::ITEMS_OWNERSHIP)
    }

    /// The faction that a physical item belongs to, if not the survivor.
    pub fn item_owner(&self, id: u64) -> Option<&str> {
        self.ownership_enabled()
            .then(|| self.item_state(id)?.owner.as_deref())
            .flatten()
    }

    /// Give a loose item on the floor to a faction, BN `item::set_owner`. The
    /// survivor's own faction and None leave it nobody else's.
    pub fn set_item_owner(&mut self, id: u64, faction: Option<&str>) -> Result<()> {
        ensure!(
            self.ownership_enabled(),
            "nothing has an owner in this game"
        );
        let item = self.instance(id).filter(|it| it.position.is_some());
        let kind = item.map(|it| it.kind);
        ensure!(
            kind.is_some_and(|kind| self.takes_an_owner(kind)),
            "this cannot belong to anybody"
        );
        let owner = faction.filter(|faction| foreign_faction(faction));
        self.items.isolate(id);
        self.items.set_owner(id, owner, None);
        self.own_contents(id, owner);
        Ok(())
    }

    /// Whether this item was taken in front of somebody of `faction`.
    #[cfg(test)]
    pub(super) fn stolen_from(&self, id: u64, faction: &str) -> bool {
        self.item_state(id)
            .is_some_and(|s| s.old_owner.as_deref() == Some(faction))
    }

    /// The name that a faction goes by.
    pub fn faction_name(&self, id: &str) -> String {
        self.faction_title(id).unwrap_or(id).to_owned()
    }

    /// Whether taking from `owner` is theft.
    fn claims(&self, owner: &str) -> bool {
        !FREE.contains(&owner) && self.reputation(owner).map_or(true, |r| r.likes >= ENEMY)
    }

    /// The faction that would call taking this item theft.
    pub fn foreign_item(&self, id: u64) -> Option<&str> {
        self.item_owner(id).filter(|owner| self.claims(owner))
    }

    /// Whether work may use a thing as its own material or tool: BN
    /// `inventory::form_from_map` leaves other people's things out.
    pub(in crate::world) fn usable_here(&self, id: u64, position: Option<Point>) -> bool {
        position.map_or(true, |p| {
            self.can_access_items(p) && self.foreign_item(id).is_none()
        })
    }

    /// The things on a square that a step, a haul or a chore leaves alone,
    /// unless the player chose to take from anybody.
    pub(in crate::world) fn theirs_at(&self, p: Point) -> BTreeSet<u64> {
        if !self.ownership_enabled() || self.thief_mode() == ThiefMode::Always {
            return BTreeSet::new();
        }
        self.items
            .owned_ids()
            .map(|(id, _)| id)
            .filter(|&id| self.instance(id).is_some_and(|it| it.position == Some(p)))
            .filter(|&id| self.foreign_item(id).is_some())
            .collect()
    }

    pub fn thief_mode(&self) -> ThiefMode {
        self.features
            .ownership
            .as_ref()
            .map_or(ThiefMode::default(), |o| o.mode)
    }

    pub fn set_thief_mode(&mut self, mode: ThiefMode) -> Result<()> {
        ensure!(
            self.ownership_enabled(),
            "nothing has an owner in this game"
        );
        self.change_ownership(|o| o.mode = mode);
        Ok(())
    }

    fn change_ownership(&mut self, change: impl FnOnce(&mut Ownership)) {
        let mut state = self.features.ownership.take().unwrap_or_default();
        change(&mut state);
        self.features.ownership = (*state != Ownership::default()).then_some(state);
    }

    /// The thing that `action` would take from its owner.
    pub fn theft_target(&self, action: Action) -> Option<u64> {
        let id = match action {
            Action::Pickup(id)
            | Action::EquipPickup(id, _)
            | Action::Consume(id)
            | Action::ConsumeAnyway(id)
            | Action::ToggleInstance(id)
            | Action::Wield(id)
            | Action::Wear(id) => id,
            Action::Pour { from, .. } => from,
            _ => return None,
        };
        if matches!(action, Action::EquipPickup(..)) && self.cargo_claim(id).is_some() {
            return Some(id);
        }
        let at = self.instance(id)?.position?;
        (self.can_access_items(at) && self.foreign_item(id).is_some()).then_some(id)
    }

    /// The claimed vehicle whose door `action` works.
    fn theft_door(&self, action: Action) -> Option<u32> {
        let at = match action {
            Action::Open(dir) | Action::Close(dir) => self.player.neighbor(dir)?,
            Action::OpenHere => self.player,
            _ => return None,
        };
        let id = self.vehicle_at(at)?.id;
        self.vehicle_theft_question(id)?;
        Some(id)
    }

    /// The owner to ask about before `action`.
    pub fn theft_question(&self, action: Action) -> Option<&str> {
        match self.theft_target(action) {
            Some(id) => self
                .foreign_item(id)
                .or_else(|| self.cargo_claim(id).map(|claim| claim.1)),
            None => self.vehicle_claimant(self.theft_door(action)?),
        }
    }

    /// The player agrees to the next theft, BN "yes".
    pub fn allow_theft(&mut self) {
        self.caught.consent = true;
    }

    pub(in crate::world) fn theft_allowed(&self) -> bool {
        self.caught.consent || self.thief_mode() == ThiefMode::Always
    }

    pub(in crate::world) fn forget_consent(&mut self) {
        self.caught.consent = false;
    }

    /// What is at stake before `action` runs.
    pub(in crate::world) fn theft_stake(&self, action: Action) -> Option<Stake> {
        match self.theft_target(action) {
            Some(id) => match self.foreign_item(id) {
                Some(owner) => Some(Stake::Item(id, owner.to_owned())),
                None => Some(Stake::Vehicle(self.cargo_claim(id)?.0)),
            },
            None => self.theft_door(action).map(Stake::Vehicle),
        }
    }

    /// Settle what a performed action did. A pickup leaves the thing with the
    /// survivor; a serving or a pour uses it up, which only warns, as in BN.
    pub(in crate::world) fn after_theft(&mut self, stake: Stake) {
        match stake {
            Stake::Item(id, owner) => {
                if !self.instance(id).is_some_and(|it| it.position.is_none()) {
                    self.witness_theft(&owner);
                }
            }
            Stake::Vehicle(id) => self.meddle_with_vehicle(id),
        }
    }

    /// Residents of `owner` who see the survivor, BN
    /// `list_potential_theft_witnesses`.
    fn theft_witnesses(&self, owner: &str) -> Vec<u32> {
        let zone = self.active_zone();
        let mut seen: Vec<_> = self
            .npcs()
            .filter(|n| {
                n.alive() && n.zone == zone && n.faction == owner && !self.is_hallu_npc_id(n.id)
            })
            .filter(|n| self.resident_sees(n.id, self.player))
            .map(|n| {
                let far = n.position.x.abs_diff(self.player.x);
                (far.max(n.position.y.abs_diff(self.player.y)), n.id)
            })
            .collect();
        seen.sort_unstable();
        seen.into_iter().map(|(_, id)| id).collect()
    }

    fn report_theft(&mut self, witnesses: &[u32], angry: bool) {
        for &id in witnesses {
            if let Some(npc) = self.npc(id) {
                let witness = npc.name.clone();
                self.caught.reports.push(TheftReport { witness, angry });
            }
        }
    }

    /// BN `handle_theft_witnesses`: each witness cries out and the faction
    /// remembers. True if anybody saw.
    pub(in crate::world) fn witness_theft(&mut self, owner: &str) -> bool {
        let witnesses = self.theft_witnesses(owner);
        if witnesses.is_empty() {
            return false;
        }
        let mut count = 0;
        self.change_ownership(|o| {
            let n = o.warnings.entry(owner.to_owned()).or_default();
            *n = n.saturating_add(1);
            count = *n;
        });
        let angry = count > WARNINGS;
        self.report_theft(&witnesses, angry);
        if angry {
            for id in witnesses {
                self.anger(id);
            }
        } else {
            self.resent_theft(owner);
        }
        true
    }

    /// The warnings that a faction has given.
    pub fn theft_warnings(&self, faction: &str) -> u32 {
        self.features
            .ownership
            .as_ref()
            .and_then(|o| o.warnings.get(faction).copied())
            .unwrap_or(0)
    }

    /// BN `handle_pickup_ownership`: the carried item `id` becomes the
    /// survivor's. If somebody of its faction saw, the first of them wants it
    /// back.
    fn take_over(&mut self, id: u64, owner: String) {
        let mut witnesses = self.theft_witnesses(&owner);
        witnesses.retain(|&w| self.npc(w).is_some_and(|n| !n.hostile));
        let seen = self.claims(&owner) && !witnesses.is_empty();
        self.items
            .set_owner(id, None, seen.then_some(owner.as_str()));
        if seen {
            self.report_theft(&witnesses, false);
            self.change_ownership(|o| o.recovering = Some(witnesses[0]));
        }
    }

    /// Everything that reached the survivor's hands or bags loses its owner.
    /// No path around [`World::theft_target`] can keep one.
    pub fn settle_theft(&mut self) {
        if !self.ownership_enabled() {
            return;
        }
        let taken: Vec<_> = self
            .items
            .owned_ids()
            .filter(|&(id, _)| self.in_hands(id))
            .map(|(id, owner)| (id, owner.to_owned()))
            .collect();
        for (id, owner) in taken {
            self.take_over(id, owner);
        }
    }

    fn in_hands(&self, id: u64) -> bool {
        let outer = self.items.outermost(id);
        self.instance(outer).is_some_and(|it| it.position.is_none())
    }

    /// What the witnesses said since the last call.
    pub fn take_theft_reports(&mut self) -> Vec<TheftReport> {
        std::mem::take(&mut self.caught.reports)
    }

    /// The resident who waits to talk about stolen goods.
    pub fn goods_wanted_by(&self) -> Option<u32> {
        self.features.ownership.as_ref()?.recovering
    }

    pub(super) fn forgive_goods(&mut self) {
        self.change_ownership(|o| o.recovering = None);
    }

    /// The survivor carries something taken from `faction`, BN
    /// `u_has_stolen_item`.
    pub(super) fn has_stolen_item(&self, faction: &str) -> bool {
        !self.stolen_items(faction).is_empty()
    }

    fn stolen_items(&self, faction: &str) -> Vec<u64> {
        self.items
            .stolen_ids(faction)
            .filter(|&id| self.in_hands(id))
            .collect()
    }

    /// BN `drop_stolen_item`: everything taken from the faction of the
    /// resident goes to the floor and is theirs again.
    pub(super) fn drop_stolen(&mut self, resident: u32) {
        let Some(faction) = self.npc(resident).map(|n| n.faction.clone()) else {
            return;
        };
        let at = self.player;
        for id in self.stolen_items(&faction) {
            if self.is_nested(id) && self.unnest(id).is_err() {
                continue;
            }
            let Some(it) = self.instance(id) else {
                continue;
            };
            if it.position.is_none() {
                self.place_carried_and_leave(id, it.count, at);
            }
            self.items.set_owner(id, Some(&faction), None);
        }
        self.stop_haul();
        self.forgive_goods();
        self.invalidate_visibility();
    }

    /// Mark the loose things on the ground of a rectangle, BN
    /// `apply_faction_ownership`. Vehicles without an owner join them.
    pub(super) fn own_ground(&mut self, faction: &str, a: Point, b: Point) {
        if !self.ownership_enabled() {
            return;
        }
        let owner = (!FREE.contains(&faction)).then_some(faction);
        let inside = |p: Point| {
            (a.x.min(b.x)..=a.x.max(b.x)).contains(&p.x)
                && (a.y.min(b.y)..=a.y.max(b.y)).contains(&p.y)
        };
        let ids: Vec<_> = self
            .instances()
            .filter(|it| it.position.is_some_and(inside))
            .map(|it| (it.id, it.kind))
            .collect();
        for (id, kind) in ids {
            if self.takes_an_owner(kind) {
                self.items.isolate(id);
                self.items.set_owner(id, owner, None);
                self.own_contents(id, owner);
            }
        }
        let zone = self.active_zone().to_owned();
        self.own_vehicles(owner, &zone, inside);
    }

    /// [`World::own_ground`] for a floor that waits.
    pub(super) fn own_parked(&mut self, faction: &str, zone: &str, a: Point, b: Point) {
        if !self.ownership_enabled() {
            return;
        }
        let owner = (!FREE.contains(&faction)).then_some(faction);
        let inside = |p: Point| {
            (a.x.min(b.x)..=a.x.max(b.x)).contains(&p.x)
                && (a.y.min(b.y)..=a.y.max(b.y)).contains(&p.y)
        };
        let Some(parked) = self.zones.parked.get_mut(zone) else {
            return;
        };
        for (id, kind) in std::sync::Arc::make_mut(parked)
            .ground
            .set_apart_within(inside)
        {
            if self.takes_an_owner(kind) {
                self.items.set_owner(id, owner, None);
            }
        }
        self.own_vehicles(owner, zone, inside);
    }

    /// What a dead resident leaves stays with their faction while one of
    /// its people lives, BN `npc::die`.
    pub(super) fn bequeath(&mut self, resident: u32, items: &[u64]) {
        let Some(faction) = self.npc(resident).map(|n| n.faction.clone()) else {
            return;
        };
        let heirs = self.npcs().any(|n| {
            n.id != resident && n.alive() && n.faction == faction && !self.is_hallu_npc_id(n.id)
        });
        if !self.ownership_enabled() || !heirs || FREE.contains(&faction.as_str()) {
            return;
        }
        for &id in items {
            if self
                .kind_anywhere(id)
                .or_else(|| self.cargo_item(id).map(|it| it.kind))
                .is_some_and(|kind| self.takes_an_owner(kind))
            {
                self.items.set_owner(id, Some(&faction), None);
                self.own_contents(id, Some(&faction));
            }
        }
    }

    /// What a resident loses stays their faction's.
    pub(super) fn mark_resident_goods(&mut self, faction: &str, id: u64) {
        let kind = self.instance(id).map(|it| it.kind);
        if self.ownership_enabled()
            && !FREE.contains(&faction)
            && kind.is_some_and(|kind| self.takes_an_owner(kind))
        {
            self.items.isolate(id);
            self.items.set_owner(id, Some(faction), None);
        }
    }

    /// What a container on the floor holds is its owner's too.
    pub(super) fn own_contents(&mut self, id: u64, owner: Option<&str>) {
        let inside: Vec<_> = self.nested(id).map(|n| n.id).collect();
        for child in inside {
            if self
                .kind_anywhere(child)
                .is_some_and(|k| self.takes_an_owner(k))
            {
                self.items.set_owner(child, owner, None);
            }
        }
    }

    fn own_vehicles(&mut self, owner: Option<&str>, zone: &str, inside: impl Fn(Point) -> bool) {
        let Some(owner) = owner else {
            return;
        };
        let found: Vec<_> = self
            .vehicles()
            .filter(|v| v.zone == zone && v.identity.as_ref().map_or(true, |i| i.owner.is_none()))
            .filter(|v| {
                v.parts
                    .iter()
                    .any(|part| v.position(part.offset).is_some_and(&inside))
            })
            .map(|v| v.id)
            .collect();
        for id in found {
            identity(self.vehicle_mut(id)).owner = Some(owner.to_owned());
        }
    }

    /// Give a vehicle to a faction. The survivor's own faction and None leave
    /// it unclaimed.
    pub fn set_vehicle_owner(&mut self, id: u32, faction: Option<&str>) -> Result<()> {
        ensure!(
            self.ownership_enabled(),
            "nothing has an owner in this game"
        );
        ensure!(self.vehicle(id).is_some(), "unknown vehicle");
        let owner = faction.filter(|f| foreign_faction(f)).map(str::to_owned);
        let id = self.lowest_deck(id).map_or(id, |v| v.id);
        identity(self.vehicle_mut(id)).owner = owner;
        Ok(())
    }

    /// The faction of a vehicle that is not the survivor's. BN does not
    /// forget a hostile owner here.
    pub fn vehicle_claimant(&self, id: u32) -> Option<&str> {
        if !self.ownership_enabled() {
            return None;
        }
        let owner = self.lowest_deck(id)?.identity.as_ref()?.owner.as_deref()?;
        (!FREE.contains(&owner)).then_some(owner)
    }

    /// BN `handle_potential_theft` with a prompt: the owner to warn about
    /// before the survivor touches this vehicle. None once the theft is under
    /// way and nobody is looking.
    pub fn vehicle_theft_question(&self, id: u32) -> Option<&str> {
        let owner = self.vehicle_claimant(id)?;
        let started = self.lowest_deck(id)?.identity.as_ref()?.old_owner.is_some();
        (!started || !self.theft_witnesses(owner).is_empty()).then_some(owner)
    }

    /// The survivor meddles with somebody else's vehicle. A witness warns;
    /// unseen, the vehicle is the survivor's after a quarter of an hour.
    pub fn meddle_with_vehicle(&mut self, id: u32) {
        let Some(owner) = self.vehicle_claimant(id).map(str::to_owned) else {
            return;
        };
        let now = (self.elapsed_moves / u64::from(crate::MOVES_PER_TURN)) as i64;
        let seen = !self.theft_witnesses(&owner).is_empty();
        let Some(vehicle) = self.lowest_deck(id) else {
            return;
        };
        let id = vehicle.id;
        let state = vehicle.identity.clone();
        let Some(state) = state else {
            return;
        };
        if !seen && state.old_owner.is_some() {
            if state.old_owner.as_deref() != Some("your_followers")
                && state.theft_time.is_some_and(|t| now - t > VEHICLE_TURNS)
            {
                let entry = identity(self.vehicle_mut(id));
                entry.owner = Some("your_followers".into());
                entry.old_owner = None;
                entry.theft_time = None;
            }
            return;
        }
        let witnessed = self.witness_theft(&owner);
        let entry = identity(self.vehicle_mut(id));
        entry.old_owner = (!witnessed).then_some(owner);
        entry.theft_time = (!witnessed).then_some(now);
    }

    /// A loose liquid has no state of its own.
    pub(in crate::world) fn takes_an_owner(&self, kind: Item) -> bool {
        !self
            .item_definition(kind)
            .is_some_and(|d| d.liquid && d.count_by_charges)
    }
}

fn identity(vehicle: &mut Vehicle) -> &mut VehicleIdentity {
    vehicle.identity.get_or_insert(VehicleIdentity {
        name: None,
        owner: None,
        old_owner: None,
        theft_time: None,
    })
}

#[cfg(test)]
mod tests;
