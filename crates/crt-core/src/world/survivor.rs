//! Combat and stamina for a medium human with two arms and no special traits.

use std::{fmt, ops::RangeInclusive};

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::{BnSave, Item, Load, Outcome, World, MOVES_PER_TURN, PLAYER_DAMAGE};
use crate::{ArmorStats, BodyPart, Catalog, Side, WeaponStats};

/// Strength, dexterity, intelligence and perception of a new character.
const NEW_STATS: RangeInclusive<u8> = 1..=20;

/// The same abilities in a game. BN only limits them while a character is
/// created and has no upper bound later. This one leaves room for the sums
/// and products of a byte. A formula that BN stops earlier has its own limit.
/// A record that knows its world asks [`World::stat_range`] instead.
pub(crate) const STATS: RangeInclusive<u8> = 1..=100;

/// Games before this wave accepted no survivor beyond [`NEW_STATS`] and cut
/// the abilities off at a lower total.
const WIDE_STATS: u16 = 2;

/// Validate deserialized profiles against the active catalog before calculating costs.
/// World::set_survivor performs this check for simulation clients. The survivor
/// of a BN save can have higher abilities: see World::import_survivor.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Survivor {
    pub strength: u8,
    pub dexterity: u8,
    pub melee: u8,
    pub stamina: u32,
}

impl Survivor {
    pub fn new(catalog: &Catalog) -> Self {
        Self {
            strength: 8,
            dexterity: 8,
            melee: 0,
            stamina: catalog.stamina_rules().maximum,
        }
    }

    /// Check a new character.
    pub fn validate(&self, catalog: &Catalog) -> Result<()> {
        self.check(NEW_STATS, catalog.stamina_rules().maximum)
    }

    /// Check a survivor in play. The caller compares the abilities with the
    /// ones the game started with, so the wave does not matter here.
    pub(super) fn validate_with_max(&self, maximum: u32) -> Result<()> {
        self.check(STATS, maximum)
    }

    fn check(&self, stats: RangeInclusive<u8>, maximum: u32) -> Result<()> {
        for (name, value) in [("strength", self.strength), ("dexterity", self.dexterity)] {
            ensure!(stats.contains(&value), "{name} must be in {stats:?}");
        }
        ensure!(self.melee <= 10, "melee must be in 0..=10");
        ensure!(self.stamina <= maximum, "stamina must be in 0..={maximum}");
        Ok(())
    }

    pub fn is_winded(self, maximum: u32) -> bool {
        u64::from(self.stamina) * 4 < u64::from(maximum)
    }

    pub(super) fn stamina_ratio(self, maximum: u32) -> f32 {
        self.stamina.min(maximum) as f32 / maximum.max(1) as f32
    }

    /// Character::attack_cost in src/melee.cpp. Only the first half of the base cost
    /// and encumbrance scale with fatigue. This preview assumes one worn item.
    pub fn attack_cost(
        self,
        weapon: Option<WeaponStats>,
        armor: Option<ArmorStats>,
        maximum: u32,
    ) -> u32 {
        let torso = armor.map_or(0, |a| a.encumbrance_on(BodyPart::Torso));
        // Either side has the same total burden for a single shield.
        let hands = armor.map_or(0, |a| {
            [Side::Left, Side::Right]
                .into_iter()
                .filter(|&side| a.covers_hand(side, Some(Side::Left)))
                .map(|side| a.encumbrance_hand(side))
                .sum()
        });
        self.swing_cost(
            weapon,
            maximum,
            torso + hands / 2,
            armor.is_some_and(ArmorStats::restricts_hands),
        )
    }

