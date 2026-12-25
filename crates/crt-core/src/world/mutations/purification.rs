//! Keep the old mutation stream intact unless the campaign explicitly
//! enables selective purification and the associated compatibility rules.
use super::{Catalog, DoseEvent, Item, Mutation, Mutations, World};
use crate::{BodyPart, Side};
use anyhow::{ensure, Context, Result};

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub struct PurificationPreview {
    pub moves: u32,
    pub pain: u16,
    pub health: i32,
    pub stimulant: i32,
    pub syringe_on_ground: bool,
}

impl Mutations {
    pub(super) fn accepts_mutagen(&self) -> bool {
        !self.smart
            || !["MUTAGEN_AVOID", "THRESH_MYCUS"]
                .iter()
                .any(|id| self.active.contains(*id))
    }

    /// A direct upgrade consumes its predecessor through the normal branch
    /// path. A competing type or explicit cancellation can displace a base
    /// trait temporarily, allowing purification to restore the original.
    pub(super) fn conflicts(m: &Mutation, other: &Mutation) -> bool {
        m.cancels.contains(&other.id)
            || other.cancels.contains(&m.id)
            || (!m.types.is_disjoint(&other.types)
                && !other.changes_to.contains(&m.id)
                && !m.prereqs.contains(&other.id)
                && !m.prereqs2.contains(&other.id))
    }

    /// Remove acquired conflicts only if the entire remaining ancestry is
    /// valid. Never lose a trait to a mutation that cannot actually be gained.
    pub(super) fn replace_conflicts(&self, data: &Catalog, m: &Mutation) -> Option<Self> {
        let mut conflicts = Vec::new();
        for held in &self.active {
            let previous = data.mutation(held)?;
            if self.base.contains(held) || !Self::conflicts(m, previous) {
                continue;
            }
            if !self.removable(data, previous) {
                return None;
            }
            conflicts.push(held);
        }
        if conflicts.is_empty() {
            return None;
        }
        let mut next = self.clone();
        next.acquired.retain(|id| !conflicts.contains(&id));
        next.imported.retain(|id| !conflicts.contains(&id));
        next.rebuild(data).ok()?;
        (next.preserves_links(self, data) && next.eligible(data, m)).then_some(next)
    }

    pub(super) fn without_target(&self, data: &Catalog, id: &str) -> Option<Self> {
        if !self.smart
            || !self.accepts_mutagen()
            || !(self.imported.contains(id) || self.acquired.iter().any(|x| x == id))
            || !self.removable(data, data.mutation(id)?)
            || !self.may_remove_leaf(id, true, data)
        {
            return None;
        }
        let mut next = self.clone();
        next.acquired.retain(|x| x != id);
        next.imported.remove(id);
        next.rebuild(data).ok()?;
        next.preserves_links(self, data).then_some(next)
    }
}

