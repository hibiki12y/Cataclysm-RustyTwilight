//! A class in the approved RPG module is a character mutation in BN. Keep
//! its effects separate from the purifier and from permanent profile data.
use super::{super::gates, Mutation, World};
use crate::{DamageType, MOVES_PER_TURN};

impl World<'_> {
    pub(in crate::world) fn rpg_traits_enabled(&self) -> bool {
        #[cfg(feature = "lua")]
        {
            self.lua_rpg().is_some_and(|r| r.trait_rules.is_some())
        }
        #[cfg(not(feature = "lua"))]
        {
            false
        }
    }

    #[cfg(feature = "lua")]
    pub(in crate::world) fn extra_class(&self) -> Option<&Mutation> {
        let r = self.lua_rpg()?;
        r.trait_rules?;
        let id = r.class.as_deref()?;
        self.map
            .catalog()
            .mutation(id)
            .filter(|_| !self.has_mutation(id))
    }

    #[cfg(feature = "lua")]
    pub(in crate::world) fn rpg_mutations(&self) -> impl Iterator<Item = &Mutation> + Clone {
        self.rpg_traits_enabled()
            .then(|| self.mutations())
            .into_iter()
            .flatten()
            .chain(self.extra_class())
            .chain(self.selected_rpg_mutations())
    }

    #[cfg(feature = "lua")]
    pub(in crate::world) fn selected_rpg_mutations(
        &self,
    ) -> impl Iterator<Item = &Mutation> + Clone {
        self.lua_rpg()
            .into_iter()
            .flat_map(|r| r.selected_traits())
            .filter(|id| !self.has_mutation(id))
            .filter_map(|id| self.map.catalog().mutation(id))
    }

    pub(in crate::world) fn mutation_armor(&self, kind: DamageType) -> u16 {
        #[cfg(feature = "lua")]
        if matches!(kind, DamageType::Acid | DamageType::Heat) {
            let i = usize::from(kind == DamageType::Heat);
            return self
                .selected_rpg_mutations()
                .map(|m| m.selection.elemental[i])
                .fold(0, u16::saturating_add);
        }
        self.mutation_physical_armor(kind)
    }
    pub(in crate::world) fn mending_rate(&self) -> f32 {
        if self.dressing_care().is_some() {
            return self.trait_mending();
        }
        #[cfg(feature = "lua")]
        if let Some(bonus) = self
            .selected_rpg_mutations()
            .map(|m| m.selection.mending_modifier)
            .reduce(f32::max)
        {
            return (0.25 + bonus).clamp(0., 1.);
        }
        0.25
    }
    pub(in crate::world) fn prevents_bleeding(&self) -> bool {
        #[cfg(feature = "lua")]
        if self
            .selected_rpg_mutations()
            .any(|m| m.selection.bleed_resist > 0)
        {
            return true;
        }
        self.has_spell_effect("bio_weave")
    }

    /// Raw percent before weather and lighting. BN floors the combined
    /// extreme values once, then adds posture and clamps visibility.
    pub fn survivor_visibility(&self) -> u32 {
        #[cfg(feature = "lua")]
        if self.rpg_traits_enabled() {
            let (lo, hi) = self
                .rpg_mutations()
                .map(|m| m.perks.stealth_modifier)
                .fold((0_f32, 0_f32), |(lo, hi), v| (lo.min(v), hi.max(v)));
            return (self.posture().visibility() as f32 - (lo + hi).floor()).clamp(20., 160.)
                as u32;
        }
        self.posture().visibility()
    }

    pub fn mutation_physical_armor(&self, kind: DamageType) -> u16 {
        #[cfg(feature = "lua")]
        {
            let index = match kind {
                DamageType::Bash => 0,
                DamageType::Cut => 1,
                DamageType::Stab => 2,
                DamageType::Bullet => 3,
                _ => return 0,
            };
            self.rpg_mutations()
                .map(|m| m.perks.physical[index])
                .sum::<f32>() as u16
        }
        #[cfg(not(feature = "lua"))]
        {
            let _ = kind;
            0
        }
    }

    /// Mutations affect success dice, never a permanent skill or a recipe
    /// requirement. Keep these separate from nominal recipe difficulty.
    pub fn craft_bonus_dice(&self, skill: &str) -> i16 {
        #[cfg(feature = "lua")]
        {
            self.rpg_mutations()
                .flat_map(|m| &m.perks.craft_skill_bonus)
                .filter(|(id, _)| id == skill)
                .fold(0_i16, |n, (_, delta)| n.saturating_add(*delta))
        }
        #[cfg(not(feature = "lua"))]
        {
            let _ = skill;
            0
        }
    }

    /// Whether intelligence and traits set the reading pace, as in BN.
    pub(in crate::world) fn reads_at_own_pace(&self) -> bool {
        self.rpg_traits_enabled() || self.in_wave(gates::SM_READING_SPEED)
    }

    /// Moves per nominal reading minute. The extra second for each missing
    /// point of intelligence is added after the mutation multiplier, unless a
    /// perk such as `PROF_DICEMASTER` waives the complexity penalty.
    pub fn reading_minute(&self, required: u8) -> u32 {
        self.minute_of_reading(required, 1.)
    }

    /// [`Self::reading_minute`] in the light that the survivor has here.
    /// `avatar::time_to_read` slows the pace in dim light, but not the time
    /// that a hard book adds.
    pub fn lit_reading_minute(&self, required: u8) -> u32 {
        let lit = !self.in_wave(gates::SM_READING_LIGHT);
        self.minute_of_reading(required, if lit { 1. } else { self.fine_vision() })
    }

    /// Whether it is too dark here to open a book, `avatar::get_book_reader`.
    /// A chapter that is open goes on when the light fails.
    pub fn too_dark_to_read(&self) -> bool {
        self.in_wave(gates::SM_READING_LIGHT) && !self.can_see_fine_details()
    }

    fn minute_of_reading(&self, required: u8, vision: f32) -> u32 {
        let base = self.training().map_or(8, |t| t.stats.intelligence);
        let no_penalty = self.no_reading_complexity_penalty();
        if self.reads_at_own_pace() {
            let int = self.effective_intelligence(base);
            let traits = self.mutations();
            #[cfg(feature = "lua")]
            let traits = traits
                .chain(self.extra_class())
                .chain(self.selected_rpg_mutations());
            let pace = self.reading_pace(reading_moves(int, reading_rate(traits)));
            let least = if self.in_wave(gates::SM_READING_SPEED) {
                MOVES_PER_TURN
            } else {
                0
            };
            let extra = if no_penalty {
                0
            } else {
                u32::from(required.saturating_sub(int)) * 100
            };
            return ((pace.max(least) as f32 * vision) as u32).saturating_add(extra);
        }
        let extra = if no_penalty {
            0
        } else {
            u32::from(required.saturating_sub(base).min(10)) * 600
        };
        self.reading_pace(6000) + extra
    }
}

/// `reading_speed_multiplier` of all the traits.
pub(super) fn reading_rate<'m>(traits: impl Iterator<Item = &'m Mutation>) -> f32 {
    traits.filter_map(|m| m.reading_speed).product()
}

/// `Character::read_speed` before enchantments and its lower limit.
pub(super) fn reading_moves(intelligence: u8, rate: f32) -> u32 {
    let moves = 6000 - 300 * (i32::from(intelligence) - 8);
    (moves as f32 * rate) as u32
}
