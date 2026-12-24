//! The body under the clothes: armor, weak bones and the burden of mutations.

use super::World;
use crate::world::combat::{AttackReport, Combatant};
use crate::{gates, BodyPart, BodySite, DamageType, DamageUnit, Mutation};

/// `resistances::get_effective_resist` of BN: the armor left after the
/// penetration, at the share of it that the hit meets. It takes from what
/// the outer layers left of the hit, which can be a fraction.
fn resisted(left: f32, resistance: f32, penetration: u16, percent: u16) -> f32 {
    let armor = (resistance - f32::from(penetration)).max(0.) * f32::from(percent) / 100.;
    (left - armor).max(0.)
}

impl<'a> World<'a> {
    /// Whether scales, horns and heavy limbs work as in BN.
    pub fn natural_body(&self) -> bool {
        self.in_wave(gates::SM_NATURAL_BODY)
    }

    /// Traits, the RPG class and chosen RPG traits, each once.
    pub(in crate::world) fn natural_mutations(
        &self,
    ) -> impl Iterator<Item = &Mutation> + Clone + '_ {
        let all = self.mutations();
        #[cfg(feature = "lua")]
        let all = all
            .chain(self.extra_class())
            .chain(self.selected_rpg_mutations());
        all
    }

    /// `Character::mutation_armor`: the sum over all mutations for one of
    /// the twelve parts. BN looks up STAB as CUT. A negative sum only lowers
    /// what other mutations give, it never adds damage.
    pub fn mutation_resistance(&self, site: BodySite, kind: DamageType) -> f32 {
        let kind = match kind {
            DamageType::True => return 0.,
            DamageType::Stab => DamageType::Cut,
            kind => kind,
        };
        self.natural_mutations()
            .filter_map(|m| m.traits.armor.get(&site)?.get(&kind))
            .sum::<f32>()
            .max(0.)
    }

    /// `Character::passive_absorb_hit` and the bones that follow it: mutation
    /// armor, implants and martial arts, in that order. Only mutation armor
    /// meets the penetration and the share of the armor. Takes and returns
    /// the damage before the last multiplier. New games only.
    pub(in crate::world) fn passive_protect(
        &self,
        site: BodySite,
        part: BodyPart,
        unit: &DamageUnit,
        mut left: f32,
        percent: u16,
    ) -> f32 {
        if left > 0. {
            left = resisted(
                left,
                self.mutation_resistance(site, unit.kind),
                unit.penetration,
                percent,
            );
        }
        let implants: u32 = self
            .installed_bionics()
            .filter_map(|(b, _)| {
                let table = match unit.kind {
                    DamageType::Bash => &b.bash_protec,
                    DamageType::Cut | DamageType::Stab => &b.cut_protec,
                    DamageType::Bullet => &b.bullet_protec,
                    _ => return None,
                };
                table.iter().find(|(id, _)| id == part.id())
            })
            .map(|(_, n)| u32::from(*n))
            .sum();
        let arts = self.current_bonuses().damage(unit.kind).armor.max(0);
        left = (left - implants as f32 - arts as f32).max(0.);
        (f64::from(left) * self.bone_factor(unit.kind)) as f32
    }

    /// Light and hollow bones multiply the bashing damage that armor leaves.
    /// Always 1 without the natural body rules.
    pub(in crate::world) fn bone_factor(&self, kind: DamageType) -> f64 {
        if kind != DamageType::Bash || !self.natural_body() {
            return 1.;
        }
        let has = |id| self.natural_mutations().any(|m| m.id == id);
        let light = if has("LIGHT_BONES") { 1.4 } else { 1. };
        light * if has("HOLLOW_BONES") { 1.8 } else { 1. }
    }

    /// How far weak bones can lift a logged hit on the survivor above the
    /// damage of its source, for the checks of a restored record.
    pub(in crate::world) fn bone_bound(&self, attack: &AttackReport, kind: DamageType) -> f64 {
        if attack.defender != Combatant::Player {
            1.
        } else if self.natural_body() && self.mutation_progression() {
            // A mutation of the same action can have removed the bones.
            if kind == DamageType::Bash {
                1.4 * 1.8
            } else {
                1.
            }
        } else {
            self.bone_factor(kind)
        }
    }

    /// `Character::mut_cbm_encumb` without implants: the burden of the
    /// mutations before athletics. A covered burden needs a worn item that is
    /// not oversized on the part.
    pub(in crate::world) fn mutation_burden(&self, site: BodySite) -> i32 {
        let mut covered = None;
        self.natural_mutations()
            .map(|m| {
                let mut n = m.traits.encumbrance_always.get(&site).map_or(0, |&n| n);
                if let Some(&extra) = m.traits.encumbrance_covered.get(&site) {
                    if *covered.get_or_insert_with(|| self.flag_covers(site, "OVERSIZE")) {
                        n = n.saturating_add(extra);
                    }
                }
                n
            })
            .fold(0, i32::saturating_add)
    }
}

#[cfg(test)]
mod tests {
    use super::resisted;

    /// What: the order of penetration, share and layers. Why: BN keeps the
    /// fraction and truncates once. How: the numbers of
    /// `get_effective_resist` on one hit of 20.
    #[test]
    fn penetration_and_percent_follow_bn() {
        assert_eq!(resisted(20., 10., 4, 50) as u16, 17);
        assert_eq!(resisted(20., 3., 0, 50), 18.5);
        assert_eq!(resisted(resisted(20., 3., 0, 50), 3., 0, 50), 17.);
        assert_eq!(resisted(5., 2., 4, 100), 5.);
        assert_eq!(resisted(5., 12., 0, 100), 0.);
    }
}
