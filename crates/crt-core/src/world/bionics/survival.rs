//! Implants that keep a survivor alive, and the data of the faulty ones.
//! Every rule here is new: [`World::survival_implants`] is false in an older
//! game, which has none of these devices.

use super::super::{gates, World, MOVES_PER_TURN};
use super::Bionics;
use crate::catalog::{added_kind, Kind};
use crate::{Bionic, BodyPart};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

/// BN `bio_water_extractor`: one charge of water for this much of a corpse.
const CHARGE_ML: u64 = 500;
/// What `bio_blood_filter` removes, with BN's `meth` at the end.
pub(in crate::world) const FILTERED: [&str; 25] = [
    "adrenaline",
    "fungus",
    "dermatik",
    "bloodworms",
    "poison",
    "stung",
    "badpoison",
    "pkill1",
    "pkill2",
    "pkill3",
    "pkill_l",
    "drunk",
    "cig",
    "cocaine_high",
    "weed_high",
    "hallu",
    "visuals",
    "pblue",
    "iodine",
    "datura",
    "took_xanax",
    "took_prozac",
    "took_prozac_bad",
    "took_flumed",
    "meth",
];

/// What a device last did on its own. A fresh motion alert also interrupts work.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum SignKind {
    MotionAlarm,
    Scrubbed,
    Pixelated,
    Spasm,
    Shaking,
    Itching,
    Scratching,
    Discharged,
    Glowing,
    PoweredDown,
    /// The holders press the breath out of the survivor.
    Breathless,
    Crushed,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ImplantSign {
    pub kind: SignKind,
    /// Seconds since the start of the game.
    pub second: u64,
}

/// The charges of water in a whole body of `volume_ml`.
pub(in crate::world) fn whole_water(volume_ml: u64) -> u16 {
    (volume_ml / CHARGE_ML).min(u64::from(u16::MAX - 1)) as u16
}

/// BN `item::corpse_volume`: butchery takes a share of the body.
pub(in crate::world) fn marked_volume(volume_ml: u64, marked: impl Fn(&str) -> bool) -> u64 {
    let mut ml = volume_ml;
    if marked("QUARTERED") {
        ml /= 4;
    }
    if marked("FIELD_DRESS") || marked("FIELD_DRESS_FAILED") {
        ml = ml * 3 / 4;
    }
    for mark in ["GIBBED", "SKINNED"] {
        if marked(mark) {
            ml = ml * 85 / 100;
        }
    }
    ml
}

/// BN `calc_needs_rates` with `bio_recycler`: half a unit less, never below
/// half a unit and never more than before.
pub(in crate::world) fn recycled(rate: f32) -> f32 {
    rate.min((rate - 0.5).max(0.5))
}

