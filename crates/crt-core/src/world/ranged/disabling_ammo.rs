//! Disabling projectile ammo effects (`PARALYZEPOISON`, `POISON`, `BEANBAG`,
//! `LARGE_BEANBAG`, `BLINDS_EYES`, `TANGLE`, `NET_TANGLE`) under
//! `gates::COMBAT_DISABLING_AMMO`.
//!
//! Matches BN `Creature::deal_projectile_attack` (`src/creature.cpp:1174-1251`)
//! and `ballistics.cpp` (`can_be_tangled_by_net`, `tie_monster_with_net`,
//! `apply_net_tangle_aoe`).
use std::collections::BTreeSet;

use anyhow::{Context, Result};

use crate::{
    catalog::{CreatureSize, Disabling},
    world::{
        conditions::{Binding, MonsterCondition},
        gates,
        ranged::flight::Contact,
        World, MOVES_PER_TURN,
    },
    AttackReport, BodyPart, MonsterDefinition, Point,
};

const POISON_SECONDS: u32 = 5 * 60; // BN 5_minutes

/// Input describing a projectile impact for disabling status effects.
pub struct DisablingAmmoHit<'a> {
    pub effects: &'a BTreeSet<String>,
    pub damage_dealt: u32,
    pub critical: bool,
    pub head_shot: bool,
    /// Item id stored on a tangled monster and returned when freed or killed.
    pub drop_item: Option<&'a str>,
}

/// BN `can_be_tangled_by_net` (`src/ballistics.cpp:226-236`): fish, mollusks,
/// robots, snakes, and blobs cannot be tangled by a net or bolas.
pub fn can_be_tangled_by_net(def: &MonsterDefinition) -> bool {
    !(def.species.contains("FISH")
        || def.species.contains("MOLLUSK")
        || def.species.contains("ROBOT")
        || def.bodytype == "snake"
        || def.bodytype == "blob")
}

/// BN `get_stun_srength` (`src/creature.cpp:827-848`).
pub fn beanbag_stun_strength(large: bool, size: CreatureSize) -> u32 {
    let base = if large { 16 } else { 4 };
    match size {
        CreatureSize::Tiny => base * 4,
        CreatureSize::Small => base * 2,
        CreatureSize::Medium => base,
        CreatureSize::Large => base / 2,
        CreatureSize::Huge => base / 4,
    }
}

/// Map a tangling item id to its `Binding` strength.
pub fn binding_for_item(item_id: &str) -> Binding {
    match item_id {
        "net" => Binding::Net,
        "bolas" => Binding::Bolas,
        _ => Binding::Loose,
    }
}

