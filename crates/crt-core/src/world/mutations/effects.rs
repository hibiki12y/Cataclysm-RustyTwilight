//! Derive the effect cache solely from active branches. Saved base abilities
//! remain available for profile validation and for reversible upgrades.
use super::{
    super::{community::healing_rate, gates},
    Catalog, Mutations, World,
};
use crate::{MutationModifiers, StatModifier};

impl Mutations {
    pub(super) fn update_modifiers(&mut self, data: &Catalog) {
        let traits = self
            .active
            .iter()
            .map(|id| data.mutation(id).expect("known").modifiers);
        self.modifiers = Self::combined_modifiers(traits);
    }
    pub(in crate::world) fn combined_modifiers(
        traits: impl Iterator<Item = MutationModifiers> + Clone,
    ) -> MutationModifiers {
        let stat = |get: fn(MutationModifiers) -> StatModifier| {
            traits
                .clone()
                .map(get)
                .fold(StatModifier::default(), |a, b| StatModifier {
                    add: a.add.saturating_add(b.add),
                    multiply: a.multiply + b.multiply,
                })
        };
        let extreme = |get: fn(MutationModifiers) -> f32| {
            let (lo, hi) = traits
                .clone()
                .map(get)
                .fold((0_f32, 0_f32), |(lo, hi), n| (lo.min(n), hi.max(n)));
            lo + hi
        };
        MutationModifiers {
            strength: stat(|m| m.strength),
            dexterity: stat(|m| m.dexterity),
            perception: stat(|m| m.perception),
            intelligence: stat(|m| m.intelligence),
            hearing_modifier: traits.clone().map(|m| m.hearing_modifier).product(),
            cut_dmg_bonus: traits
                .clone()
                .map(|m| m.cut_dmg_bonus)
                .max()
                .unwrap_or_default(),
            butchering_quality: traits
                .clone()
                .map(|m| m.butchering_quality)
                .max()
                .unwrap_or_default(),
            hp_modifier: extreme(|m| m.hp_modifier),
            hp_modifier_secondary: extreme(|m| m.hp_modifier_secondary),
            hp_adjustment: extreme(|m| f32::from(m.hp_adjustment)) as i16,
            healing_awake: extreme(|m| m.healing_awake),
            healing_resting: extreme(|m| m.healing_resting),
        }
    }
}

impl World<'_> {
    /// Whether every trait counts, as in BN. Older games count them only once
    /// the survivor can mutate further.
    pub(in crate::world) fn trait_modifiers(&self) -> bool {
        self.mutation_progression() || self.in_wave(gates::SM_TRAIT_MODIFIERS)
    }

    pub fn mutation_modifiers(&self) -> MutationModifiers {
        #[cfg(feature = "lua")]
        if self
            .lua_rpg()
            .is_some_and(|r| r.selected_traits().next().is_some())
        {
            let ordinary = self.mutations().filter(|_| self.trait_modifiers());
            let combined = ordinary
                .chain(self.extra_class())
                .chain(self.selected_rpg_mutations());
            return Mutations::combined_modifiers(combined.map(|m| m.modifiers));
        }
        let mods = self
            .mutations
            .as_ref()
            .filter(|_| self.trait_modifiers())
            .map_or_else(Default::default, |s| s.modifiers);
        let hp_boost = self
            .skill_boost_bonus(crate::character::GrowableStat::Strength)
            .saturating_mul(3);
        let with_boost = |m: MutationModifiers| {
            if hp_boost == 0 {
                m
            } else {
                MutationModifiers {
                    hp_adjustment: m.hp_adjustment.saturating_add(
                        hp_boost.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
                    ),
                    ..m
                }
            }
        };
        #[cfg(feature = "lua")]
        if let Some(m) = self.extra_class() {
            return with_boost(MutationModifiers {
                hearing_modifier: mods.hearing_modifier * m.modifiers.hearing_modifier,
                ..mods
            });
        }
        with_boost(mods)
    }
    /// Natural healing in HP per second. Negative is rot. Older games heal
    /// only with the progress of mutations, and every sleep is the best one.
    pub(in crate::world) fn natural_healing(&self) -> f32 {
        if self.in_wave(gates::SM_NATURAL_HEALING) {
            let rate = self.map.catalog().healing_rate();
            let health = self.needs().map_or(0, |n| n.health);
            let rest = self.rest_quality() as f32;
            return healing_rate(rate, rest, self.mutation_modifiers(), health);
        }
        if !self.mutation_progression() {
            return 0.;
        }
        let e = self.mutation_modifiers();
        let mut rate = e.healing_awake;
        if let Some(n) = self.needs.as_ref().filter(|n| n.sleeping) {
            rate = rate.max(0.) + (1. + e.healing_resting).max(0.) * (1. + n.health as f32 / 200.);
        }
        rate * self.map.catalog().healing_rate() * (1. + e.hp_modifier.clamp(-1., 0.))
    }

    /// Only a trait makes a body rot, so the bed is not asked for others.
    pub(in crate::world) fn rots(&self) -> bool {
        self.mutation_modifiers().healing_awake < 0. && self.natural_healing() < 0.
    }
}