impl World<'_> {
    /// Whether this game has the rules of these implants.
    pub(in crate::world) fn survival_implants(&self) -> bool {
        self.in_wave(gates::SM_BIONIC_SURVIVAL)
            && self.map.catalog().implant_rules()
            && self.bionics.is_some()
    }

    fn survival_modules(&self) -> impl Iterator<Item = &Bionic> {
        let on = self.survival_implants();
        self.installed_bionics()
            .filter(move |(b, _)| on && added_kind(&b.id).is_some())
            .map(|(b, _)| b)
    }

    /// Whether the player can run the device once.
    pub fn bionic_runs(&self, b: &Bionic) -> bool {
        (b.id == "bio_blood_anal" && self.has_blood_analyzer())
            || (self.survival_implants()
                && added_kind(&b.id) == Some(Kind::Once)
                && self.has_bionic(&b.id))
            || self.bionic_sense_runs(b)
    }

    /// BN removes a canceled trait at the operation and never gives it back.
    pub(crate) fn trait_cancelled(&self, id: &str) -> bool {
        if !self.survival_implants() {
            return false;
        }
        let data = self.map.catalog();
        let cancels = |module: &str| {
            added_kind(module).is_some()
                && data
                    .bionic(module)
                    .is_some_and(|b| b.extras.canceled_mutations.iter().any(|t| t == id))
        };
        self.installed_bionics().any(|(b, _)| cancels(&b.id))
            || self.operations().is_some_and(|o| o.installed_ever(cancels))
    }

    /// Faulty implants and deployed shock absorbers burden a BN body part.
    pub fn implant_encumbrance(&self, part: &str) -> u32 {
        self.survival_modules()
            .flat_map(|b| &b.extras.encumbrance)
            .filter(|(id, _)| id == part)
            .map(|&(_, n)| u32::from(n))
            .sum::<u32>()
            .saturating_add(self.absorber_encumbrance(part))
    }

    pub(in crate::world) fn implant_food_fun(&self) -> i32 {
        self.survival_modules()
            .map(|b| i32::from(b.extras.food_fun))
            .sum()
    }

    pub(in crate::world) fn sleeps_through_damage(&self) -> bool {
        self.survival_modules().any(|b| b.extras.no_damage_wake)
    }

    pub(in crate::world) fn sleeps_through_cold(&self) -> bool {
        self.survival_modules().any(|b| b.extras.no_thermal_wake)
    }

    pub(in crate::world) fn recycles(&self) -> bool {
        self.survival_implants() && self.has_bionic("bio_recycler")
    }

    pub(in crate::world) fn breeds_leukocytes(&self) -> bool {
        self.survival_implants() && self.bionic_active("bio_leukocyte")
    }

    /// Whether the blood filter took this effect of a BN save away. Such an
    /// effect never comes back, because play cannot start it.
    pub(in crate::world) fn filtered_out(&self, id: &str) -> bool {
        self.bionics.as_ref().is_some_and(|b| b.filtered) && FILTERED.contains(&id)
    }

    pub fn implant_sign(&self) -> Option<ImplantSign> {
        self.bionics.as_ref()?.sign
    }

    pub(in crate::world) fn show_sign(&mut self, kind: SignKind, second: u64) {
        if let Some(state) = &mut self.bionics {
            // A faulty implant must not hide an alert in the same turn.
            if !state
                .sign
                .is_some_and(|s| s.kind == SignKind::MotionAlarm && s.second == second)
            {
                state.sign = Some(ImplantSign { kind, second });
            }
        }
    }

    /// The power of the device, if it is installed and can be run once.
    fn once_cost(&self, id: &str) -> Result<u64> {
        let b = self.map.catalog().bionic(id).context("unknown bionic")?;
        ensure!(self.hp > 0 && self.bionic_runs(b), "cannot run this bionic");
        let cost = u64::from(b.activation_j);
        ensure!(self.bionic_power_j() >= cost, "insufficient power");
        Ok(cost)
    }

    /// BN `bio_blood_filter`. It costs its power even with nothing to remove.
    pub fn filter_blood(&mut self) -> Result<()> {
        let cost = self.once_cost("bio_blood_filter")?;
        let mut next = self.clone();
        next.change_implant_power(-(cost as i64));
        if next.ailments_enabled() {
            for id in FILTERED {
                next.end_effect(id, None)?;
            }
        }
        // A drug of a BN save can be a mood or a listed effect only.
        if let Some(training) = &mut next.training {
            training.purge_drugs(&FILTERED);
        }
        if let Some(bionics) = &mut next.bionics {
            bionics.filtered = true;
        }
        next.clear_filtered_poison();
        if next.fungal_infections_enabled() {
            next.cure_fungus();
        }
        next.clear_bloodworms();
        if let Some(needs) = &mut next.needs {
            needs.stimulant = 0;
            if let Some(symptoms) = &mut needs.effect_symptoms {
                symptoms.painkiller = 0;
            }
        }
        next.reset_aim();
        next.advance_time(next.elapsed_cost(MOVES_PER_TURN))?;
        *self = next;
        Ok(())
    }

    /// The charges of water that the extractor can still take from a body.
    pub fn water_in(&self, corpse: &crate::Corpse) -> u16 {
        let data = self.map.catalog();
        corpse.water_left.unwrap_or_else(|| {
            let cuts = corpse.carved();
            let marked = |mark: &str| match mark {
                "QUARTERED" => cuts.is_quartered(),
                "FIELD_DRESS" => cuts.is_dressed(),
                "GIBBED" => corpse.gibbed,
                "SKINNED" => cuts.part_skinned(),
                _ => false,
            };
            // Each quarter is a body of its own in BN.
            data.monster_definition(&corpse.monster).map_or(0, |d| {
                whole_water(marked_volume(d.volume_ml, marked))
                    .saturating_mul(u16::from(cuts.parts()))
            })
        })
    }

    /// Vessels with room for clean water, in inventory order: the carried ones
    /// and, as for BN `liquid_handler::consume_liquid`, those at the feet.
    pub fn water_vessels(&self) -> Vec<u64> {
        let Some(water) = self.map.catalog().item_kind("water_clean") else {
            return Vec::new();
        };
        let feet = self.in_wave(crate::gates::ITEMS_FILL_BUCKETS);
        let near = |it: &crate::ItemInstance| match it.position {
            None => true,
            Some(p) => feet && p == self.player && self.usable_here(it.id, it.position),
        };
        self.instances()
            .filter(|it| near(it) && self.remaining_charges(it.id, water) > 0)
            .map(|it| it.id)
            .collect()
    }

    /// BN `bio_water_extractor` on a body of the survivor's own square. As in
    /// BN, a body that is drained to the last charge costs no power and keeps
    /// its old record, so it can be drained again.
    pub fn extract_water(&mut self, slot: usize) -> Result<u16> {
        let cost = self.once_cost("bio_water_extractor")?;
        let corpse = self
            .corpses()
            .find(|c| c.slot == slot && c.position == self.player)
            .context("no body on this square")?;
        let found = self.water_in(corpse);
        ensure!(found > 0, "no water in this body");
        let water = self
            .map
            .catalog()
            .item_kind("water_clean")
            .context("missing clean water")?;
        let mut next = self.clone();
        let mut left = found;
        let mut filled = 0;
        for vessel in self.water_vessels() {
            let amount = left.min(next.remaining_charges(vessel, water));
            if amount == 0 {
                continue;
            }
            if next.contents(vessel).is_none() {
                next.fill_empty_vessel(vessel, water, amount)?;
            } else {
                next.top_up_vessel(vessel, amount);
            }
            left -= amount;
            filled += 1;
            if left == 0 {
                break;
            }
        }
        ensure!(filled > 0, "no container has room");
        if left > 0 {
            next.change_implant_power(-(cost as i64));
            let body = next.body_mut(slot)?.as_mut().context("unknown body")?;
            body.water_left = Some(left);
        }
        next.validate_liquid_load(self.load())?;
        next.reset_aim();
        next.advance_time(next.elapsed_cost(filled * MOVES_PER_TURN))?;
        *self = next;
        Ok(found - left)
    }
}

