//! What the traits of a survivor who does not exist yet give, for the Stats
//! tab of `newcharacter.cpp`. The same rules act on the survivor in the game.
use super::{
    perks::{reading_moves, reading_rate},
    Mutations,
};
use crate::{
    character::{rust_rate, Attributes, SkillRust},
    world::carry::weight_capacity_mg,
    BodyPart, Catalog, MOVES_PER_TURN,
};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Newcomer {
    /// `get_part_hp_max( head )`.
    pub head_hp: u16,
    /// `Character::weight_capacity`, without clothes.
    pub capacity_mg: u64,
    /// `Character::rust_rate` under the world option.
    pub rust_percent: u32,
    /// `Character::read_speed( false )`: the time for a page in
    /// percent of the nominal time.
    pub read_percent: u32,
}

impl Newcomer {
    pub fn new(data: &Catalog, traits: &BTreeSet<String>, stats: Attributes) -> Self {
        let known = traits.iter().filter_map(|id| data.mutation(id));
        let effects = Mutations::combined(known.clone().map(|m| m.effects));
        let modifiers = Mutations::combined_modifiers(known.clone().map(|m| m.modifiers));
        let read = reading_moves(stats.intelligence, reading_rate(known));
        let base_mg = weight_capacity_mg(stats.strength) as f64;
        let option = data.options().text("SKILL_RUST");
        let rust = option.and_then(SkillRust::from_option);
        Self {
            head_hp: modifiers.part_limit(data.injury_rules(), BodyPart::Head, stats.strength),
            capacity_mg: (base_mg * effects.weight_capacity_modifier).round() as u64,
            rust_percent: rust_rate(rust.unwrap_or(SkillRust::Off), stats.intelligence),
            read_percent: read.max(MOVES_PER_TURN) / 60,
        }
    }
}
