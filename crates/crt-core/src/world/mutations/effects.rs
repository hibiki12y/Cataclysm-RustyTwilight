//! Derive the effect cache solely from active branches. Saved base abilities
//! remain available for profile validation and for reversible upgrades.
use super::{Catalog, Mutations, World};
use crate::{MutationModifiers, StatModifier};

impl Mutations {
    pub(super) fn update_modifiers(&mut self, data: &Catalog) {
        let traits = self
            .active
            .iter()
            .map(|id| data.mutation(id).expect("known").modifiers);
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
        self.modifiers = MutationModifiers {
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
        };
    }
}

impl World<'_> {
    pub fn mutation_modifiers(&self) -> MutationModifiers {
        let mods = self
            .mutations
            .as_ref()
            .map_or_else(Default::default, |s| s.modifiers);
        #[cfg(feature = "lua")]
        if let Some(m) = self.extra_class() {
            return MutationModifiers {
                hearing_modifier: mods.hearing_modifier * m.modifiers.hearing_modifier,
                ..mods
            };
        }
        mods
    }
    pub(in crate::world) fn mutation_healing(&self) -> f32 {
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
}