    pub(in crate::world) fn swing_cost(
        self,
        weapon: Option<WeaponStats>,
        maximum: u32,
        encumbrance: u32,
        restricted: bool,
    ) -> u32 {
        let base = weapon.map_or(65, |w| w.attack_cost);
        let half = base / 2;
        let fatigue = 1.0 + ((0.25 - self.stamina_ratio(maximum)) * 4.0).max(0.0);
        // Public callers can construct stats outside the catalog's u16 base cost limit.
        let skill_cost = u64::from(half) * u64::from(15_u8.saturating_sub(self.melee)) / 15;
        let mut cost = (((half + encumbrance) as f32 * fatigue) as u64 + skill_cost)
            .saturating_sub(u64::from(self.dexterity));
        // BN grants a two-arm speed bonus only when one hand would suffice.
        if weapon.is_some_and(|w| {
            base > 100
                && !restricted
                && !w.always_two_handed
                && w.weight_mg / 113_000 <= u32::from(self.strength) * 4
        }) {
            // std::pow(int, float) promotes both arguments to double.
            cost = (cost as f64).powf(f64::from(0.975_f32)) as u64;
        }
        cost.clamp(25, u64::from(u32::MAX)) as u32
    }

    /// Character::get_melee_stamina_cost plus the 50-point floor in melee_attack.
    pub fn stamina_cost(self, weapon: Option<WeaponStats>, armor: Option<ArmorStats>) -> u32 {
        let arms = armor.map_or(0, |a| {
            if a.is_shield() {
                u32::from(a.encumbrance)
            } else {
                a.encumbrance_on(BodyPart::ArmL) + a.encumbrance_on(BodyPart::ArmR)
            }
        });
        self.swing_stamina(weapon, arms)
    }

    fn swing_stamina(self, weapon: Option<WeaponStats>, arms: u32) -> u32 {
        let weight = weapon.map_or(0, |w| w.weight_mg / 16_000);
        let skill = ((30.0 - f32::from(self.melee)) / 30.0).max(0.667);
        let strength = 0.75 + 1.0 / (2.0 + f32::from(self.strength) * 0.25);
        (((weight + arms * 2 + 50) as f32 * skill * strength) as u32).max(50)
    }
}

/// One of the four abilities of a survivor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ability {
    Strength,
    Dexterity,
    Intelligence,
    Perception,
}

/// A BN survivor with an ability that the game does not accept. The client
/// words this refusal in the language of the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AbilityOutOfRange {
    pub ability: Ability,
    pub value: i64,
    pub min: u8,
    pub max: u8,
}

impl fmt::Display for AbilityOutOfRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self.ability {
            Ability::Strength => "strength",
            Ability::Dexterity => "dexterity",
            Ability::Intelligence => "intelligence",
            Ability::Perception => "perception",
        };
        let Self {
            value, min, max, ..
        } = self;
        write!(f, "{name} must be from {min} to {max}, not {value}")
    }
}

impl std::error::Error for AbilityOutOfRange {}

/// Accept a value of any size, so that the refusal can name the ability.
pub(super) fn check_ability(
    ability: Ability,
    value: i64,
    range: &RangeInclusive<u8>,
) -> Result<u8, AbilityOutOfRange> {
    u8::try_from(value)
        .ok()
        .filter(|n| range.contains(n))
        .ok_or(AbilityOutOfRange {
            ability,
            value,
            min: *range.start(),
            max: *range.end(),
        })
}

fn stat_range(wide: bool) -> RangeInclusive<u8> {
    if wide {
        STATS
    } else {
        NEW_STATS
    }
}

impl BnSave {
    /// The abilities that the rules of this import accept.
    pub(super) fn stat_range(&self) -> RangeInclusive<u8> {
        stat_range(self.in_wave(WIDE_STATS))
    }
}

