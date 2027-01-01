//! Optional typed melee simulation. Legacy missions keep the original combat stream.

mod armor;
use armor::{ContactShare, Struck};
mod brittle;
mod contact;
mod cover;
pub(in crate::world) use cover::{line_beyond, Passed, Reach};
pub use cover::{CoverEffect, CoverHit, CoverKind};
mod dps;
pub(in crate::world) use dps::effective_dps;
mod edges;
pub(in crate::world) use edges::EdgeCombat;
mod electroshock;
mod fling;
mod ignition;
mod knockback;
pub(in crate::world) use knockback::{Course, Throw};
pub(super) mod line_of_fire;
pub use line_of_fire::{Meeting, ShotLine, ShotStop};
mod marksmanship;
mod mounted;
mod practice;
mod projectile;
pub(in crate::world) use projectile::ResidentShot;
mod reach;
#[cfg(test)]
pub(in crate::world) use reach::signed_line;
mod reactions;
mod strikes;
pub use strikes::MeleeEstimate;
mod targets;
mod venom;
pub(in crate::world) use armor::wear;
pub(in crate::world) use line_of_fire::stray_miss;
pub(in crate::world) use marksmanship::{grade, intact, Build, Grade, Marksman};
pub(in crate::world) use practice::{Contact, Lesson};
pub(in crate::world) use projectile::{wound, WoundRules};
pub(in crate::world) use strikes::{creature_damage, critical_chance, hit_roll, Weapon};
pub(in crate::world) use targets::Target;

use anyhow::{ensure, Result};
use serde::Serialize;

use super::{Item, World};
use crate::{random::Random, BodyPart, DamageType, DamageUnit, ZombieKind};

/// A hit can come from a physical cartridge or an ordinary damage roll.
/// A graze reduces the input units. A direct hit scales the result after armor.
#[derive(Clone, Copy)]
pub(super) struct Impact<'a> {
    pub(super) units: &'a [DamageUnit],
    pub(super) scale: f64,
    pub(super) shot: Option<&'a crate::ShotStats>,
}

impl<'a> Impact<'a> {
    pub(super) fn ordinary(units: &'a [DamageUnit]) -> Self {
        Self {
            units,
            scale: 1.0,
            shot: None,
        }
    }
}

