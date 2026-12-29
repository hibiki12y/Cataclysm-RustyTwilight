//! What the body of the survivor changes about the senses of both sides: weak
//! eyes, sight in the dark, the looks and the scent. BN `character.cpp` and
//! the trait members of `mutations.json`.

use std::collections::BTreeMap;

use anyhow::{ensure, Result};

use super::{distance, World, SCENT, VIEW};
use crate::{catalog::Mutation, Point};

/// How far a nearsighted survivor makes anything out.
const NEARSIGHT: u16 = 4;
/// The scent strength of an ordinary human in BN.
const HUMAN: i32 = 500;
/// Why a far-sighted survivor cannot read a book or a screen.
pub(in crate::world) const EYES_WONT_FOCUS: &str = "your eyes won't focus without reading glasses";

/// How the survivor smells to a monster.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Scent {
    /// The strength at the own square.
    pub(super) strength: u8,
    /// The BN scent type.
    pub(super) kind: String,
    /// Something on the skin covers the own smell.
    pub(super) masked: bool,
}

impl Default for Scent {
    fn default() -> Self {
        Self {
            strength: SCENT,
            kind: "sc_human".into(),
            masked: false,
        }
    }
}

/// The scent of traits in the order of their ids: the strongest intensity
/// replaces the human one, masks add to it and modifiers scale the sum.
fn scent_of<'m>(traits: impl Iterator<Item = &'m Mutation> + Clone) -> Scent {
    let values = traits.clone().map(|m| &m.traits);
    let base = values.clone().filter_map(|t| t.scent_intensity).max();
    let mask: i32 = values.clone().filter_map(|t| t.scent_mask).sum();
    let factor: f32 = values.map(|t| t.values.scent_modifier).product();
    let norm = (base.unwrap_or(HUMAN).saturating_add(mask) as f32 * factor).max(0.);
    let kind = traits.filter_map(|m| m.traits.scent_type.as_ref()).last();
    let mut scent = Scent {
        strength: (f32::from(SCENT) * norm / HUMAN as f32).min(255.) as u8,
        ..Scent::default()
    };
    if let Some(kind) = kind {
        scent.kind.clone_from(kind);
    }
    scent
}

impl<'a> World<'a> {
    /// Whether the rules of the senses of the body apply.
    pub(in crate::world) fn keen_senses(&self) -> bool {
        self.in_wave(crate::world::gates::SM_SENSES) && self.senses_enabled()
    }

