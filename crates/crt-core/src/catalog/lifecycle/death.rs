//! Data that determines what remains on the ground after a death.
use super::{Catalog, Fingerprint, MonsterDefinition, Result};
use crate::{BodyPart, DamageType, ExplosionStats, FieldKind, ItemDefinition};
use std::collections::BTreeSet;

/// A finite release of one field. Distances use tenths of an orthogonal
/// step to keep the shortest routes stable for diagonal neighbors.
#[derive(Clone, Copy)]
pub(crate) struct FieldRelease {
    pub kind: FieldKind,
    pub minimum: u16,
    pub maximum: u16,
    pub intensity: u8,
    pub dense: u16,
    pub reach: u16,
}

impl FieldRelease {
    /// The observed sizes vary between deaths. Conserve the rolled
    /// quantity and allow a plume to spread farther around a blocked side.
    fn read(name: &str) -> Option<Self> {
        use FieldKind::*;
        let (kind, minimum, maximum, intensity, dense, reach) = match name {
            "ACID" => (Acid, 3, 3, 3, 0, 0),
            "GAS" => (ToxicGas, 150, 175, 3, 30, 80),
            "SMOKEBURST" => (Smoke, 150, 175, 3, 30, 80),
            "FUNGALBURST" => (FungalHaze, 60, 100, 1, 0, 80),
            "BOOMER" => (Bile, 14, 16, 1, 0, 30),
            "BOOMER_GLOW" => (Bile, 28, 32, 2, 14, 40),
            _ => return None,
        };
        Some(Self {
            kind,
            minimum,
            maximum,
            intensity,
            dense,
            reach,
        })
    }
}

/// Each shipped death has at most one replacement family. Multiple
/// spellings of the same family still describe a single split.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DeathSpawn {
    Worms,
    Rats,
    Nymphs,
    Blobs,
}

/// Campaigns retain the body policy in effect when they were started.
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) enum CorpseRules {
    Original,
    Effects,
    Offspring,
    Blasts,
    /// Only a death function that runs `mdeath::normal` leaves a body.
    Callbacks,
}

/// Pressure and ignition are separate phenomena. Only the latter checks
/// the creature's burning status at the instant of death.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub(crate) enum DeathBurst {
    Pressure(ExplosionStats),
    Gasoline,
    Fireball,
}

impl MonsterDefinition {
    pub(crate) fn death_burst(&self) -> Option<DeathBurst> {
        let deaths = &self.life.death_functions;
        if deaths.contains("EXPLODE") {
            let (damage, radius) = match self.combat.size_penalty {
                30 => (10, 2),
                15 => (20, 2),
                -10 => (40, 3),
                -20 => (50, 3),
                _ => (30, 3),
            };
            Some(DeathBurst::Pressure(ExplosionStats::pressure(
                damage, radius,
            )))
        } else if deaths.contains("FOCUSEDBEAM") {
            Some(DeathBurst::Pressure(ExplosionStats::pressure(20, 2)))
        } else if deaths.contains("CONFLAGRATION") {
            Some(DeathBurst::Gasoline)
        } else if deaths.contains("FIREBALL") {
            Some(DeathBurst::Fireball)
        } else {
            None
        }
    }

    pub(crate) fn flammable(&self) -> bool {
        !self.combat.immune(DamageType::Heat) && !self.flags.contains("FIREY") && !self.liquid
    }

    pub(crate) fn death_spawn(&self) -> Option<DeathSpawn> {
        self.life
            .death_functions
            .iter()
            .find_map(|s| match s.as_str() {
                "WORM" => Some(DeathSpawn::Worms),
                "RATKING" => Some(DeathSpawn::Rats),
                "PREG_ROACH" => Some(DeathSpawn::Nymphs),
                "BLOBSPLIT" | "BRAINBLOB" => Some(DeathSpawn::Blobs),
                _ => None,
            })
    }

    pub(crate) fn is_brainblob_death(&self) -> bool {
        self.life.death_functions.contains("BRAINBLOB")
    }

    pub(crate) fn death_fields(&self) -> impl Iterator<Item = FieldRelease> + '_ {
        self.life
            .death_functions
            .iter()
            .filter_map(|id| FieldRelease::read(id))
    }

    pub(crate) fn leaves_wreck(&self) -> bool {
        let deaths = &self.life.death_functions;
        deaths.contains("BROKEN") || deaths.contains("BROKEN_AMMO")
    }

    /// This is eligibility. A successful fireball can still consume the
    /// body. A separate NORMAL entry preserves a body beside the effect.
    pub(crate) fn can_leave_corpse(&self, rules: CorpseRules) -> bool {
        let deaths = &self.life.death_functions;
        if self.flags.contains("NO_CORPSE") {
            return false;
        }
        if rules == CorpseRules::Callbacks {
            return self.dies_normally();
        }
        if rules == CorpseRules::Original || deaths.contains("NORMAL") {
            return true;
        }
        if rules >= CorpseRules::Blasts
            && matches!(
                self.death_burst(),
                Some(DeathBurst::Pressure(_) | DeathBurst::Gasoline)
            )
        {
            return false;
        }
        !self.leaves_wreck()
            && self.death_fields().next().is_none()
            && (rules < CorpseRules::Offspring || self.death_spawn().is_none())
            && !["MELT", "DISAPPEAR", "DISINTEGRATE", "FUNGUS"]
                .iter()
                .any(|id| deaths.contains(*id))
    }
}