impl Bionics {
    /// BN takes no power in the first second after a switch is turned on.
    /// Charge that second here, without those devices.
    pub(super) fn pay_first_second(&mut self, data: &crate::Catalog) -> bool {
        let wave = self.wave;
        let Some(devices) = &mut self.devices else {
            return false;
        };
        let free = devices.take_free_switches(data, wave);
        if free.is_empty() {
            return false;
        }
        self.pay_second(data, &free);
        true
    }
}

impl World<'_> {
    pub(in crate::world) fn implant_sealing_of(&self, part: &str) -> u16 {
        self.installed_bionics()
            .filter(|(b, _)| !b.flags.contains("BIONIC_TOGGLED") || self.bionic_active(&b.id))
            .flat_map(|(b, _)| &b.env_protec)
            .filter(|(id, _)| id == part)
            .map(|&(_, n)| n)
            .fold(0, u16::saturating_add)
    }

    /// The main body part of BN's `random_body_part( true )`: a roll below
    /// 101 over the hit sizes.
    pub(in crate::world) fn itching_part(roll: u64) -> (&'static str, BodyPart) {
        let parts = [
            (45, "torso", BodyPart::Torso),
            (8, "head", BodyPart::Head),
            (12, "arm_l", BodyPart::ArmL),
            (12, "arm_r", BodyPart::ArmR),
            (12, "leg_l", BodyPart::LegL),
            (12, "leg_r", BodyPart::LegR),
        ];
        let mut below = 0;
        for (size, id, part) in parts {
            below += size;
            if roll < below {
                return (id, part);
            }
        }
        ("leg_r", BodyPart::LegR)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// BN's recycler formula on rates around its two limits.
    #[test]
    fn recycled_rates() {
        let rates = [0.4, 0.5, 0.7, 1.0, 1.5, 2.0];
        assert_eq!(rates.map(recycled), [0.4, 0.5, 0.5, 0.5, 1.0, 1.5]);
    }

    /// Corpse sizes of the measured monsters and the shares of BN's butchery
    /// marks, worked out by hand.
    #[test]
    fn water_of_a_body() {
        let sizes = [62_500, 30_000, 624, 499, 150_000];
        assert_eq!(sizes.map(whole_water), [125, 60, 1, 0, 300]);
        let quartered = |m: &str| m == "QUARTERED" || m == "SKINNED";
        assert_eq!(marked_volume(62_500, quartered), 15_625 * 85 / 100);
        assert_eq!(marked_volume(62_500, |m| m == "FIELD_DRESS"), 46_875);
    }

    /// Every roll of BN's 101 falls on a main part, at the edges of each size.
    #[test]
    fn itch_parts() {
        let ids = [0, 44, 45, 52, 53, 64, 65, 76, 77, 88, 89, 100]
            .map(|roll| World::itching_part(roll).0);
        let parts = ["torso", "head", "arm_l", "arm_r", "leg_l", "leg_r"];
        assert_eq!(
            ids.to_vec(),
            parts.iter().flat_map(|&p| [p, p]).collect::<Vec<_>>()
        );
    }
}