impl World<'_> {
    /// Opt in before the first paid action. Legacy worlds keep base item timings.
    pub fn set_survivor(&mut self, survivor: Survivor) -> Result<()> {
        survivor.validate(self.map.catalog())?;
        self.replace_survivor(survivor)
    }

    /// Take over the survivor of a BN save, whose abilities may be higher
    /// than those of a new character. World::import_bn_save does the rest.
    pub fn import_survivor(&mut self, save: &BnSave) -> Result<()> {
        let catalog = self.map.catalog();
        let survivor = save.profile().survivor(catalog);
        survivor.check(save.stat_range(), catalog.stamina_rules().maximum)?;
        self.replace_survivor(survivor)
    }

    fn replace_survivor(&mut self, survivor: Survivor) -> Result<()> {
        ensure!(
            self.injuries.is_none(),
            "cannot replace a survivor with active injury rules"
        );
        ensure!(
            self.elapsed_moves == 0,
            "cannot set survivor after play begins"
        );
        ensure!(
            self.lua_stats.is_none(),
            "cannot replace a survivor after Lua initialization"
        );
        self.survivor = Some(survivor);
        self.running = false;
        self.stopped_running = false;
        Ok(())
    }

    /// The abilities a survivor of this game can start with.
    pub(super) fn stat_range(&self) -> RangeInclusive<u8> {
        stat_range(self.in_wave(WIDE_STATS))
    }

    /// The highest total after mutations, implants and effects. Games before
    /// the common limit keep the `old` one of the place that asks.
    pub(super) fn stat_limit(&self, old: u8) -> u8 {
        if self.in_wave(WIDE_STATS) {
            *STATS.end()
        } else {
            old
        }
    }

    pub fn survivor(&self) -> Option<Survivor> {
        self.survivor
    }

    pub fn stamina_max(&self) -> u32 {
        self.survivor_stamina_rules().maximum
    }

    pub(super) fn recover_symptom_stamina(&mut self, second: u64) {
        let rules = self.survivor_stamina_rules();
        let stim = if self.in_wave(super::gates::SM_DRUGS) {
            self.needs().map_or(0, |n| n.stimulant)
        } else {
            0
        };
        let gain = if stim != 0 {
            let (stamina, max) = self
                .survivor
                .map_or((0, rules.maximum), |s| (s.stamina, rules.maximum));
            super::consumption::stamina_gain(rules.regen, stim, stamina, max, second)
        } else {
            rules.regen
        };
        if let Some(s) = &mut self.survivor {
            s.stamina = s.stamina.saturating_add(gain).min(rules.maximum);
        }
    }

    pub(super) fn survivor_stamina_rules(&self) -> crate::StaminaRules {
        let mut rules = self.map.catalog().stamina_rules();
        rules.regen = self.mouth_stamina_regen(rules.regen);
        #[cfg(feature = "lua")]
        if self
            .lua_rpg()
            .is_some_and(|r| r.selected_traits().next().is_some())
        {
            let multiplier: f32 = self
                .selected_rpg_mutations()
                .filter_map(|m| m.selection.max_stamina_modifier)
                .product();
            let extra: f32 = self
                .selected_rpg_mutations()
                .map(|m| m.selection.stamina_regen_modifier)
                .sum();
            return crate::StaminaRules {
                maximum: ((rules.maximum as f32 * multiplier) as u32).max(rules.maximum / 10),
                regen: (rules.regen as f32 * (multiplier + extra)) as u32,
                ..rules
            };
        }
        rules
    }

    pub fn attack_cost(&self) -> u32 {
        if self.piloting_mech() {
            return u32::from(self.ridden_animal().expect("pilot").stats.attack_cost);
        }
        self.attack_cost_for(self.weapon())
    }

    pub fn stamina_cost(&self) -> u32 {
        if self.piloting_mech() {
            return 0;
        }
        self.stamina_cost_for(self.martial_weapon(self.weapon()))
    }

    /// A shortcut selects a physical copy. Show its actual damage, or the
    /// catalog value for an item the survivor has not collected yet.
    pub fn attack_damage_for(&self, weapon: Option<Item>) -> u16 {
        if self.combat_enabled() {
            return self.combat_damage_for(weapon);
        }
        let Some(item) = weapon else {
            return PLAYER_DAMAGE;
        };
        let bonus = self
            .preferred_gear_id(item)
            .and_then(|id| self.weapon_condition(id))
            .map(|condition| condition.bashing)
            .or_else(|| self.weapon_bashing(item, 0))
            .unwrap_or(0);
        PLAYER_DAMAGE.saturating_add(bonus)
    }

    /// Swing the actual mass of a filled container or a loaded gun.
    fn swing_stats(&self, item: Item) -> Option<WeaponStats> {
        let base = self.weapon_stats(item)?;
        if self.item_definition(item)?.container.is_none()
            && !(self.ranged_enabled()
                && (self.map.catalog().gun_stats(item).is_some() || self.ups_gun(item).is_some()))
        {
            return Some(base);
        }
        let Some(id) = self.preferred_gear_id(item) else {
            return Some(base);
        };
        let (weight, volume) = self.dimensions(self.instance(id)?);
        Some(base.with_dimensions(weight, volume))
    }

    /// Preview a weapon or bare hands with the currently worn armor.
    pub fn attack_cost_for(&self, weapon: Option<Item>) -> u32 {
        let rate = self
            .technique_for(weapon)
            .filter(|t| !self.martial_techniques_enabled() || !t.effects.critical_only)
            .map_or(100, |t| t.cost_percent);
        self.attack_cost_at_rate(self.martial_weapon(weapon), rate)
    }
    pub(super) fn attack_cost_at_rate(&self, weapon: Option<Item>, rate: u16) -> u32 {
        let bonuses = self.martial_bonuses(weapon, self.elapsed_moves);
        let weapon = weapon.and_then(|i| self.swing_stats(i));
        let cost = match self.survivor {
            Some(s) => {
                let torso = self.clothing_encumbrance(BodyPart::Torso);
                let hands = self.hand_encumbrance(Side::Left) + self.hand_encumbrance(Side::Right);
                s.swing_cost(
                    weapon,
                    self.stamina_max(),
                    torso + hands / 2,
                    self.hands_restricted(),
                )
            }
            None => weapon.map_or(MOVES_PER_TURN, |w| w.attack_cost),
        };
        let modifier = self.mutation_effects().attackcost_modifier;
        let cost = if modifier == 1. {
            cost
        } else {
            ((cost as f32 * modifier) as u32).max(1)
        };
        let cost = bonuses.attack_cost(cost);
        if rate == 100 {
            return cost;
        }
        (u64::from(cost) * u64::from(rate) / 100).clamp(1, u64::from(u32::MAX)) as u32
    }

    /// Stamina charged per successful attack, before any turn recovery.
    pub fn stamina_cost_for(&self, weapon: Option<Item>) -> u32 {
        self.survivor.map_or(0, |s| {
            s.swing_stamina(
                weapon.and_then(|i| self.swing_stats(i)),
                self.arm_encumbrance(Side::Left) + self.arm_encumbrance(Side::Right),
            )
        })
    }

    /// Return whether symptom processing will recover stamina one turn at
    /// a time. Decide before the environment can add or remove a haze field.
    pub(super) fn advance_stamina(
        &mut self,
        result: Outcome,
        moves: u32,
        turns: u64,
        load: Load,
        reach: bool,
    ) -> bool {
        let Some(mut s) = self.survivor else {
            return false;
        };
        let rules = self.survivor_stamina_rules();
        let burn = match result {
            Outcome::Hit | Outcome::Killed | Outcome::Missed => {
                if reach {
                    self.stamina_cost_for(self.weapon())
                } else {
                    self.stamina_cost()
                }
            }
            Outcome::Moved if !self.is_riding() => {
                s.loaded_move_burn(moves, rules, self.running, load)
            }
            _ => 0,
        };
        // A depleted survivor can still swing. Clamp the charge before recovering.
        s.stamina = s.stamina.saturating_sub(burn);
        if result == Outcome::Moved && moves > 0 && !self.is_riding() {
            self.strain_under_load(load, s.stamina == 0);
        }
        // game::on_move_effects checks after the step, before any turn recovery.
        // A stationary action such as a strike cannot trigger this transition.
        if result == Outcome::Moved && self.running && !s.can_run(rules.maximum) {
            self.running = false;
            self.stopped_running = true;
        }
        // When timed symptoms can spend stamina, recover once before
        // each roll. Bulk recovery would lose intervening gains at the cap.
        let first = self.elapsed_moves / u64::from(super::MOVES_PER_TURN) - turns;
        let per_turn = self.timed_symptoms_at(first)
            || self.fungal_symptoms_at(first)
            || self.fungal_infections_enabled()
                && self.field_at(self.player, crate::FieldKind::FungalHaze) > 0
            || self.in_wave(super::gates::SM_DRUGS)
                && self.needs().is_some_and(|n| n.stimulant != 0);
        if !per_turn {
            s.stamina = (u64::from(s.stamina) + turns * u64::from(rules.regen))
                .min(u64::from(rules.maximum)) as u32;
        }
        self.survivor = Some(s);
        per_turn
    }
}