impl Catalog {
    /// A destroyed chassis is distinct from the item used for deployment.
    /// A partial catalog can omit the wreck without losing the ammunition.
    pub(crate) fn wreck(&self, def: &MonsterDefinition) -> Option<&ItemDefinition> {
        let suffix = def.id.strip_prefix("mon_")?;
        self.item_definition(&format!("broken_{suffix}"))
            .filter(|item| def.leaves_wreck() && !item.count_by_charges && !item.liquid)
    }

    pub(crate) fn wreck_limit(&self, id: &str) -> Option<u32> {
        let suffix = id.strip_prefix("broken_")?;
        let def = self.monster_definition(&format!("mon_{suffix}"))?;
        self.wreck(def)?.max_damage.checked_mul(1000)
    }

    /// Only a compatible detachable magazine can hold recovered rounds.
    /// Integral and unrecognized weapons leave the actual ammunition loose.
    pub(crate) fn salvage_magazine(
        &self,
        def: &MonsterDefinition,
        id: &str,
    ) -> Option<(&str, u32)> {
        let ammo = self.ammo_stats(self.item_kind(id)?)?;
        def.guns.iter().find_map(|attack| {
            if !attack.ammo.is_empty() && !attack.ammo.iter().any(|other| other == id) {
                return None;
            }
            let gun = self.gun_stats(self.item_kind(&attack.gun_type)?)?;
            let name = gun.default_magazine.as_deref()?;
            let mag = self.magazine_stats(self.item_kind(name)?)?;
            (!gun.integral()
                && gun.accepts_ammo(ammo)
                && gun.accepts_magazine(name)
                && mag.accepts_ammo(ammo)
                && mag.capacity > 0)
                .then_some((name, u32::from(mag.capacity)))
        })
    }

    /// Terrain transitions are bound by the settlement rules. Bind the
    /// damage and fire inputs even on maps without ordinary ranged combat.
    pub(crate) fn death_blast_hash(&self) -> Result<u64> {
        let mut hash = Fingerprint::new();
        for def in self.monster_definitions() {
            let c = &def.combat;
            hash.record(&(
                &def.id,
                def.death_burst(),
                c.size_penalty,
                c.resistance(DamageType::Bash),
                c.immune(DamageType::Bash),
                def.flammable(),
                c.resistance(DamageType::Heat),
                &c.materials,
            ))?;
        }
        for kind in [FieldKind::Fire, FieldKind::Smoke] {
            let rules = &self.climate.fields[&kind];
            hash.record(&(kind, rules, rules.underwater_age, rules.gas_absorption))?;
        }
        Ok(hash.finish())
    }

    /// Add what keeps bile out of the eyes and off the skin. No earlier rule
    /// binds the seals of an implant, and those of most garments only count
    /// here, so a release before port wave 1 keeps the older fingerprint.
    pub(crate) fn bile_hash(&self, legacy: u64) -> Result<u64> {
        let mut hash = Fingerprint::new();
        hash.record(&legacy)?;
        for implant in self.bionics().filter(|b| !b.env_protec.is_empty()) {
            hash.record(&(&implant.id, &implant.env_protec))?;
        }
        for id in self.item_ids() {
            let Some(item) = self.item_kind(id) else {
                continue;
            };
            // A garment has one entry for each rule that lets it be worn.
            let masks = [self.items.masks.get(&item).copied(), self.filter_hood(item)];
            let worn = [
                self.combat_armor_stats(item).zip(self.armor_profile(item)),
                self.blocking_armor(item),
                self.radiation_suit(item),
                self.extremity_gear(item),
            ];
            let masks = masks.map(|m| m.map(|(stats, profile, _)| (stats, profile)));
            for (stats, profile) in worn.into_iter().chain(masks).flatten() {
                let seal = profile.environmental_protection(0);
                if seal > 0 {
                    let covered = BodyPart::ALL.map(|part| stats.covers(part));
                    hash.record(&(id, seal, profile.max_damage, covered))?;
                }
            }
        }
        Ok(hash.finish())
    }

    pub(crate) fn death_hash(&self) -> Result<u64> {
        let mut hash = Fingerprint::new();
        self.bind_drop_sites(&mut hash)?;
        let mut fields = BTreeSet::new();
        for def in self.monster_definitions() {
            fields.extend(def.death_fields().map(|f| f.kind));
            hash.record(&(&def.id, &def.life.death_functions))?;
            if !def.leaves_wreck() && !def.flags.contains("DROPS_AMMO") {
                continue;
            }
            hash.record(&self.wreck(def).map(|item| (&item.id, item.max_damage)))?;
            hash.record(&def.starting_ammo)?;
            for slot in def.starting_ammo.keys() {
                for id in self.ammo_slot_items(def, slot) {
                    hash.record(&(
                        &id,
                        self.item_definition(&id).map(|i| i.count_by_charges),
                        self.salvage_magazine(def, &id),
                    ))?;
                }
            }
        }
        for kind in fields {
            let rules = &self.climate.fields[&kind];
            hash.record(&(kind, rules, rules.underwater_age, rules.gas_absorption))?;
        }
        Ok(hash.finish())
    }
}
