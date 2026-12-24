//! The supported subset of BN special attacks. Unknown actions remain
//! available to a later implementation without disabling the base monster.

mod contact;
pub(crate) use contact::{body_part, ContactAttack, ContactEffect, EffectPart};
pub(crate) mod deployers;
mod effects;
mod named;
mod spellcasting;
pub(crate) use effects::{Affliction, AttackProfile};
pub(crate) use named::AttackDeclaration;
pub(crate) use spellcasting::MonsterSpell;

use super::{Catalog, MonsterDefinition};
use crate::fingerprint::Fingerprint;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpecialAttack {
    Grab,
    Bite,
    Scratch,
    Shriek,
    ShriekAlert,
    Howl,
    Rattle,
    Acid,
    AcidBarf,
    Smash,
    Leap,
    Lunge,
    RangedPull,
    GrabDrag,
    Tazer,
    Boomer,
    ShriekStun,
    HulkSwing,
    HulkLift,
    Impale,
    LesserImpale,
    Slam,
    Inject,
    Sting,
    Tentacle,
    LongSwipe,
    Stretch,
    CutThroat,
    Stagger,
    Dropkick,
    Execute,
    SpitSap,
    AcidAccurate,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct AttackTiming {
    pub cooldown: u32,
    pub cost: u16,
}

fn attack(row: &Value) -> Option<SpecialAttack> {
    let id = if row.is_array() {
        row[0].as_str()
    } else if row.is_string() {
        row.as_str()
    } else {
        row["id"].as_str().or_else(|| row["type"].as_str())
    }?;
    SpecialAttack::from_bn_id(id)
}

impl SpecialAttack {
    pub(crate) fn from_bn_id(id: &str) -> Option<Self> {
        use SpecialAttack::*;
        match id {
            "leap" => Some(Leap),
            "LUNGE" => Some(Lunge),
            "RANGED_PULL" => Some(RangedPull),
            "GRAB_DRAG" => Some(GrabDrag),
            "TAZER" => Some(Tazer),
            "BOOMER" => Some(Boomer),
            "SHRIEK_STUN" => Some(ShriekStun),
            "hulk_wide_swing" => Some(HulkSwing),
            "hulk_lift_and_smash" => Some(HulkLift),
            "impale" => Some(Impale),
            "impale_lesser" => Some(LesserImpale),
            "slam" => Some(Slam),
            "inject" => Some(Inject),
            "sting" => Some(Sting),
            "tentacle" => Some(Tentacle),
            "longswipe" => Some(LongSwipe),
            "stretch_attack" => Some(Stretch),
            "cut_throat" => Some(CutThroat),
            "staggering_blow" => Some(Stagger),
            "dropkick" => Some(Dropkick),
            "execute" => Some(Execute),
            "GRAB" => Some(Grab),
            "bite" | "BITE" => Some(Bite),
            "scratch" => Some(Scratch),
            "SHRIEK" => Some(Shriek),
            "SHRIEK_ALERT" => Some(ShriekAlert),
            "HOWL" => Some(Howl),
            "RATTLE" => Some(Rattle),
            "ACID" => Some(Acid),
            "ACID_ACCURATE" => Some(AcidAccurate),
            "SPIT_SAP" => Some(SpitSap),
            "ACID_BARF" => Some(AcidBarf),
            "SMASH" | "smash" => Some(Smash),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct Tactics {
    // These fields have a separate fingerprint. Older campaigns retain the
    // original four attacks, including their ordering and serialization.
    #[serde(skip)]
    pub advanced: BTreeMap<SpecialAttack, AttackTiming>,
    /// These attacks have a separate revision and fingerprint. Adding one
    /// must not alter the old advanced-tactics hash or its replay order.
    #[serde(skip)]
    pub(crate) projectiles: BTreeMap<SpecialAttack, AttackTiming>,
    #[serde(skip)]
    pending: BTreeMap<SpecialAttack, Value>,
    #[serde(skip)]
    pub(crate) profiles: BTreeMap<SpecialAttack, AttackProfile>,
    /// Every special attack by its id, those of [`SpecialAttack`] included.
    /// combat-attack-registry fills this while the catalog loads.
    #[serde(skip)]
    pub(crate) declared: BTreeMap<String, AttackDeclaration>,
    /// Raw entries until the table of `monster_attack` rows is complete.
    #[serde(skip)]
    undeclared: BTreeMap<String, Value>,
    /// The declared melee and bite actors of the kinds that CRT knows.
    #[serde(skip)]
    pub(crate) contacts: BTreeMap<SpecialAttack, ContactAttack>,
    #[serde(skip)]
    pub smash_requires_grab: bool,
    #[serde(skip)]
    pub throw_strength: u16,
    #[serde(skip)]
    pub monster_weapon: Option<String>,
    pub attacks: BTreeMap<SpecialAttack, AttackTiming>,
    pub bash_skill: Option<u16>,
    pub grab_strength: Option<u16>,
}

impl SpecialAttack {
    pub(crate) fn companion_projectile(self) -> bool {
        matches!(self, Self::SpitSap | Self::AcidAccurate)
    }

    pub(crate) fn advanced(self) -> bool {
        !matches!(self, Self::Grab | Self::Bite | Self::Scratch | Self::Shriek)
    }
}

impl Tactics {
    pub fn enabled(&self, advanced: bool) -> impl Iterator<Item = (&SpecialAttack, &AttackTiming)> {
        self.advanced
            .iter()
            .filter(move |_| advanced)
            .chain(&self.attacks)
    }
    pub fn available(
        &self,
        advanced: bool,
        effects: bool,
    ) -> impl Iterator<Item = (&SpecialAttack, &AttackTiming)> {
        self.profiles
            .iter()
            .filter(move |_| effects)
            .map(|(k, p)| (k, &p.timing))
            .chain(self.enabled(advanced))
    }

    pub fn available_with_projectiles(
        &self,
        advanced: bool,
        effects: bool,
        projectiles: bool,
    ) -> impl Iterator<Item = (&SpecialAttack, &AttackTiming)> {
        self.projectiles
            .iter()
            .filter(move |_| advanced && effects && projectiles)
            .chain(self.available(advanced, effects))
    }

    pub(crate) fn timing(
        &self,
        kind: SpecialAttack,
        advanced: bool,
        effects: bool,
    ) -> Option<&AttackTiming> {
        self.available_with_projectiles(advanced, effects, true)
            .find(|(key, _)| **key == kind)
            .map(|(_, v)| v)
    }

    pub(super) fn apply(&mut self, row: &Value) -> Result<()> {
        if let Some(value) = row.get("monster_weapon") {
            self.monster_weapon = value.as_str().filter(|s| !s.is_empty()).map(str::to_owned);
        }
        if let Some(n) = row["bash_skill"].as_i64() {
            self.bash_skill = if n < 0 {
                None
            } else {
                Some(u16::try_from(n).context("invalid bash skill")?)
            };
        }
        if let Some(n) = row["grab_strength"].as_i64() {
            self.grab_strength = u16::try_from(n).ok();
        }
        if let Some(rows) = row["delete"]["special_attacks"].as_array() {
            for kind in rows.iter().filter_map(attack) {
                self.attacks.remove(&kind);
                self.advanced.remove(&kind);
                self.projectiles.remove(&kind);
                self.pending.remove(&kind);
            }
        }
        let vals = row["special_attacks"].as_array();
        if vals.is_some() {
            self.attacks.clear();
            self.advanced.clear();
            self.projectiles.clear();
            self.pending.clear();
        }
        for value in vals.into_iter().flatten().chain(
            row["extend"]["special_attacks"]
                .as_array()
                .into_iter()
                .flatten(),
        ) {
            let Some(kind) = attack(value) else {
                continue;
            };
            let (period, cost) = match kind {
                SpecialAttack::Grab => (7, 100),
                SpecialAttack::Bite => (5, 100),
                SpecialAttack::Scratch => (20, 150),
                SpecialAttack::Shriek => (10, 240),
                SpecialAttack::ShriekAlert => (60, 150),
                SpecialAttack::Howl => (10, 200),
                SpecialAttack::Rattle => (6, 20),
                SpecialAttack::Acid => (20, 300),
                SpecialAttack::AcidAccurate => (10, 50),
                SpecialAttack::SpitSap => (10, 150),
                SpecialAttack::AcidBarf => (10, 80),
                SpecialAttack::Smash => {
                    self.smash_requires_grab = value["requires_grab"].as_bool().unwrap_or(false);
                    self.throw_strength =
                        u16::try_from(value["throw_strength"].as_u64().unwrap_or(100))?;
                    (20, 400)
                }
                _ => {
                    self.pending.insert(kind, value.clone());
                    continue;
                }
            };
            let duration = if value.is_array() {
                value[1].as_u64()
            } else {
                value["cooldown"].as_u64()
            };
            let cooldown = u32::try_from(duration.unwrap_or(period))?.max(1);
            let cost = u16::try_from(value["move_cost"].as_u64().unwrap_or(cost))?;
            ensure!(cost > 0, "invalid special move cost");
            let cooldown = if kind == SpecialAttack::ShriekAlert {
                cooldown.max(60)
            } else {
                cooldown
            };
            let attacks = if kind.companion_projectile() {
                &mut self.projectiles
            } else if kind.advanced() {
                &mut self.advanced
            } else {
                &mut self.attacks
            };
            attacks.insert(kind, AttackTiming { cooldown, cost });
        }
        Ok(())
    }
}

impl MonsterDefinition {
    /// BN initializes omitted grab strength to one, including inherited
    /// special attacks. An explicit zero still allows an easy escape.
    pub fn grab_strength(&self) -> u16 {
        self.tactics.grab_strength.unwrap_or(1)
    }

    pub fn bashing_strength(&self) -> u16 {
        if let Some(n) = self.tactics.bash_skill {
            return n;
        }
        let base = u32::from(self.melee_dice) * u32::from(self.melee_dice_sides);
        let n = if self.flags.contains("BORES") {
            base * 15
        } else if self.flags.contains("DESTROYS") {
            base * 5 / 2
        } else if self.flags.contains("BASHES") {
            base
        } else {
            0
        };
        n.min(u32::from(u16::MAX)) as u16
    }
}
impl Catalog {
    pub(crate) fn advanced_tactics_hash(&self) -> Result<u64> {
        let mut rules = Fingerprint::new();
        for d in self.monster_definitions() {
            let t = &d.tactics;
            rules.record(&(
                &d.id,
                &t.advanced,
                t.smash_requires_grab,
                t.throw_strength,
                &t.monster_weapon,
            ))?;
        }
        for t in self.techniques() {
            rules.record(&(&t.id, t.effects))?;
        }
        Ok(rules.finish())
    }

    pub(crate) fn tactics_hash(&self) -> Result<u64> {
        let mut rules = Fingerprint::new();
        for d in self.monster_definitions() {
            rules.record(&(
                &d.id,
                &d.tactics,
                d.bashing_strength(),
                d.grab_strength(),
                &d.flags,
                &d.species,
                &d.default_faction,
            ))?;
        }
        Ok(rules.finish())
    }
}
