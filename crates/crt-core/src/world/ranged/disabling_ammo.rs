//! Disabling projectile ammo effects (`PARALYZEPOISON`, `POISON`, `BEANBAG`,
//! `LARGE_BEANBAG`, `BLINDS_EYES`, `TANGLE`, `NET_TANGLE`) under
//! `gates::COMBAT_DISABLING_AMMO`.
//!
//! Matches BN `Creature::deal_projectile_attack` (`src/creature.cpp:1174-1251`)
//! and `ballistics.cpp` (`can_be_tangled_by_net`, `tie_monster_with_net`,
//! `apply_net_tangle_aoe`). A person takes the same effects, but a net or
//! bolas only downs and stuns them.
use std::collections::BTreeSet;

use anyhow::{Context, Result};

use crate::{
    catalog::{ContactEffect, CreatureSize, Disabling, EffectPart},
    world::{
        conditions::{Binding, MonsterCondition},
        gates,
        news::{ShotEffect, WorldNews},
        ranged::flight::Contact,
        ResidentAil, World, MOVES_PER_TURN,
    },
    AttackReport, BodyPart, CombatCondition, MonsterDefinition, Point,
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

/// A dose that takes hold every time.
fn effect(id: &str, seconds: u32) -> ContactEffect {
    ContactEffect {
        id: id.to_owned(),
        chance: 100,
        part: EffectPart::Whole,
        seconds,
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
    pub(in crate::world) fn bound_monsters(&self) -> usize {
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

    fn disable_roll(&mut self, upper: u64) -> u64 {
        if self.ranged.is_some() {
            self.ranged_state().rolls.below(upper)
        } else {
            self.combat_state().rolls.below(upper)
        }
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
            let secs = 3 + self.disable_roll(8) as u32; // rng(3, 10)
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
                let secs = min_s + self.disable_roll(span) as u32;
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

    fn survivor_env_guard(&self, part: BodyPart) -> u16 {
        self.worn_armor_ids()
            .filter_map(|id| {
                let item = self.instance(id)?.kind;
                self.armor_stats(item)?.covers(part).then_some(())?;
                let wear = self.armor_damage(id).unwrap_or(0);
                Some(self.armor_profile(item)?.environmental_protection(wear))
            })
            .fold(0u16, u16::saturating_add)
    }

    fn resident_env_guard(&self, id: u32, part: BodyPart) -> u16 {
        self.garments_over(id, part)
            .into_iter()
            .map(|(worn, _, profile)| {
                profile.environmental_protection(self.cargo_damage(worn).unwrap_or(0))
            })
            .fold(0u16, u16::saturating_add)
    }

    /// What a shot that struck the survivor leaves beside its damage.
    pub(in crate::world) fn disable_survivor(
        &mut self,
        tags: Disabling,
        part: BodyPart,
        dealt: u16,
        critical: bool,
    ) {
        if !tags.any()
            || self.hp == 0
            || !self.in_wave(gates::COMBAT_DISABLING_AMMO)
            || !self.in_wave(gates::COMBAT_CONDITIONS)
            || !self.combat_effects_enabled()
        {
            return;
        }
        // BN ties only animals: a person falls and staggers about.
        if tags.tangle && matches!(self.entangle_survivor(), Ok(true)) {
            self.tell_news(WorldNews::Shot(ShotEffect::Tangled));
        }
        let guard = self.survivor_env_guard(part);
        let head = matches!(part, BodyPart::Head | BodyPart::Eyes);
        let now = self.elapsed_moves;
        if tags.blinds && head && dealt > 0 {
            let eyes = self
                .environmental_protection()
                .map_or_else(|| self.survivor_env_guard(BodyPart::Eyes), |p| p.eyes);
            let blind = if dealt > eyes {
                3 + self.combat_state().rolls.below(8)
            } else {
                1 + self.combat_state().rolls.below(3)
            };
            if crate::world::environment::penetrates(&mut self.combat_state().rolls, 5, eyes) {
                self.inflict(CombatCondition::Blinded, now, blind as u16);
            }
        }
        let through = dealt > guard;
        if tags.paralyze && through {
            self.afflict_contact(&[effect("paralyzepoison", 300)], part, now);
            self.tell_news(WorldNews::Shot(ShotEffect::Paralyzing));
        }
        if tags.poison && through {
            if critical {
                let both = [effect("poison", 300), effect("badpoison", 300)];
                self.afflict_contact(&both, part, now);
                self.tell_news(WorldNews::Shot(ShotEffect::Venom));
            } else {
                self.afflict_contact(&[effect("poison", 300)], part, now);
                self.tell_news(WorldNews::Shot(ShotEffect::Envenomed));
            }
        }
        if let Some(turns) = self.stun_of(tags, guard) {
            self.inflict(CombatCondition::Dazed, now, turns);
            self.tell_news(WorldNews::Shot(ShotEffect::Stunned));
        }
    }

    /// BN `get_stun_srength` less the armor, then rng(s/2, s) turns.
    fn stun_of(&mut self, tags: Disabling, guard: u16) -> Option<u16> {
        if !tags.beanbag && !tags.large_beanbag {
            return None;
        }
        let large = !tags.beanbag;
        let strength =
            beanbag_stun_strength(large, CreatureSize::Medium).checked_sub(u32::from(guard))?;
        if strength == 0 {
            return None;
        }
        let low = strength / 2;
        let turns = low
            + self
                .combat_state()
                .rolls
                .below(u64::from(strength - low) + 1) as u32;
        (turns > 0).then_some(turns as u16)
    }

    /// The same for a resident. `guard` is what their gear keeps out on the
    /// part that was struck.
    pub(in crate::world) fn disable_resident(
        &mut self,
        id: u32,
        tags: Disabling,
        part: BodyPart,
        dealt: u16,
        critical: bool,
    ) {
        if !tags.any()
            || !self.disables()
            || !self
                .npc(id)
                .is_some_and(crate::world::community::Npc::alive)
        {
            return;
        }
        if tags.tangle {
            self.afflict_resident(id, ResidentAil::Downed, 1);
            let stun = 3 + self.combat_state().rolls.below(6) as u32;
            self.afflict_resident(id, ResidentAil::Stunned, stun);
        }
        let guard = self.resident_env_guard(id, part);
        if tags.blinds && matches!(part, BodyPart::Head | BodyPart::Eyes) && dealt > 0 {
            let eyes = self.resident_env_guard(id, BodyPart::Eyes);
            if crate::world::environment::penetrates(&mut self.combat_state().rolls, 5, eyes) {
                self.soil_resident(id, CombatCondition::Blinded);
            }
        }
        let through = dealt > guard;
        if tags.paralyze && through {
            self.afflict_resident(id, ResidentAil::Paralyzed, POISON_SECONDS);
        }
        if tags.poison && through {
            self.afflict_resident(id, ResidentAil::Poison, POISON_SECONDS);
            if critical {
                self.afflict_resident(id, ResidentAil::BadPoison, POISON_SECONDS);
            }
        }
        if let Some(turns) = self.stun_of(tags, guard) {
            self.afflict_resident(id, ResidentAil::Stunned, turns.into());
        }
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
