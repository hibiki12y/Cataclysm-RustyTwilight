//! BN `item::poison` and the flags that taint food and drink: DIRTY,
//! HIDDEN_POISON, HIDDEN_HALLU and RADIOACTIVE. A solid item keeps both in
//! its own record, a liquid in a vessel carries them with its stack and a
//! vehicle tank with its contents. As in BN, packs of food stack when their
//! flags agree, whatever their poison, and the receiving pack or liquid keeps
//! its own values.
//!
//! FILTHY is not a flag of BN any more: BN erases it on load, and so does the
//! import.

use super::super::super::{gates, World};
use crate::{
    character::{MoraleGain, MoraleSubject, NativeItemState},
    world::settlement::Taint as SeedTaint,
    Catalog, Item,
};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

fn no(value: &bool) -> bool {
    !*value
}

/// The taint flags of one item or liquid.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Marks {
    /// Nobody eats or drinks it.
    #[serde(skip_serializing_if = "no")]
    pub dirty: bool,
    /// Poisonous foraged food. Only a skilled survivor sees it.
    #[serde(skip_serializing_if = "no")]
    pub hidden_poison: bool,
    /// Hallucinogenic foraged food. Only a skilled survivor sees it.
    #[serde(skip_serializing_if = "no")]
    pub hidden_hallu: bool,
    /// BN does nothing with it in food.
    #[serde(skip_serializing_if = "no")]
    pub radioactive: bool,
}

impl Marks {
    pub fn is_none(&self) -> bool {
        *self == Self::default()
    }

    /// These with the flags that every item of the type `id` has.
    pub(in crate::world) fn with_type(mut self, data: &Catalog, id: &str) -> Self {
        if let Some(def) = data.item_definition(id) {
            self.hidden_poison |= def.flags.contains("HIDDEN_POISON");
            self.hidden_hallu |= def.flags.contains("HIDDEN_HALLU");
        }
        self
    }

    /// The flags among the `item_tags` of a BN item.
    pub(in crate::world) fn of_tags<S: AsRef<str>>(tags: &[S]) -> Self {
        let has = |name: &str| tags.iter().any(|tag| tag.as_ref() == name);
        Self {
            dirty: has("DIRTY"),
            hidden_poison: has("HIDDEN_POISON"),
            hidden_hallu: has("HIDDEN_HALLU"),
            radioactive: has("RADIOACTIVE"),
        }
    }

    /// What a survivor with this survival skill sees in a name, as BN
    /// `item::tname`: poison from level 3 and hallucinogens from level 5.
    pub(in crate::world) fn seen(self, survival: u8) -> TaintTags {
        let poisonous = self.hidden_poison && survival >= 3;
        TaintTags {
            dirty: self.dirty,
            poisonous,
            hallucinogenic: !poisonous && self.hidden_hallu && survival >= 5,
        }
    }
}

/// The words that stand behind the name of a tainted item.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TaintTags {
    pub dirty: bool,
    pub poisonous: bool,
    pub hallucinogenic: bool,
}

/// BN acts on a positive poison only. A serving holds up to 255, far beyond
/// the day of food poisoning that is the most one can have.
pub(in crate::world) fn serving_poison(poison: i32) -> u8 {
    poison.clamp(0, i32::from(u8::MAX)) as u8
}

/// BN `item::inherit_flags` for the ingredients of a craft, in their order.
/// Only HIDDEN_POISON and HIDDEN_HALLU pass to a product, and the poison only
/// with HIDDEN_POISON: the last such ingredient wins.
pub(in crate::world) fn inherited(parts: impl IntoIterator<Item = (i32, Marks)>) -> (i32, Marks) {
    let (mut poison, mut marks) = (0, Marks::default());
    for (strength, part) in parts {
        marks.hidden_hallu |= part.hidden_hallu;
        if part.hidden_poison {
            marks.hidden_poison = true;
            poison = strength;
        }
    }
    (poison, marks)
}

