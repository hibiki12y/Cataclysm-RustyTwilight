//! map::monster_in_field. Keep different field types independent, so
//! a fireproof monster in mixed gas and flames can still inhale the gas.
use super::{roll, DamageType, FieldKind, World};
use crate::{catalog::Threat, world::death::KillCredit, MonsterDefinition};
use std::collections::BTreeMap;

#[derive(Default)]
struct Contact {
    damage: u16,
    moves: u16,
    haze: u16,
    /// Seconds of fire. Zero still sets the creature alight.
    ignition: Option<u16>,
    /// Seconds of acid corrosion (BN `map_field.cpp:645-652`).
    corrode: Option<u16>,
    fungicide: u16,
}

fn heat_modifier(def: Option<&MonsterDefinition>) -> i16 {
    let Some(d) = def else { return 0 };
    let any = |set: &[&str]| set.iter().any(|m| d.combat.materials.contains(*m));
    3 * i16::from(any(&["flesh", "iflesh"]))
        + 12 * i16::from(any(&["veggy"]))
        + 20 * i16::from(any(&[
            "liquid", "paper", "powder", "wood", "cotton", "wool",
        ]))
        - 20 * i16::from(any(&["stone", "kevlar", "steel"]))
}

impl World<'_> {
    /// monster::will_move_to uses three nested awareness levels. Only
    /// complex avoidance checks the creature's resistance to other fields.
    pub(in crate::world) fn avoids_field(
        &self,
        actor: &crate::Monster<'_>,
        p: crate::Point,
    ) -> bool {
        let gait = self.in_wave(crate::world::gates::COMBAT_MONSTER_GAIT);
        let companion = gait || self.native_pet_push_enabled() && actor.friendly_animal();
        self.avoids_field_as(actor, p, companion)
    }

    /// `own` also reads the flags under the `PATH_` names of the data.
    pub(in crate::world) fn avoids_field_as(
        &self,
        actor: &crate::Monster<'_>,
        p: crate::Point,
        own: bool,
    ) -> bool {
        let mut fields = self.fields_at(p).peekable();
        if fields.peek().is_none() {
            return false;
        }
        let Some(def) = actor
            .definition
            .or_else(|| self.monster_definition(actor.kind))
        else {
            return false;
        };
        use crate::catalog::flags::MonSpecies;
        // BN serializes MF_AVOID_* as PATH_AVOID_*. Keep older campaigns'
        // movement rules and also honor individual flags on new companions.
        let flag = |id: &str| def.has_flag(id) || own && actor.has_monster_flag(id);
        let complex = flag("AVOID_DANGER_2") || own && flag("PATH_AVOID_DANGER_2");
        let simple = complex || flag("AVOID_DANGER_1") || own && flag("PATH_AVOID_DANGER_1");
        fields.any(|(kind, n)| match kind {
            FieldKind::Fire => simple || flag("AVOID_FIRE") || own && flag("PATH_AVOID_FIRE"),
            FieldKind::Electricity => simple,
            _ if !complex
                || !self.map.catalog().climate.fields[&kind].dangerous[usize::from(n - 1)] =>
            {
                false
            }
            FieldKind::FungalHaze => {
                !flag("NO_BREATHE") && !def.species_bits.has(MonSpecies::FUNGUS)
            }
            FieldKind::FungicidalGas => def.species_bits.has(MonSpecies::FUNGUS),
            FieldKind::Smoke | FieldKind::ToxicGas | FieldKind::NuclearGas => !flag("NO_BREATHE"),
            FieldKind::Acid => !flag("ACIDPROOF") && !flag("FLIES"),
            FieldKind::InsecticidalGas => {
                def.species_bits.has(MonSpecies::INSECT) || def.species_bits.has(MonSpecies::SPIDER)
            }
            _ if kind.classic() => true,
            _ => {
                let nature = &self.map.catalog().climate.fields[&kind].nature;
                match nature.threat {
                    Some(Threat::Fume) => !flag("NO_BREATHE"),
                    Some(Threat::Acid) => !flag("ACIDPROOF") && !flag("FLIES"),
                    Some(Threat::Fire) => !flag("FIREPROOF"),
                    Some(Threat::Electricity) => !flag("ELECTRIC"),
                    None => !nature.immune_monsters.contains(&def.id),
                }
            }
        })
    }

    fn monster_contact(&self, i: usize, second: u64, elapsed: u64) -> Contact {
        let actor = &self.zombies[i];
        let p = actor.position;
        let def = actor
            .definition
            .or_else(|| self.monster_definition(actor.kind));
        let flag = |f: &str| def.is_some_and(|d| d.has_flag(f));
        let immune = |ty| def.is_some_and(|d| d.combat.immune(ty));
        let resist = |ty, amount: u16| {
            let armor = self
                .monster_defenses(actor)
                .map_or(0, |stats| stats.resistance(ty));
            u32::from(amount).saturating_sub(armor) as u16
        };
        let mut hit = Contact::default();
        let mut fields = self.projected_fields(p, elapsed).peekable();
        if fields.peek().is_none() || flag("DIGS") || self.vehicle_at(p).is_some() {
            return hit;
        }
        let fly = flag("FLIES");
        let breathe = !flag("NO_BREATHE");
        let plant = def.is_some_and(|d| d.combat.materials.contains("veggy"));
        for (kind, level) in fields {
            let n = u16::from(level);
            let mut rng = self.field_rolls(second, kind, 1 + actor.spawn_index as u64);
            match kind {
                FieldKind::Acid if !fly && !immune(DamageType::Acid) => {
                    let dealt = resist(DamageType::Acid, roll(&mut rng, n, n * 3));
                    hit.damage += dealt;
                    if dealt > 0
                        && self.in_wave(crate::world::gates::SM_FIELD_CONTACT)
                        && self.in_wave(crate::world::gates::COMBAT_CONDITIONS)
                        && self.combat_enabled()
                    {
                        let secs = roll(&mut rng, dealt / 2, dealt * 2);
                        if secs > 0 {
                            hit.corrode = Some(hit.corrode.unwrap_or(0).max(secs));
                        }
                    }
                }
                FieldKind::Electricity if !immune(DamageType::Electric) => {
                    hit.damage += resist(DamageType::Electric, roll(&mut rng, 1, n * 3));
                }
                FieldKind::Fire if !immune(DamageType::Heat) && !flag("FIREY") => {
                    let (lo, hi) = [(2, 6), (6, 12), (10, 20)][usize::from(level - 1)];
                    let heat =
                        roll(&mut rng, lo, hi) as i16 + heat_modifier(def) - 15 * i16::from(fly);
                    let damage = resist(DamageType::Heat, heat.max(0) as u16);
                    hit.damage += damage;
                    if !fly || n == 3 && rng.below(3) == 0 {
                        hit.moves += 20 * (n - 1);
                        if n > 1
                            && damage > 0
                            && self.death_blasts_enabled()
                            && def.is_some_and(MonsterDefinition::flammable)
                        {
                            hit.ignition = Some(roll(&mut rng, damage / 2, damage * 2));
                        }
                    }
                }
                FieldKind::Smoke if breathe => {
                    if n == 3 {
                        hit.moves += roll(&mut rng, 10, 20);
                    }
                    if plant {
                        hit.moves += roll(&mut rng, 1, n * 12);
                    }
                }
                FieldKind::ToxicGas if breathe && !immune(DamageType::Biological) => {
                    hit.damage += resist(DamageType::Biological, n);
                    hit.moves += n;
                }
                FieldKind::FungalHaze if breathe && self.fungal_monsters_enabled() => hit.haze = n,
                FieldKind::FungicidalGas if self.fungal_monsters_enabled() => hit.fungicide = n,
                FieldKind::NuclearGas if breathe => {
                    let (min_moves, max_moves, lo, hi) =
                        [(0, 15, 0, 12), (20, 50, 10, 25), (60, 120, 30, 50)]
                            [usize::from(level - 1)];
                    hit.moves += roll(&mut rng, min_moves, max_moves);
                    let mut damage = roll(&mut rng, lo, hi);
                    if plant {
                        hit.moves += roll(&mut rng, n * 5, n * 12);
                        damage *= n;
                    }
                    hit.damage += damage;
                }
                _ => {}
            }
        }
        hit
    }

    /// Nobody deals the damage of a field. Earlier campaigns credited the
    /// survivor with those deaths.
    pub(in crate::world) fn field_credit(&self) -> KillCredit {
        if self.death_blasts_enabled() {
            KillCredit::Other
        } else {
            KillCredit::Shared
        }
    }

    /// Apply losses before pursuit. A death or counterattack can change
    /// vector positions, so charge movement to the stable spawn slot.
    pub(in crate::world) fn monster_hazards(
        &mut self,
        second: u64,
        first_second: u64,
    ) -> BTreeMap<usize, u16> {
        let mut penalties = BTreeMap::new();
        if self
            .environment
            .as_ref()
            .expect("enabled")
            .here
            .cells
            .is_empty()
        {
            return penalties;
        }
        for slot in self.monster_slots().into_iter().rev() {
            let Some(i) = self.monster_index(slot) else {
                continue;
            };
            self.enter_monster_web(i);
            let mut contact = self.monster_contact(i, second, second - first_second - 1);
            if contact.haze > 0 {
                let n = contact.haze;
                if !self.convert_monster(i, second * u64::from(crate::MOVES_PER_TURN)) {
                    let mut rng = self.field_rolls(second, FieldKind::FungalHaze, 1 + slot as u64);
                    contact.moves += roll(&mut rng, 10 * n, 30 * n);
                    contact.damage += roll(&mut rng, 0, 10 * n);
                }
                // Truncating the HP ratio can kill a badly injured creature.
                if !self.zombies.get(i).is_some_and(|m| m.spawn_index == slot) {
                    continue;
                }
            }
            if contact.fungicide > 0
                && self
                    .monster_definition(self.zombies[i].kind)
                    .is_some_and(|d| d.species.contains("FUNGUS"))
            {
                let n = contact.fungicide;
                let mut rng = self.field_rolls(second, FieldKind::FungicidalGas, 1 + slot as u64);
                contact.moves += roll(&mut rng, 10 * n, 30 * n);
                contact.damage += roll(&mut rng, 4, 7 * n);
            }
            let new = self.new_field_exposure(i, second);
            contact.damage += new.damage;
            contact.moves += new.moves;
            contact.ignition = contact.ignition.max(new.ignition);
            let previous = self.zombies[i].burning_until();
            if let Some(seconds) = contact.ignition {
                contact.damage += self.ignite_monster(i, seconds);
            }
            let damage = u32::from(contact.damage);
            match self.apply_monster_hit(i, damage, self.field_credit()) {
                crate::Outcome::Blocked => self.zombies[i].timers.burning_until = previous,
                crate::Outcome::Hit => {
                    if let Some(secs) = contact.corrode {
                        let _ = self.afflict_monster(
                            slot,
                            crate::MonsterCondition::Corroding,
                            u32::from(secs),
                            1,
                        );
                    }
                    if contact.moves > 0 {
                        penalties.insert(slot, contact.moves);
                    }
                }
                _ => {}
            }
        }
        penalties
    }
}