impl<'a> World<'a> {
    pub fn enable_smart_purification(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.hp > 0
                && self.mutation_powers_enabled()
                && !self.smart_purification_enabled(),
            "selective purification requires a new powered survivor"
        );
        let rules = self.map.catalog().purification_hash()?;
        let state = self.mutations.as_mut().expect("enabled");
        state.rules = rules;
        state.smart = true;
        self.displace_mutation_gear();
        Ok(())
    }
    pub fn smart_purification_enabled(&self) -> bool {
        self.mutations.as_ref().is_some_and(|state| state.smart)
    }
    pub fn accepts_mutagen(&self) -> bool {
        self.mutations
            .as_ref()
            .map_or(true, Mutations::accepts_mutagen)
    }
    /// The prefilled syringe is a discrete MED item with its own actor.
    /// Loose medicine and ordinary liquid test tubes do not qualify.
    pub fn smart_purifier(&self) -> Option<u64> {
        if !self.smart_purification_enabled() {
            return None;
        }
        self.instances()
            .find(|it| self.is_smart_shot(it.id))
            .map(|it| it.id)
    }
    pub fn is_smart_shot(&self, id: u64) -> bool {
        self.smart_purification_enabled()
            && self.instance(id).is_some_and(|it| {
                !it.equipped
                    && it.position.is_none()
                    && self
                        .item_definition(it.kind)
                        .is_some_and(|def| def.smart_shot.is_some() && !def.liquid)
            })
    }
    pub fn purification_targets(&self) -> Vec<&'a str> {
        let Some(state) = self.mutations.as_ref().filter(|s| s.smart) else {
            return vec![];
        };
        let data = self.map.catalog();
        self.mutations()
            .filter(|m| state.without_target(data, &m.id).is_some())
            .map(|m| m.id.as_str())
            .collect()
    }
    pub fn last_purified(&self) -> Option<&str> {
        self.mutations
            .as_ref()?
            .progression
            .as_ref()?
            .last()?
            .target
            .as_deref()
    }
    pub fn purification_preview(&self, shot: u64, target: &str) -> Option<PurificationPreview> {
        self.prepare_purification(shot, target)
            .ok()
            .map(|(_, cost)| cost)
    }
    pub fn purify_mutation(&mut self, shot: u64, target: &str) -> Result<()> {
        let (mut next, cost) = self.prepare_purification(shot, target)?;
        next.advance_time(cost.moves)?;
        next.observe();
        *self = next;
        Ok(())
    }
    fn prepare_purification(&self, shot: u64, target: &str) -> Result<(Self, PurificationPreview)> {
        ensure!(
            self.hp > 0 && self.is_smart_shot(shot),
            "need a carried smart shot"
        );
        let data = self.map.catalog();
        let item = self.instance(shot).expect("checked dose");
        let def = self.item_definition(item.kind).expect("checked dose");
        let drug = def.smart_shot.expect("checked dose");
        let mut state = self
            .mutations
            .as_ref()
            .and_then(|s| s.without_target(data, target))
            .context("protected or unavailable mutation")?;
        let syringe = data
            .item_kind("syringe")
            .context("no empty syringe definition")?;
        let time = self.elapsed_cost(250);
        state
            .progression
            .as_mut()
            .expect("enabled")
            .push(DoseEvent {
                at: self.elapsed_moves,
                item: def.id.clone(),
                target: Some(target.to_owned()),
            });
        let mut next = self.clone();
        next.mutations = Some(state);
        next.reset_aim();
        next.spend_portion(shot);
        next.resize_mutation_health();
        next.resize_reserve();
        next.displace_mutation_gear();
        // BN returns the now empty syringe. If pockets shrank, keep it on
        // the ground instead of destroying it or displacing a wielded item.
        let position = if next.manual_pickup() && !next.can_store(syringe, 1, false) {
            ensure!(next.can_drop_at(next.player), "no space for empty syringe");
            Some(next.player)
        } else {
            None
        };
        next.insert_items(syringe, 1, position)?;
        if !next.has_mutation("NOPAIN") {
            next.spell_pain(-3)
        }
        next.needs
            .as_mut()
            .expect("needs enabled")
            .medication(drug.health, drug.stimulant);
        next.invalidate_visibility();
        let before = self.needs().expect("enabled");
        let after = next.needs().expect("enabled");
        let deltas = PurificationPreview {
            moves: time,
            pain: next
                .injuries()
                .expect("enabled")
                .pain()
                .saturating_sub(self.injuries().expect("enabled").pain()),
            health: after.health - before.health,
            stimulant: after.stimulant.saturating_sub(before.stimulant),
            syringe_on_ground: position.is_some(),
        };
        Ok((next, deltas))
    }

    /// BN tests permitted item flags before covered parts, oversized fit
    /// and soft materials. Hands and mouth are separate from melee hit areas.
    pub fn mutation_blocks_gear(&self, kind: Item) -> bool {
        if !self.smart_purification_enabled() {
            return false;
        }
        let armor = self.armor_stats(kind);
        let splint = self.splint_kind(kind);
        if armor.is_none() && splint.is_none() {
            return false;
        }
        let Some(def) = self.item_definition(kind) else {
            return false;
        };
        self.mutations().any(|m| {
            let l = &m.limits;
            if !l.allowed_items.is_disjoint(&def.flags) {
                return false;
            }
            let covered = l
                .restricts_gear
                .iter()
                .any(|part| match (part.as_str(), armor) {
                    ("hand_l", Some(armor)) => armor.covers_hand(Side::Left, None),
                    ("hand_r", Some(armor)) => armor.covers_hand(Side::Right, None),
                    ("mouth", _) => {
                        self.respirator(kind).is_some()
                            || armor.is_some_and(|a| a.is_split() && a.covers_mouth())
                    }
                    // Single-value boots stay allowed, as before this wave.
                    ("foot_l", Some(armor)) => armor.is_split() && armor.covers_foot(Side::Left),
                    ("foot_r", Some(armor)) => armor.is_split() && armor.covers_foot(Side::Right),
                    ("arm_l" | "arm_r", None) => splint.is_some_and(|s| s.arm),
                    ("leg_l" | "leg_r", None) => splint.is_some_and(|s| !s.arm),
                    (id, armor) => BodyPart::from_id(id)
                        .is_some_and(|part| armor.is_some_and(|a| a.covers(part))),
                });
            if !covered {
                return false;
            }
            if def.flags.contains("OVERSIZE") || def.flags.contains("resized_large") {
                return l.allowed_items_only;
            }
            let soft = def.soft || self.split_armor(kind).is_some_and(|s| s.soft);
            !(l.allow_soft_gear && soft)
        })
    }
    pub(super) fn displace_mutation_gear(&mut self) {
        if !self.smart_purification_enabled() {
            return;
        }
        let splints = self.splints().iter().map(|&(id, _)| id);
        let pushed: Vec<_> = self
            .worn_armor_ids()
            .chain(splints)
            .filter(|&id| {
                self.instance(id)
                    .is_some_and(|it| self.mutation_blocks_gear(it.kind))
            })
            .collect();
        for id in pushed {
            self.push_off_armor(id)
        }
    }
}