    /// The mutations in force and the traits of the start, each once.
    fn born_traits(&self) -> impl Iterator<Item = &'a Mutation> + Clone {
        let data = self.map.catalog();
        let started = self
            .training()
            .into_iter()
            .flat_map(|t| t.traits())
            .filter_map(|id| data.mutation(id));
        let traits: BTreeMap<&str, &Mutation> = self
            .mutations()
            .chain(started)
            .map(|m| (m.id.as_str(), m))
            .collect();
        traits.into_values().collect::<Vec<_>>().into_iter()
    }

    fn born_with(&self, id: &str) -> bool {
        self.has_mutation(id) || self.training().is_some_and(|t| t.has_trait(id))
    }

    fn contact_lenses(&self) -> bool {
        self.native_modifiers().any(|e| e.id == "contacts")
    }

    /// Short sight without glasses, lenses or a bionic eye.
    pub fn nearsighted(&self) -> bool {
        self.keen_senses()
            && self.born_with("MYOPIC")
            && !self.wears("FIX_NEARSIGHT")
            && !self.contact_lenses()
            && !self.has_bionic("bio_eye_optic")
    }

    /// Far sight without reading glasses, or lenses in a campaign that has
    /// them. It troubles the hands: melee hits and work on small parts.
    pub fn farsighted(&self) -> bool {
        self.born_with("HYPEROPIC")
            && !self.wears("FIX_FARSIGHT")
            && !(self.keen_senses() && self.contact_lenses())
    }

    /// Far sight that keeps the survivor from a book or a screen.
    pub fn cannot_read_small(&self) -> bool {
        self.keen_senses() && self.farsighted() && !self.has_bionic("bio_eye_optic")
    }

    /// Refuse to read a book or a screen with far sight.
    pub(in crate::world) fn ensure_focus(&self) -> Result<()> {
        ensure!(!self.cannot_read_small(), EYES_WONT_FOCUS);
        Ok(())
    }

    /// The farthest square that weak eyes or `PER_SLIME` make out.
    pub(super) fn sight_limit(&self) -> Option<u16> {
        let near = self.nearsighted().then_some(NEARSIGHT);
        let slime = (self.in_wave(crate::world::gates::SM_TRAIT_SYMPTOMS)
            && self.has_mutation("PER_SLIME"))
        .then_some(crate::world::suffer::traits::PER_SLIME_SIGHT_LIMIT);
        match (near, slime) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// BN's sum of how ugly the traits make the survivor. NPCs and animals
    /// ask for it.
    pub fn ugliness(&self) -> i32 {
        self.born_traits().map(|m| m.traits.values.ugliness).sum()
    }

    pub(super) fn own_scent(&self) -> Scent {
        if self.scent_masked() {
            return Scent {
                strength: 0,
                ..Scent::default()
            };
        }
        if !self.keen_senses() {
            return Scent::default();
        }
        let mut scent = scent_of(self.born_traits());
        if let Some(kind) = self.masking_scent() {
            scent.kind = kind.to_owned();
            scent.masked = true;
        }
        scent
    }

    /// The dark sight of switched on night vision goggles.
    pub(super) fn goggle_sight(&self) -> f32 {
        if !self.keen_senses() {
            0.
        } else if self.wears("GNVE_EFFECT") {
            18.
        } else if self.wears("GNV_EFFECT") {
            10.
        } else {
            0.
        }
    }

    /// Whether a trait, a bionic, a device, or a powered recon mech shows warmth.
    pub fn infrared(&self) -> bool {
        self.senses_enabled()
            && (self.mech_recon_vision()
                || (self.keen_senses()
                    && (self
                        .born_traits()
                        .any(|m| m.traits.special_vision.contains("INFRARED"))
                        || self
                            .installed_bionics()
                            .any(|(b, _)| b.infrared && self.bionic_active(&b.id))
                        || self.relic_infrared())))
    }

    /// The warm creatures that only their warmth shows. They are not in view.
    pub fn warmth(&self) -> Vec<Point> {
        if !self.infrared()
            || self.sight().blinded
            || self.needs.as_ref().is_some_and(|n| n.sleeping)
            || self.bionic_active("bio_blindfold")
        {
            return Vec::new();
        }
        let shell = self.mutation_powered("SHELL2");
        let reach = if shell {
            2
        } else {
            self.sight_limit().unwrap_or(VIEW)
        };
        let monsters = self
            .monsters()
            .iter()
            .filter(|m| {
                m.definition
                    .or_else(|| self.monster_definition(m.kind))
                    .is_some_and(|d| d.flags.contains("WARM"))
            })
            .map(|m| m.position);
        let people = self
            .npcs()
            .filter(|n| n.alive() && n.zone == self.active_zone())
            .map(|n| n.position);
        let mut found: Vec<_> = monsters
            .chain(people)
            .filter(|&p| distance(self.player, p) <= reach && !self.can_see(p))
            .filter(|&p| self.clear_line(p))
            .collect();
        found.sort_by_key(|p| (p.y, p.x));
        found.dedup();
        found
    }

    /// Nothing solid and no dense field stands between the survivor and `p`.
    fn clear_line(&self, p: Point) -> bool {
        self.senses
            .as_ref()
            .is_some_and(|s| s.unobstructed(&self.map, self.player, p))
            && self
                .environment
                .as_ref()
                .map_or(true, |e| e.unobscured(&self.map, self.player, p))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{character::CharacterProfile, Calendar, Catalog, MapSpec, Survivor, Wave};
    use serde_json::json;

    /// What: `PER_SLIME` caps sight distance at 6 (BN `character.cpp:2121`) and
    /// scales hearing deterministically by `1.0` or `2.0` (`character.cpp:12397`)
    /// only when `SM_TRAIT_SYMPTOMS` is open. How: compare `Wave::CURRENT` and
    /// `0.209.0` worlds with `PER_SLIME` (and `MYOPIC` for `min(4, 6)`).
    #[test]
    fn per_slime_caps_sight_at_six_and_scales_hearing_one_or_two() {
        let data = crate::catalog::checkout::data();
        let make = |wave, traits: &[&str]| {
            let spec: MapSpec =
                serde_json::from_value(json!({"rows": ["..."], "fill_ter": "t_floor"})).unwrap();
            let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 0 }).unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(Survivor::new(data)).unwrap();
            let calendar = Calendar::new(0, 12, 30).unwrap();
            w.enable_senses(calendar).unwrap();
            w.enable_environment(calendar, 42).unwrap();
            w.enable_mutations(traits).unwrap();
            w
        };
        let slime = make(Wave::CURRENT, &["PER_SLIME"]);
        assert_eq!(slime.sight_limit(), Some(6));
        let h = slime.hearing_ability();
        assert!(h == 1.0 || h == 2.0, "unexpected hearing_ability={h}");
        assert_eq!(slime.hearing_ability(), h);

        let both = make(Wave::CURRENT, &["PER_SLIME", "MYOPIC"]);
        assert_eq!(both.sight_limit(), Some(4));

        let old = make(Wave::of_release("0.209.0").unwrap(), &["PER_SLIME"]);
        assert_eq!(old.sight_limit(), None);
        assert_eq!(old.hearing_ability(), 1.0);
    }

    /// `born_traits` merges starting training traits with active mutations,
    /// deduplicating overlapping IDs via `BTreeMap` across `ugliness`,
    /// `own_scent`, and `infrared`.
    #[test]
    fn born_traits_combines_starting_traits_and_mutations() {
        let rows = json!([
            {"type":"terrain","id":"ground","name":"ground","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"mutation","id":"UGLY_TEST","name":{"str":"Ugly"},"points":-1,"description":"x","ugliness":3,"scent_mask":100},
            {"type":"mutation","id":"IR_TEST","name":{"str":"Infrared"},"points":1,"description":"x","mut_enchantments":[{"special_vision":["INFRARED"]}],"scent_type":"sc_weird"}
        ]);
        let data = Box::leak(Box::new(Catalog::from_json(&rows.to_string()).unwrap()));
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["...","...","..."],"fill_ter":"ground"}))
                .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 1 }).unwrap();
        let survivor = Survivor::new(data);
        let mut profile = CharacterProfile::valley(survivor, 0);
        profile.traits.insert("UGLY_TEST".into());
        profile.traits.insert("IR_TEST".into());
        w.set_survivor(survivor).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_senses(Calendar::new(0, 12, 30).unwrap()).unwrap();
        w.enable_training(&profile).unwrap();
        // Overlapping UGLY_TEST must only count once.
        w.enable_mutations(&["UGLY_TEST"]).unwrap();
        assert_eq!(w.ugliness(), 3);
        let scent = w.own_scent();
        assert_eq!(scent.kind, "sc_weird");
        assert!(scent.strength > SCENT);
        assert!(w.infrared());
    }
}