/// Whether two item records let their packs stack. BN `item::stacks_with`
/// compares the flags, but not the poison and not the mark of a drop.
pub(super) fn stack_alike(a: Option<&NativeItemState>, b: Option<&NativeItemState>) -> bool {
    let differs = |s: &NativeItemState| s.poison != 0 || s.dropped.is_some();
    if !a.is_some_and(differs) && !b.is_some_and(differs) {
        return a == b;
    }
    let plain = |s: Option<&NativeItemState>| {
        s.cloned()
            .and_then(|s| NativeItemState { poison: 0, ..s }.unmarked())
    };
    plain(a) == plain(b)
}

impl World<'_> {
    /// The poison and the flags of the food or liquid of the item `id`: those
    /// of its contents for a vessel with a liquid.
    pub(in crate::world) fn taint_of(&self, id: u64) -> (i32, Marks) {
        match self.contents(id) {
            Some(stack) => (stack.poison.into(), stack.marks),
            None => self
                .item_state(id)
                .map_or((0, Marks::default()), |s| (s.poison, s.marks)),
        }
    }

    /// Flags of the item `id` with those that every item of its type has.
    pub(in crate::world) fn marks_of(&self, id: u64, kind: Item) -> Marks {
        let marks = self.taint_of(id).1;
        marks.with_type(self.map.catalog(), self.item_id(kind))
    }

    /// The words behind the name of the item `id`. They never tell its poison.
    pub fn taint_tags(&self, id: u64) -> TaintTags {
        if !self.in_wave(gates::B_TAINTED_FOOD) {
            return TaintTags::default();
        }
        let (target, kind) = if let Some(stack) = self.contents(id) {
            (id, Some(stack.kind))
        } else if let Some((child_id, child)) = self
            .items
            .batch(id)
            .and_then(|(_, batch)| self.nested_food(id, batch))
        {
            (child_id, Some(child.kind))
        } else {
            (
                id,
                self.instance(id)
                    .map(|it| it.kind)
                    .or_else(|| self.cargo_item(id).map(|it| it.kind)),
            )
        };
        let Some(kind) = kind.filter(|&kind| self.map.catalog().food_stats(kind).is_some()) else {
            return TaintTags::default();
        };
        self.marks_of(target, kind).seen(self.skill("survival"))
    }

    /// Give a physical item, or the liquid with the stack id `id`, its poison
    /// and flags.
    pub(in crate::world) fn set_taint(&mut self, id: u64, poison: i32, marks: Marks) -> Result<()> {
        if (poison == 0 && marks.is_none()) || !self.in_wave(gates::B_TAINTED_FOOD) {
            return Ok(());
        }
        if self.instance(id).is_some() && self.contents(id).is_none() {
            return self.update_item_state(id, |state| {
                state.poison = poison;
                state.marks = marks;
            });
        }
        let vessel = self
            .items
            .batches()
            .find(|(_, b)| b.contents.is_some_and(|s| s.id == id))
            .map(|(vessel, _)| vessel)
            .context("taint of a missing item")?;
        self.taint_liquid(vessel, serving_poison(poison), marks);
        Ok(())
    }

    /// Taint the liquid that was just put into an empty vessel.
    pub(in crate::world) fn taint_liquid(&mut self, vessel: u64, poison: u8, marks: Marks) {
        if poison == 0 && marks.is_none() {
            return;
        }
        let stack = self.items.isolate(vessel).contents.as_mut();
        let stack = stack.expect("filled vessel");
        stack.poison = stack.poison.max(poison);
        stack.marks = marks;
    }

    /// Residents, like the NPCs of BN, take no dirty and no poisoned food.
    pub(in crate::world) fn resident_refuses(&self, id: u64) -> bool {
        let (poison, marks) = self.taint_of(id);
        self.in_wave(gates::B_TAINTED_FOOD) && (marks.dirty || poison > 0)
    }

    /// BN gives the products of a harvest the flags that their seed passes on,
    /// and its poison. `products` holds the fruit and the seeds.
    pub(in crate::world) fn inherit_harvest(
        &mut self,
        seed: &crate::catalog::Seed,
        from: SeedTaint,
        products: &[u64],
    ) -> Result<()> {
        let passes = |flag: &str| seed.inherit_flags.iter().any(|f| f == flag);
        let marks = Marks {
            hidden_poison: from.hidden_poison && passes("HIDDEN_POISON"),
            hidden_hallu: from.hidden_hallu && passes("HIDDEN_HALLU"),
            ..Marks::default()
        };
        let poison = if seed.inherit_poison { from.poison } else { 0 };
        for &id in products {
            self.set_taint(id, poison, marks)?;
        }
        Ok(())
    }

    /// The taint that a seed in the pack hands to its crop.
    pub(in crate::world) fn seed_taint(&self, id: u64, kind: Item) -> SeedTaint {
        if !self.in_wave(gates::B_TAINTED_FOOD) {
            return SeedTaint::default();
        }
        let marks = self.marks_of(id, kind);
        SeedTaint {
            poison: self.taint_of(id).0,
            hidden_poison: marks.hidden_poison,
            hidden_hallu: marks.hidden_hallu,
        }
    }

    /// BN `modify_morale` for hallucinogenic food. CRT has no hallucinations
    /// yet, so this is all that the flag does when eaten.
    pub(in crate::world) fn savor_hallucinogen(&mut self) {
        let spiritual = self.has_mutation("SPIRITUAL")
            || self.training().is_some_and(|t| t.has_trait("SPIRITUAL"));
        let scale = if spiritual { 2 } else { 1 };
        let gain = MoraleGain {
            kind: "morale_feeling_good",
            subject: MoraleSubject::None,
            bonus: 18 * scale,
            max: 36 * scale,
            lasts: 3600 * scale,
            fades: 1800 * scale,
            capped: false,
        };
        // A catalog without the BN morale type gives no mood. The meal takes
        // time after this, which a mood entry needs before a save.
        if gain.check(self.map.catalog()).is_ok() {
            if let Some(training) = &mut self.training {
                training.add_morale(&gain);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks(tags: &[&str]) -> Marks {
        Marks::of_tags(tags)
    }

    /// What: which words a name gets. Why: hidden poison must stay hidden.
    /// How: BN shows poison from survival 3, hallucinogens from 5, dirt always.
    #[test]
    fn a_name_tells_only_what_the_survivor_knows() {
        let all = marks(&["HIDDEN_POISON", "HIDDEN_HALLU", "RADIOACTIVE", "FILTHY"]);
        assert_eq!(all.seen(2), TaintTags::default());
        assert!(all.seen(3).poisonous && !all.seen(3).hallucinogenic);
        let hallu = marks(&["HIDDEN_HALLU", "DIRTY"]);
        assert!(hallu.seen(0).dirty && !hallu.seen(4).hallucinogenic);
        assert!(hallu.seen(5).hallucinogenic);
        assert!(marks(&["FILTHY"]).is_none());
    }

    /// What: BN `inherit_flags`. Why: cooking must not remove hidden poison.
    /// How: only hidden flags pass, and the poison of the last poisonous part.
    #[test]
    fn a_product_inherits_hidden_flags_and_their_poison() {
        let parts = [
            (9, marks(&["DIRTY", "RADIOACTIVE"])),
            (4, marks(&["HIDDEN_POISON"])),
            (2, marks(&["HIDDEN_POISON"])),
            (7, marks(&["HIDDEN_HALLU"])),
        ];
        let (poison, out) = inherited(parts);
        assert_eq!(poison, 2);
        assert_eq!(out, marks(&["HIDDEN_POISON", "HIDDEN_HALLU"]));
        assert_eq!(inherited([(5, Marks::default())]), (0, Marks::default()));
    }

    /// What: which packs stack. Why: BN ignores poison but not the flags.
    /// How: compare records that differ in one of them.
    #[test]
    fn poison_alone_does_not_keep_packs_apart() {
        let record = |poison, tags: &[&str]| {
            NativeItemState {
                poison,
                marks: marks(tags),
                ..Default::default()
            }
            .nonempty()
        };
        let same = |a: Option<NativeItemState>, b: Option<NativeItemState>| {
            stack_alike(a.as_ref(), b.as_ref())
        };
        assert!(same(record(5, &[]), record(0, &[])));
        assert!(same(record(5, &["DIRTY"]), record(1, &["DIRTY"])));
        assert!(!same(record(0, &["DIRTY"]), record(0, &[])));
        assert_eq!(serving_poison(-3), 0);
        assert_eq!(serving_poison(900), 255);
    }
}