impl World<'_> {
    pub(super) fn bound_monsters(&self) -> usize {
        self.zombies.iter().filter(|m| m.bound().is_some()).count()
    }

    /// Whether the states of monsters can hold a disabling hit.
    fn disables(&self) -> bool {
        self.in_wave(gates::COMBAT_DISABLING_AMMO)
            && self.in_wave(gates::COMBAT_CONDITIONS)
            && self.combat_enabled()
    }

    /// A shot or throw of the survivor that landed on the monster of `slot`.
    /// `drop` is what a tangled monster holds.
    pub(super) fn disable_by_projectile(
        &mut self,
        slot: usize,
        tags: Disabling,
        drop: Option<&str>,
        contact: &Contact,
        report: &AttackReport,
    ) {
        if !self.disables() || self.monster_index(slot).is_none() {
            return;
        }
        let dealt = report.damage.iter().map(|row| u32::from(row.dealt)).sum();
        let head_shot = contact.grade.is_some_and(|g| g.part == BodyPart::Head);
        let mut effects = tags.ids();
        // BN ties only what has an item to hold it.
        if drop.is_none() {
            effects.remove("TANGLE");
        }
        // BN blinds briefly when the armor takes all of a hit to the head.
        if tags.blinds && head_shot && dealt == 0 && !report.damage.is_empty() {
            let secs = 1 + self.ranged_state().rolls.below(3) as u32;
            let _ = self.afflict_monster(slot, MonsterCondition::Blind, secs, 1);
        }
        let hit = DisablingAmmoHit {
            effects: &effects,
            damage_dealt: dealt,
            critical: contact.grade.is_some_and(|g| g.critical),
            head_shot,
            drop_item: drop,
        };
        let applied = self.apply_disabling_ammo_effects(slot, hit);
        debug_assert!(applied.is_ok(), "{applied:?}");
    }

    /// Apply BN disabling ammo effects (`PARALYZEPOISON`, `POISON`,
    /// `BLINDS_EYES`, `BEANBAG`, `LARGE_BEANBAG`, `TANGLE`) to monster `slot`.
    /// No-op when `gates::COMBAT_DISABLING_AMMO` is disabled.
    pub fn apply_disabling_ammo_effects(
        &mut self,
        slot: usize,
        hit: DisablingAmmoHit<'_>,
    ) -> Result<()> {
        if !self.in_wave(gates::COMBAT_DISABLING_AMMO) {
            return Ok(());
        }
        let index = self.monster_index(slot).context("no such monster")?;
        let def = self.zombies[index]
            .definition
            .or_else(|| self.monster_definition(self.zombies[index].kind))
            .context("missing monster definition")?;
        let size = def.creature_size();
        let can_tangle = can_be_tangled_by_net(def);
        let already_tied = self.zombies[index].bound().is_some();

        // TANGLE: bind eligible untied monster and remember returned item id.
        if hit.effects.contains("TANGLE") && !already_tied && can_tangle {
            let item = hit.drop_item.unwrap_or("net");
            let binding = binding_for_item(item);
            let _ = self.bind_monster(slot, binding)?;
            if self.map.catalog().item_kind(item).is_some() {
                self.set_tied_item(slot, Some(item.to_owned()));
            }
        }

        // BLINDS_EYES: requires head/eyes hit AND damage > 0.
        if hit.effects.contains("BLINDS_EYES") && hit.head_shot && hit.damage_dealt > 0 {
            let mut rolls = self.ranged_state().rolls;
            let secs = 3 + rolls.below(8) as u32; // rng(3, 10)
            self.ranged_state().rolls = rolls;
            let _ = self.afflict_monster(slot, MonsterCondition::Blind, secs, 1)?;
        }

        // PARALYZEPOISON: requires damage > 0.
        if hit.effects.contains("PARALYZEPOISON") && hit.damage_dealt > 0 {
            let _ = self.afflict_monster(slot, MonsterCondition::Paralyzed, POISON_SECONDS, 1)?;
        }

        // POISON: requires damage > 0; critical hit also inflicts BADPOISON.
        if hit.effects.contains("POISON") && hit.damage_dealt > 0 {
            let _ = self.afflict_monster(slot, MonsterCondition::Poisoned, POISON_SECONDS, 1)?;
            if hit.critical {
                let _ =
                    self.afflict_monster(slot, MonsterCondition::BadlyPoisoned, POISON_SECONDS, 1)?;
            }
        }

        // BEANBAG / LARGE_BEANBAG: size-scaled stun duration rng(s/2, s) turns.
        let large = hit.effects.contains("LARGE_BEANBAG");
        if large || hit.effects.contains("BEANBAG") {
            let strength = beanbag_stun_strength(large, size);
            if strength > 0 {
                let min_s = strength / 2;
                let span = u64::from(strength - min_s) + 1;
                let mut rolls = self.ranged_state().rolls;
                let secs = min_s + rolls.below(span) as u32;
                self.ranged_state().rolls = rolls;
                let until = self
                    .elapsed_moves
                    .saturating_add(u64::from(secs) * u64::from(MOVES_PER_TURN));
                if let Some(idx) = self.monster_index(slot) {
                    let m = &mut self.zombies[idx];
                    m.timers.stunned_until = m.timers.stunned_until.max(until);
                }
            }
        }
        Ok(())
    }

    /// BN `apply_net_tangle_aoe` (`src/ballistics.cpp:251-277`): tie every
    /// eligible untied monster within the 3x3 square around `center`.
    pub fn apply_net_tangle_aoe(&mut self, center: Point, item_id: Option<&str>) -> u32 {
        if !self.disables() {
            return 0;
        }
        let item = item_id.unwrap_or("net");
        let store_item = self.map.catalog().item_kind(item).is_some();
        let mut tied_slots = Vec::new();
        for dy in -1..=1 {
            for dx in -1..=1 {
                let (Ok(x), Ok(y)) = (
                    u16::try_from(i32::from(center.x) + dx),
                    u16::try_from(i32::from(center.y) + dy),
                ) else {
                    continue;
                };
                let pt = Point { x, y };
                if self.map.at(pt).is_none() {
                    continue;
                }
                for m in &self.zombies {
                    if m.position != pt || m.bound().is_some() {
                        continue;
                    }
                    let def = m.definition.or_else(|| self.monster_definition(m.kind));
                    if def.is_some_and(can_be_tangled_by_net) {
                        tied_slots.push(m.spawn_index);
                    }
                }
            }
        }
        let mut count = 0u32;
        for slot in tied_slots {
            if self.bind_monster(slot, Binding::Net).is_ok() {
                if store_item {
                    self.set_tied_item(slot, Some(item.to_owned()));
                }
                count += 1;
            }
        }
        count
    }
}