/// These records describe one paid action, including hostile turns and contact defenses.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct CombatReport {
    pub attacks: Vec<AttackReport>,
    pub armor_damage: Vec<ArmorDamage>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Combatant {
    Player,
    Monster(String),
    /// Permanent id of a resident, whose name survives a death.
    Resident(u32),
    /// Permanent id of a vehicle.
    Vehicle(u32),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HitResult {
    Miss,
    Dodge,
    Hit,
    Critical,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DamageReport {
    pub kind: DamageType,
    /// Expected damage without armor, including any skill or critical multiplier.
    pub raw: u16,
    pub blocked: u16,
    /// Actual HP removed, capped at the target's remaining health.
    pub dealt: u16,
    /// What fire did to this row. Only a creature that burns can have it.
    #[serde(default, skip_serializing_if = "Flared::is_none")]
    pub flared: Flared,
}

/// The effect of fire on one row of damage.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Flared {
    #[default]
    None,
    /// The blow set the target alight.
    Lit,
    /// A volatile target took ten times `raw` minus `blocked`. `dealt` is
    /// that tenfold amount before the cut to the health of the target.
    Tenfold,
}

impl Flared {
    fn is_none(&self) -> bool {
        *self == Self::None
    }
}

impl DamageReport {
    /// Whether the three numbers of a row can come from one blow.
    pub(in crate::world) fn consistent(&self) -> bool {
        let (raw, blocked, dealt) = (
            u32::from(self.raw),
            u32::from(self.blocked),
            u32::from(self.dealt),
        );
        match self.flared {
            Flared::Tenfold => blocked <= raw && dealt <= 10 * (raw - blocked),
            _ => dealt + blocked <= raw,
        }
    }

    /// Solid projectile hits scale damage after protection. Scale both
    /// endpoints before subtracting so rounding never creates another hit.
    fn mitigated(kind: DamageType, raw: u16, remaining: u16, scale: f64) -> Self {
        let scaled = |n| (f64::from(n) * scale).round() as u16;
        let raw = scaled(raw);
        let dealt = scaled(remaining);
        Self {
            kind,
            raw,
            blocked: raw - dealt,
            dealt,
            flared: Flared::None,
        }
    }

    /// BN keeps the damage fractional through every layer of the body and
    /// truncates it once. `raw` and `left` are both before the scale of a
    /// projectile, which rounds as above.
    pub(in crate::world) fn absorbed(kind: DamageType, raw: f64, left: f32, scale: f64) -> Self {
        let whole = |n: f64| {
            if scale == 1.0 {
                n as u16
            } else {
                (n * scale).round() as u16
            }
        };
        let dealt = whole(f64::from(left));
        let raw = whole(raw).max(dealt);
        Self {
            kind,
            raw,
            blocked: raw - dealt,
            dealt,
            flared: Flared::None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AttackSource {
    #[default]
    Melee,
    Projectile,
    Blast,
    Trap,
}

impl AttackSource {
    fn is_melee(&self) -> bool {
        *self == Self::Melee
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeaponAttackUse {
    pub weapon: String,
    pub id: String,
    pub range: u16,
}

/// Persist the physical item even when its last successful block broke it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EquipmentBlock {
    pub id: u64,
    pub item: String,
    /// A shield caught the attack outside the arm it already covers.
    pub intercepted: bool,
    /// Damage prevented before ordinary armor and passive reductions.
    pub prevented: u16,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gunshot {
    pub attack: String,
    pub weapon: String,
    pub ammo: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttackPath {
    /// One path per projectile. Keep stable weapon and cartridge ids even
    /// after the last round is gone or the shooter leaves the map.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub gun: Option<Gunshot>,
    pub origin: crate::Point,
    /// The aimed square of a shot. A fling starts at the struck creature.
    pub aim: Option<crate::Point>,
    /// Attempted squares, including the last obstacle if the path was blocked.
    pub path: Vec<crate::Point>,
    pub landing: crate::Point,
}

/// The extra strike of a mutation: which mutation and which of its attacks.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MutationStrike {
    pub id: String,
    pub attack: u16,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttackReport {
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub trajectory: Option<AttackPath>,
    /// A damaging spell, either cast by the survivor or triggered by a trap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spell: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<EquipmentBlock>,
    /// The resolved move, including an eligible feint on a paid miss.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub technique: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weapon_attack: Option<WeaponAttackUse>,
    #[serde(default, skip_serializing_if = "AttackSource::is_melee")]
    pub source: AttackSource,
    /// Original target when an attack was aimed at a ridden creature.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub aimed_mount: Option<String>,
    pub attacker: Combatant,
    /// The survivor could not see the attacker when the attack was made.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unseen_attacker: bool,
    pub defender: Combatant,
    pub result: HitResult,
    pub part: Option<BodyPart>,
    /// Melee and monster attacks compare accuracy and dodge rolls. A fired
    /// or thrown item uses target size and shot error in thousandths of a square.
    pub attack_roll: i32,
    pub dodge_roll: i32,
    pub retaliation: bool,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub mutation: Option<MutationStrike>,
    pub damage: Vec<DamageReport>,
    /// The ids of the effects that a blow on the survivor gave.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ArmorDamage {
    pub id: u64,
    /// Numeric catalog indices are local to the active data set.
    #[serde(skip)]
    pub item: Item,
    pub item_id: String,
    pub damage: u32,
    pub destroyed: bool,
}

impl AttackReport {
    pub(in crate::world) fn new(
        attacker: Combatant,
        defender: Combatant,
        attack_roll: i32,
        dodge_roll: i32,
    ) -> Self {
        // Both monster::melee_attack and Character::melee_attack accept a tie.
        let result = if attack_roll >= dodge_roll {
            HitResult::Hit
        } else if attack_roll < 0 {
            HitResult::Miss
        } else {
            HitResult::Dodge
        };
        Self {
            trajectory: None,
            aimed_mount: None,
            spell: None,
            technique: None,
            weapon_attack: None,
            block: None,
            source: AttackSource::Melee,
            attacker,
            unseen_attacker: false,
            defender,
            result,
            part: None,
            attack_roll,
            dodge_roll,
            retaliation: false,
            mutation: None,
            damage: Vec::new(),
            effects: Vec::new(),
        }
    }

    /// A blow of the simple rules between people, which roll no accuracy.
    pub(in crate::world) fn landed(attacker: Combatant, defender: Combatant) -> Self {
        Self::new(attacker, defender, 0, 0)
    }

    /// Total after mitigation, before the display is capped at the target's HP.
    pub(super) fn impact_damage(&self) -> u32 {
        self.damage
            .iter()
            .fold(0u32, |n, row| n.saturating_add(u32::from(row.dealt)))
    }

    pub(super) fn cap_damage(&mut self, mut hp: u16) -> u16 {
        let before = hp;
        for unit in &mut self.damage {
            unit.dealt = unit.dealt.min(hp);
            hp -= unit.dealt;
        }
        before - hp
    }

    fn incoming(kind: ZombieKind<'_>, attack: i32, dodge: i32) -> Self {
        Self::new(
            Combatant::Monster(kind.id().to_owned()),
            Combatant::Player,
            attack,
            dodge,
        )
    }
}

/// Only the client needs these times, until it writes the action to its log.
/// They do not change the combat report or its saved representation.
#[derive(Clone, Debug, Default)]
pub(super) struct CombatTimes {
    turn: Option<u64>,
    attacks: Vec<u64>,
    armor: Vec<u64>,
    pub(super) special: Option<u64>,
    pub(super) counter: Option<u64>,
}

#[derive(Clone, Debug)]
pub(super) struct CombatState {
    pub(super) rolls: Random,
    pub(super) armor: Random,
    pub(super) dodge_turn: u64,
    pub(super) dodges: u32,
    pub(super) report: Option<CombatReport>,
    pub(super) times: CombatTimes,
}

impl CombatState {
    pub(super) fn new(seed: u64) -> Self {
        Self {
            rolls: Random(seed ^ 0x6d65_6c65_655f_726e),
            armor: Random(seed ^ 0x6172_6d6f_725f_726e),
            dodge_turn: 0,
            dodges: 0,
            report: None,
            times: CombatTimes::default(),
        }
    }

    pub(super) fn record(&mut self, attack: AttackReport) {
        self.report
            .get_or_insert_with(CombatReport::default)
            .attacks
            .push(attack);
    }
}

impl World<'_> {
    /// Select detailed combat after configuring health pools and before the first action.
    pub fn enable_combat(&mut self) -> Result<()> {
        ensure!(self.injuries.is_some(), "combat requires injuries");
        ensure!(
            self.elapsed_moves == 0 && !self.combat_enabled(),
            "combat must be enabled once before play begins"
        );
        self.combat_rules = Some(CombatState::new(self.combat.0));
        Ok(())
    }

    pub fn combat_enabled(&self) -> bool {
        self.combat_rules.is_some()
    }

    pub fn combat_report(&self) -> Option<&CombatReport> {
        self.combat_rules.as_ref()?.report.as_ref()
    }

    /// Date each completed turn as a batch. Within a turn an attack can
    /// insert a precursor or roll back a whole chain of contact defenses.
    /// The clock outside the creature loop is the paid action's end.
    pub(super) fn change_combat_turn(&mut self, next: Option<u64>) {
        let Some(state) = &mut self.combat_rules else {
            return;
        };
        let times = &mut state.times;
        if let Some(report) = &state.report {
            let at = times.turn.unwrap_or(self.elapsed_moves);
            times.attacks.resize(report.attacks.len(), at);
            times.armor.resize(report.armor_damage.len(), at);
        }
        times.turn = next;
    }

    /// Combat records in their original order with the elapsed moves of
    /// each strike. Older reports restored for inspection have no live times.
    pub fn timed_attacks(&self) -> impl Iterator<Item = (u64, &AttackReport)> {
        let state = self.combat_rules.as_ref();
        let times = state.map_or(&[][..], |s| &s.times.attacks);
        let attacks = self.combat_report().map_or(&[][..], |r| &r.attacks);
        timed(self.elapsed_moves, times, attacks)
    }

    /// Armor damage and the time of the blow that caused it.
    pub fn timed_armor_damage(&self) -> impl Iterator<Item = (u64, &ArmorDamage)> {
        let state = self.combat_rules.as_ref();
        let times = state.map_or(&[][..], |s| &s.times.armor);
        let armor = self.combat_report().map_or(&[][..], |r| &r.armor_damage);
        timed(self.elapsed_moves, times, armor)
    }

    /// Elapsed moves of the last special attack in this action.
    pub fn last_special_attack_at(&self) -> Option<u64> {
        self.combat_rules.as_ref()?.times.special
    }

    /// Elapsed moves of the survivor's last counter in this action.
    pub fn last_counter_at(&self) -> Option<u64> {
        self.combat_rules.as_ref()?.times.counter
    }

    pub(super) fn combat_state(&mut self) -> &mut CombatState {
        self.combat_rules.as_mut().expect("combat enabled")
    }
}

fn timed<'a, T>(
    end: u64,
    times: &'a [u64],
    records: &'a [T],
) -> impl Iterator<Item = (u64, &'a T)> {
    times
        .iter()
        .copied()
        .chain(std::iter::repeat(end))
        .zip(records)
}

/// BN combines like damage types before resolving armor. Preserve the first
/// occurrence so that a broken outer layer cannot protect against a later type.
pub(super) fn combined(units: &[DamageUnit], bash: u16) -> Vec<DamageUnit> {
    let mut merged: Vec<DamageUnit> = Vec::new();
    let dice = DamageUnit {
        kind: DamageType::Bash,
        amount: bash,
        penetration: 0,
    };
    for unit in units.iter().chain([&dice]) {
        if let Some(current) = merged.iter_mut().find(|u| u.kind == unit.kind) {
            current.amount = current.amount.saturating_add(unit.amount);
            current.penetration = current.penetration.saturating_add(unit.penetration);
        } else {
            merged.push(*unit);
        }
    }
    merged.retain(|u| u.amount > 0);
    merged
}
