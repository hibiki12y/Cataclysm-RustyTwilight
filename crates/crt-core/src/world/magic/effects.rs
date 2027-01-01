//! Effects travel with their actor, including on suspended maps. Store the
//! source rather than a mutable copy of its modifiers, and validate on load.
use super::{
    rites::{corrosion_seconds, Occupant},
    Spell, SpellEffect, World,
};
use crate::{
    Catalog, CombatCondition, DamageType, DamageUnit, Monster, Point, SpellRules, Survivor,
    MOVES_PER_TURN,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpellStatus {
    pub spell: String,
    pub level: u8,
    pub seconds: u32,
    pub intensity: u16,
}

impl SpellStatus {
    fn rules<'a>(&self, data: &'a Catalog) -> &'a SpellRules {
        data.effect_rules(&self.spell).expect("validated effect")
    }
}

pub(super) fn apply(effects: &mut Vec<SpellStatus>, spell: &Spell, level: u8, seconds: u32) {
    if seconds == 0 {
        return;
    }
    let rules = spell.rules.as_ref().expect("timed spell");
    if rules.status.is_none() && rules.damage_per_turn(level) == 0 {
        return;
    }
    if let Some(old) = effects.iter_mut().find(|e| e.spell == spell.id) {
        old.seconds = old.seconds.max(seconds);
        old.level = level.max(old.level);
        old.intensity = old.intensity.saturating_add(1).min(rules.intensity_cap);
    } else {
        effects.push(SpellStatus {
            spell: spell.id.clone(),
            level,
            seconds,
            intensity: 1,
        });
    }
}

impl Monster<'_> {
    pub fn spell_effects(&self) -> &[SpellStatus] {
        &self.spell_effects
    }
    pub(in crate::world) fn blinded(&self, data: &Catalog) -> bool {
        self.spell_effects
            .iter()
            .any(|e| e.rules(data).status.as_deref() == Some("blind"))
    }
    pub(in crate::world) fn spell_speed(&self, data: &Catalog) -> u16 {
        let base = if self.timers.foam_slow > 0 {
            (self.stats.speed >> self.timers.foam_slow.min(15)).max(1)
        } else {
            self.stats.speed
        };
        let mut speed = i32::from(base);
        for e in &self.spell_effects {
            let r = e.rules(data);
            if matches!(r.status.as_deref(), Some("downed" | "stunned")) {
                return 0;
            }
            speed += i32::from(r.speed) + i32::from(e.intensity - 1) * i32::from(r.speed_step);
        }
        speed.clamp(0, 65535) as u16
    }
}

impl World<'_> {
    pub fn spell_effects(&self) -> &[SpellStatus] {
        self.magic
            .as_ref()
            .and_then(|m| m.progression.as_ref())
            .map_or(&[], |p| p.effects.as_slice())
    }
    /// The seconds left of the status that this spell puts on whoever stands
    /// at `target`. Nobody in sight there can have it when this is `None`.
    /// The caster has one daze for every cause, so the longest one counts.
    pub fn spell_time_left(&self, spell: &Spell, target: Point) -> Option<u32> {
        spell.rules.as_ref()?.status.as_ref()?;
        let enchants = spell.effect == Some(SpellEffect::Enchant);
        let effects = match self.occupant(target).filter(|_| self.can_see(target)) {
            Some(Occupant::Monster(index)) => self.zombies[index].spell_effects(),
            Some(Occupant::Npc(id, _)) if enchants => self.companion_spells(id),
            Some(Occupant::Caster) if !enchants => {
                return self.dazes_caster(spell).then(|| {
                    let left = self.combat_conditions().remove(&CombatCondition::Dazed);
                    left.map_or(0, |moves| moves.div_ceil(MOVES_PER_TURN.into()) as u32)
                });
            }
            _ if enchants => self.spell_effects(),
            _ => return None,
        };
        let own = effects.iter().find(|e| e.spell == spell.id);
        Some(own.map_or(0, |e| e.seconds))
    }
    pub(in crate::world) fn validate_spell_effects(
        &self,
        effects: &[SpellStatus],
        own: bool,
    ) -> Result<()> {
        if effects.is_empty() {
            return Ok(());
        }
        self.magic.as_ref().context("missing spellcaster")?;
        let mut ids = BTreeSet::new();
        for e in effects {
            let spell = self.spell(&e.spell).context("unknown effect source")?;
            let r = spell.rules.as_ref().context("missing spell rules")?;
            let mut longest = *spell.seconds(e.level).end();
            if r.status.as_deref() == Some("corroding") {
                longest = corrosion_seconds(longest);
            }
            let exact = self.exact_spells();
            ensure!(
                self.spell_progression()
                    && ids.insert(&e.spell)
                    && (self.knows_effect_source(&e.spell, e.level)
                        || ((self.in_wave(super::super::gates::RELIC_HIT_EFFECTS)
                            || self.in_wave(super::super::gates::MUTATION_HIT_EFFECTS))
                            && self.map.catalog().is_hit_effect_spell(&e.spell, e.level)))
                    && (1..=r.intensity_cap).contains(&e.intensity)
                    && (1..=longest).contains(&e.seconds)
                    && (r.status.is_some() || !exact && r.damage_per_turn(e.level) > 0)
                    && if own {
                        spell.effect == Some(SpellEffect::Enchant)
                            || self.in_wave(crate::gates::ITEMS_SPELL_TARGETS)
                                && spell.effect == Some(SpellEffect::Heal)
                    } else {
                        matches!(spell.effect, Some(SpellEffect::Attack(_)))
                            || exact && spell.effect == Some(SpellEffect::Enchant) && r.speed > 0
                    },
                "invalid timed spell effect"
            );
        }
        Ok(())
    }
    pub fn has_spell_effect(&self, status: &str) -> bool {
        self.spell_effects()
            .iter()
            .any(|e| e.rules(self.map.catalog()).status.as_deref() == Some(status))
    }
    pub(in crate::world) fn spell_immune(&self, kind: DamageType) -> bool {
        self.has_spell_effect(match kind {
            DamageType::Heat => "ward_fire",
            DamageType::Cold => "ward_cold",
            DamageType::Electric => "ward_lightning",
            DamageType::Acid => "ward_acid",
            _ => return false,
        })
    }
    pub(in crate::world) fn spell_bonus(&self, f: impl Fn(&SpellRules) -> i16) -> i32 {
        self.spell_effects()
            .iter()
            .map(|e| {
                let rules = e.rules(self.map.catalog());
                let intensity = if rules.status.as_deref() == Some("bio_boost") {
                    e.intensity
                } else {
                    1
                };
                i32::from(f(rules)) * i32::from(intensity)
            })
            .sum()
    }
    /// Survivor snapshot with effective `strength` and `dexterity` after active
    /// mutations, implants, drugs, addictions, radiation, spells, relics, stat
    /// growth, and ailments.
    pub fn effective_survivor(&self) -> Option<Survivor> {
        self.spell_survivor()
    }

    /// Effective STR, DEX, INT, and PER after all active simulation modifiers.
    pub fn effective_attributes(&self) -> Option<crate::character::Attributes> {
        let survivor = self.spell_survivor()?;
        let base_int = self.training().map_or(8, |t| t.stats.intelligence);
        Some(crate::character::Attributes {
            strength: survivor.strength,
            dexterity: survivor.dexterity,
            intelligence: self.effective_intelligence(base_int),
            perception: self.perception(),
        })
    }

    /// avatar::get_str_base and its like: `start` with the lasting part, which
    /// is the mutations and the upgrades. BN colors a value against this one.
    pub fn base_attributes(
        &self,
        start: crate::character::Attributes,
    ) -> crate::character::Attributes {
        use crate::character::GrowableStat as Stat;
        let mods = self.mutation_modifiers();
        let base = |stat, value: u8, change: crate::catalog::StatModifier| {
            let value = change.apply(value, self.stat_limit(40));
            u16::from(value)
                .saturating_add(self.stat_growth_bonus(stat))
                .min(self.stat_limit(40).into()) as u8
        };
        crate::character::Attributes {
            strength: base(Stat::Strength, start.strength, mods.strength),
            dexterity: base(Stat::Dexterity, start.dexterity, mods.dexterity),
            intelligence: base(Stat::Intelligence, start.intelligence, mods.intelligence),
            perception: base(Stat::Perception, start.perception, mods.perception),
        }
    }

    pub(in crate::world) fn spell_survivor(&self) -> Option<Survivor> {
        let mut s = self.survivor?;
        let limit = i32::from(self.stat_limit(20));
        s.strength = self.implant_strength(s.strength);
        s.dexterity = self
            .mutation_modifiers()
            .dexterity
            .apply(s.dexterity, self.stat_limit(40));
        #[cfg(feature = "lua")]
        {
            s.dexterity = self.rpg_attribute(s.dexterity, 1);
        }
        s.dexterity = (i32::from(s.dexterity)
            + self.implant_stat("DEX")
            + self.radiation_stat_mods().dexterity
            + self.native_bonus(|e| e.dexterity)
            + self.addiction_stat_penalties()[1]
            + i32::from(self.stat_growth_bonus(crate::character::GrowableStat::Dexterity))
            + self.skill_boost_bonus(crate::character::GrowableStat::Dexterity)
            + self.relic_stat("DEXTERITY", s.dexterity)
            - i32::from(self.fungal_infection().is_some())
            - 3 * i32::from(self.coated_in_sap()))
        .clamp(1, limit) as u8;
        if !self.spell_effects().is_empty() {
            s.strength =
                (i32::from(s.strength) + self.spell_bonus(|r| r.strength)).clamp(1, limit) as u8;
            s.dexterity =
                (i32::from(s.dexterity) + self.spell_bonus(|r| r.dexterity)).clamp(1, limit) as u8;
        }
        Some(s)
    }
    pub(in crate::world) fn spell_intelligence(&self) -> u8 {
        self.effective_intelligence(self.magic.as_ref().expect("magic enabled").intelligence)
    }

    pub(in crate::world) fn effective_intelligence(&self, base: u8) -> u8 {
        let base = self
            .mutation_modifiers()
            .intelligence
            .apply(base, self.stat_limit(40));
        #[cfg(feature = "lua")]
        let base = self.rpg_attribute(base, 2);
        (i32::from(base)
            + self.implant_stat("INT")
            + self.radiation_stat_mods().intelligence
            + self.relic_stat("INTELLIGENCE", base)
            + self.native_bonus(|e| e.intelligence)
            + self.addiction_stat_penalties()[3]
            + i32::from(self.stat_growth_bonus(crate::character::GrowableStat::Intelligence))
            + self.skill_boost_bonus(crate::character::GrowableStat::Intelligence)
            + self.spell_bonus(|r| r.intelligence))
        .clamp(1, self.stat_limit(20).into()) as u8
    }
    /// How long this cast lasts. Only a random duration spends a roll.
    pub(super) fn spell_seconds(&mut self, spell: &Spell, level: u8) -> u32 {
        let (lo, hi) = spell.seconds(level).into_inner();
        if lo == hi {
            lo
        } else {
            let rolls = &mut self.magic.as_mut().expect("enabled").rolls;
            lo + rolls.below(u64::from(hi - lo) + 1) as u32
        }
    }
    pub(super) fn timed_spell(&mut self, spell: &Spell, level: u8, monster: Option<usize>) {
        let Some(r) = spell.rules.as_ref() else {
            return;
        };
        // BN reads the damage per turn of a spell but no rule uses it.
        if self.exact_spells() && r.status.is_none() {
            return;
        }
        let mut duration = self.spell_seconds(spell, level);
        if r.status.as_deref() == Some("corroding") {
            duration = corrosion_seconds(duration);
        }
        if let Some(index) = monster {
            apply(
                &mut self.zombies[index].spell_effects,
                spell,
                level,
                duration,
            );
        } else {
            let state = self.magic.as_mut().expect("enabled");
            apply(
                &mut state.progression.as_mut().expect("progression").effects,
                spell,
                level,
                duration,
            );
            if r.status.as_deref() == Some("adventure_cure") {
                self.clear_spell_poison();
            } else if r.status.as_deref() == Some("hardened_senses") {
                let second = self.elapsed_moves / u64::from(crate::MOVES_PER_TURN);
                for id in ["blind", "deaf", "stunned", "dazed"] {
                    self.shorten_effect(id, u32::MAX, second);
                }
            }
            self.invalidate_visibility();
        }
    }

    fn apply_need_mod(&mut self, name: &str, value: i32) -> bool {
        let Some(n) = &mut self.needs else {
            return false;
        };
        match name {
            "fatigue" => n.charge_needs(0, 0, value),
            "hunger" => n.charge_needs(value, 0, 0),
            "thirst" => n.charge_needs(0, value, 0),
            "health" => n.health = n.health.saturating_add(value).clamp(-200, 200),
            "vomit" => {
                n.vomit();
                self.vomit_drugs();
            }
            "pain" => self.spell_pain(-i64::from(value)),
            "stamina" => self.modify_energy(super::SpellEnergy::Stamina, i64::from(value)),
            _ => unreachable!("validated physical modifier"),
        }
        if self.needs.as_ref().is_some_and(|n| n.death.is_some()) {
            self.die_from_needs();
            return false;
        }
        true
    }

    /// Roll once per elapsed second of each active modifier, keeping the
    /// spell RNG stream identical across waits, activities and save/resume.
    fn spell_metabolism(&mut self, turns: u64) {
        if turns == 0 || self.hp == 0 || self.spell_effects().is_empty() {
            return;
        }
        let data = self.map.catalog();
        let active: Vec<_> = self
            .spell_effects()
            .iter()
            .filter_map(|e| {
                let mods = e.rules(data).modifiers.as_ref()?;
                (!mods.periodic.is_empty() || !mods.ticks.is_empty()).then_some((
                    turns.min(u64::from(e.seconds)),
                    &mods.periodic,
                    &mods.ticks,
                ))
            })
            .collect();
        let base_sec = (self.elapsed_moves / 100).saturating_sub(turns);
        for second in 0..active.iter().map(|(time, _, _)| *time).max().unwrap_or(0) {
            let abs_sec = base_sec + second + 1;
            for &(duration, rows, ticks) in &active {
                if second >= duration {
                    continue;
                }
                for (name, value, chance) in rows {
                    if *chance > 1
                        && self
                            .magic
                            .as_mut()
                            .expect("enabled")
                            .rolls
                            .below(u64::from(*chance))
                            != 0
                    {
                        continue;
                    }
                    if !self.apply_need_mod(name, *value) {
                        return;
                    }
                }
                for (name, value, interval) in ticks {
                    if abs_sec % u64::from(*interval) == 0 && !self.apply_need_mod(name, *value) {
                        return;
                    }
                }
            }
        }
    }
    pub(in crate::world) fn expire_spells(&mut self, turns: u64) {
        self.spell_metabolism(turns);
        if self.has_spell_effect("adventure_cure") {
            self.clear_spell_poison();
        }
        if self.arcana_enabled() {
            self.expire_conjurations(turns);
        }
        let Some(p) = self.magic.as_mut().and_then(|s| s.progression.as_mut()) else {
            return;
        };
        let before = p.effects.len();
        p.effects.retain_mut(|e| {
            e.seconds = e
                .seconds
                .saturating_sub(turns.min(u64::from(u32::MAX)) as u32);
            e.seconds > 0
        });
        if before != p.effects.len() {
            self.invalidate_visibility()
        }
    }
    pub(in crate::world) fn tick_monster_spells(&mut self) {
        let data = self.map.catalog();
        let exact = self.exact_spells();
        let affected = self.affected_monsters(|m| !m.spell_effects.is_empty());
        for slot in affected.into_iter().rev() {
            let Some(index) = self.monster_index(slot) else {
                continue;
            };
            let mut damage = 0_u16;
            if exact {
                let acid: Vec<_> = self.zombies[index]
                    .spell_effects
                    .iter()
                    .filter(|e| e.rules(data).status.as_deref() == Some("corroding"))
                    .map(|e| e.seconds)
                    .collect();
                for seconds in acid {
                    damage += self.corrosion_damage(seconds);
                }
            }
            let m = &self.zombies[index];
            for e in m.spell_effects.iter().filter(|_| !exact) {
                let spell = data.spell(&e.spell).expect("validated spell");
                let Some(SpellEffect::Attack(kind)) = spell.effect else {
                    continue;
                };
                let mut unit = DamageUnit {
                    kind,
                    amount: e.rules(data).damage_per_turn(e.level),
                    penetration: spell.penetration(e.level),
                };
                if let Some(defenses) = self.monster_defenses(m) {
                    defenses.mitigate(&mut unit);
                }
                damage = damage.saturating_add(unit.amount);
            }
            self.zombies[index].spell_effects.retain_mut(|e| {
                e.seconds -= 1;
                e.seconds > 0
            });
            // BN's damage from an effect has no source.
            let credit = crate::world::death::KillCredit::Shared;
            self.apply_monster_hit(index, u32::from(damage), credit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, Cell, Map, Survivor};
    use serde_json::json;
    use std::path::Path;

    /// What: Arcana sign spells backed by `arcana_aftermath_magic_sign_exertion_*`
    /// become playable behind `MAGIC_ARCANA_EXERTION`, stay hidden on `0.257.0`,
    /// and tick `fatigue_tick: [25]` deterministically once every 25 seconds
    /// identically across single-turn and multi-turn waits.
    /// Why: `#519` (`P2`) — `arcanist_summoner` and other Arcana casters began
    /// with `0/0` spells because `magic_sign_exertion` was absent from the
    /// magic effect resolver and `{stat}_tick` was ignored.
    /// How: build a catalog containing `magic_sign_exertion`,
    /// `mon_shadow_summoned`, `arcana_aftermath_magic_sign_exertion_5`, and
    /// `arcana_magic_summon_shadow`, enable `MagicalNights` spell effects, cast
    /// the exertion spell with needs enabled, and compare 25x1s vs 1x25s waits.
    #[test]
    fn arcana_magic_sign_exertion_unblocks_sign_spells_and_ticks_deterministically() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let dir = std::env::temp_dir().join(format!("crt-b25-exertion-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut data = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
                {"type":"MONSTER","id":"mon_shadow_summoned","name":{"str":"summoned shadow"},"default_faction":"player","species":["NETHER"],"hp":40,"speed":100,"symbol":"S","color":"dark_gray"},
                {"type":"effect_type","id":"magic_sign_exertion","name":["Magic Sign Exertion"],
                 "max_duration":"200 m","max_intensity":200,"int_dur_factor":"1 m",
                 "base_mods":{"fatigue_min":[1],"fatigue_tick":[25]}}
            ])
            .to_string(),
        )
        .unwrap();
        let spells = json!([
            {
                "id": "arcana_aftermath_magic_sign_exertion_5",
                "type": "SPELL",
                "name": {"str": "Magic Sign Exertion 5"},
                "description": "exertion",
                "valid_targets": ["self"],
                "message": "",
                "flags": ["NO_EXPLOSION_VFX", "SILENT"],
                "effect_str": "magic_sign_exertion",
                "effect": "target_attack",
                "max_level": 10,
                "min_duration": 30000,
                "max_duration": 10000,
                "duration_increment": -1500
            },
            {
                "id": "arcana_magic_summon_shadow",
                "type": "SPELL",
                "name": {"str": "Sign: Summon Shadow"},
                "description": "summon",
                "message": "cast",
                "valid_targets": ["ground"],
                "flags": ["NO_EXPLOSION_VFX", "NO_HANDS", "NO_LEGS", "VERBAL", "NO_FAIL", "BRAWL"],
                "extra_effects": [{"id": "arcana_aftermath_magic_sign_exertion_5", "hit_self": true, "max_level": 10}],
                "effect": "summon",
                "effect_str": "mon_shadow_summoned",
                "energy_source": "STAMINA",
                "difficulty": 5,
                "skill": "magic",
                "max_level": 10,
                "min_damage": 1,
                "max_damage": 1,
                "min_range": 3,
                "max_range": 8,
                "range_increment": 0.5,
                "base_casting_time": 240,
                "final_casting_time": 120,
                "casting_time_increment": -12,
                "base_energy_cost": 3000,
                "final_energy_cost": 1500,
                "energy_increment": -150,
                "min_duration": 600000,
                "max_duration": 1200000,
                "duration_increment": 60000
            }
        ]);
        std::fs::write(dir.join("spells.json"), spells.to_string()).unwrap();
        data.load_spells(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        data.enable_spell_effects(&root.join("mods/MagicalNights"))
            .unwrap();
        assert!(data.monster_definition("mon_shadow_summoned").is_some());
        assert!(
            data.playable_spell("arcana_magic_summon_shadow", |_| true)
                .is_some(),
            "faults: {:?} / {:?}",
            data.spell_fault("arcana_magic_summon_shadow"),
            data.spell_fault("arcana_aftermath_magic_sign_exertion_5")
        );
        let make = |wave, known: &[(&str, u8)]| {
            let floor = Cell {
                terrain: data.terrain("t_floor").unwrap(),
                furniture: None,
            };
            let map = Map::from_cells(&data, 6, 1, vec![floor; 6]);
            let mut w = World::new(map, Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(Survivor::new(&data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_needs().unwrap();
            w.enable_magic(8, known).unwrap();
            w
        };
        let old = make(crate::Wave::of_release("0.256.0").unwrap(), &[]);
        assert!(old.playable_spell("arcana_magic_summon_shadow").is_none());
        let mut step_by_step = make(crate::Wave::CURRENT, &[("arcana_magic_summon_shadow", 1)]);
        assert!(step_by_step
            .playable_spell("arcana_magic_summon_shadow")
            .is_some());
        assert!(
            step_by_step
                .cast_spell("arcana_magic_summon_shadow", Point { x: 2, y: 0 })
                .unwrap()
                .success
        );
        assert!(step_by_step.has_spell_effect("magic_sign_exertion"));
        let mut baseline = make(crate::Wave::CURRENT, &[]);
        baseline
            .advance_time(step_by_step.elapsed_moves() as u32)
            .unwrap();
        let f0 = step_by_step.needs().unwrap().fatigue;
        let b0 = baseline.needs().unwrap().fatigue;
        let waits_before_tick = 24 - (step_by_step.elapsed_moves() / 100);
        for _ in 0..waits_before_tick {
            step_by_step.apply(Action::Wait);
            baseline.apply(Action::Wait);
        }
        assert_eq!(
            step_by_step.needs().unwrap().fatigue - f0,
            baseline.needs().unwrap().fatigue - b0
        );
        step_by_step.apply(Action::Wait);
        baseline.apply(Action::Wait);
        assert_eq!(
            step_by_step.needs().unwrap().fatigue - f0,
            baseline.needs().unwrap().fatigue - b0 + 1
        );
        let mut chunked = make(crate::Wave::CURRENT, &[("arcana_magic_summon_shadow", 1)]);
        assert!(
            chunked
                .cast_spell("arcana_magic_summon_shadow", Point { x: 2, y: 0 })
                .unwrap()
                .success
        );
        chunked
            .advance_time(((waits_before_tick + 1) * 100) as u32)
            .unwrap();
        assert_eq!(
            chunked.needs().unwrap().fatigue,
            step_by_step.needs().unwrap().fatigue
        );
    }

    /// What: `arcana_magic_harden_senses` (`hardened_senses`) clears
    /// `blind`/`deaf`/`stunned`/`dazed` and `arcana_magic_capacitance`
    /// restores bionic energy while applying `zapped` and the 4-second
    /// `mod_moves: -400` stun (`Rite::Moves`).
    /// Why: `#519` (`P2`) — unblocks the remaining Arcana starting caster
    /// professions (`arcanist_shrike`, `arcanist_purifier`).
    /// How: build a minimal catalog containing `magic_sign_exertion`,
    /// `hardened_senses`, `zapped`, `bio_power_storage`, and the Arcana spell
    /// definitions, then cast both under `Wave::CURRENT` and verify pre-gate
    /// `0.260.0` hides both.
    #[test]
    fn arcana_harden_senses_and_capacitance_unblock_all_starting_casters() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let dir = std::env::temp_dir().join(format!("crt-b28-sign-profs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut data = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
                {"type":"bionic","id":"bio_power_storage","name":"Power Storage","capacity":"250 kJ"},
                {"type":"effect_type","id":"blind","rating":"bad","max_duration":"10 m"},
                {"type":"effect_type","id":"dazed","rating":"bad","max_duration":"10 m"},
                {"type":"effect_type","id":"hardened_senses","name":["Hardened Senses"],
                 "removes_effects":["blind","deaf","stunned","dazed"],"rating":"good",
                 "max_duration":"120 m","max_intensity":120,"int_dur_factor":"1 m"},
                {"type":"effect_type","id":"zapped","name":["Zapped"],"rating":"bad",
                 "max_duration":"2 s","base_mods":{"speed_mod":[-1000],"dex_mod":[-100]}},
                {"type":"effect_type","id":"magic_sign_exertion","name":["Magic Sign Exertion"],
                 "max_duration":"200 m","max_intensity":200,"int_dur_factor":"1 m",
                 "base_mods":{"fatigue_min":[1],"fatigue_tick":[25]}}
            ])
            .to_string(),
        )
        .unwrap();
        let spells = json!([
            {
                "id": "arcana_aftermath_magic_sign_exertion_2",
                "type": "SPELL", "name": {"str": "Exertion 2"}, "description": "e2",
                "valid_targets": ["self"], "message": "", "flags": ["NO_EXPLOSION_VFX", "SILENT"],
                "effect_str": "magic_sign_exertion", "effect": "target_attack",
                "max_level": 10, "min_duration": 15000, "max_duration": 5000, "duration_increment": -750
            },
            {
                "id": "arcana_aftermath_magic_sign_exertion_5",
                "type": "SPELL", "name": {"str": "Exertion 5"}, "description": "e5",
                "valid_targets": ["self"], "message": "", "flags": ["NO_EXPLOSION_VFX", "SILENT"],
                "effect_str": "magic_sign_exertion", "effect": "target_attack",
                "max_level": 10, "min_duration": 30000, "max_duration": 10000, "duration_increment": -1500
            },
            {
                "id": "arcana_aftermath_capacitance_zap",
                "type": "SPELL", "name": {"str": "Capacitance Zap"}, "description": "zap",
                "valid_targets": ["self"], "message": "", "flags": ["NO_EXPLOSION_VFX", "SILENT", "RANDOM_DAMAGE"],
                "effect_str": "zapped", "effect": "target_attack",
                "min_duration": 400, "max_duration": 400
            },
            {
                "id": "arcana_aftermath_capacitance_stun",
                "type": "SPELL", "name": {"str": "Capacitance Stun"}, "description": "stun",
                "valid_targets": ["self"], "message": "", "flags": ["NO_EXPLOSION_VFX", "SILENT"],
                "effect": "mod_moves", "min_damage": -400, "max_damage": -400
            },
            {
                "id": "arcana_magic_harden_senses",
                "type": "SPELL", "name": {"str": "Sign: Harden Senses"}, "description": "hs",
                "message": "hs", "valid_targets": ["self", "ally"],
                "flags": ["NO_EXPLOSION_VFX", "NO_HANDS", "NO_LEGS", "VERBAL", "NO_FAIL", "BRAWL"],
                "extra_effects": [{"id": "arcana_aftermath_magic_sign_exertion_2", "hit_self": true, "max_level": 10}],
                "effect": "target_attack", "effect_str": "hardened_senses",
                "min_range": 1, "max_range": 10, "range_increment": 0.9,
                "energy_source": "STAMINA", "difficulty": 2, "skill": "magic", "max_level": 10,
                "base_casting_time": 120, "final_casting_time": 60, "casting_time_increment": -6,
                "base_energy_cost": 1500, "final_energy_cost": 750, "energy_increment": -75,
                "min_duration": 24000, "max_duration": 48000, "duration_increment": 2400
            },
            {
                "id": "arcana_magic_capacitance",
                "type": "SPELL", "name": {"str": "Sign: Capacitance"}, "description": "cap",
                "message": "cap", "valid_targets": ["self"],
                "flags": ["NO_HANDS", "NO_LEGS", "VERBAL", "NO_FAIL", "BRAWL"],
                "extra_effects": [
                    {"id": "arcana_aftermath_capacitance_zap", "hit_self": true, "max_level": 10},
                    {"id": "arcana_aftermath_capacitance_stun", "hit_self": true, "max_level": 10},
                    {"id": "arcana_aftermath_magic_sign_exertion_5", "hit_self": true, "max_level": 10}
                ],
                "min_damage": 100, "max_damage": 200, "damage_increment": 10,
                "base_energy_cost": 3000, "final_energy_cost": 1500, "energy_increment": -150,
                "max_level": 10, "effect": "recover_energy", "effect_str": "BIONIC",
                "energy_source": "STAMINA", "difficulty": 5, "skill": "magic",
                "base_casting_time": 240, "final_casting_time": 120, "casting_time_increment": -12
            }
        ]);
        std::fs::write(dir.join("spells.json"), spells.to_string()).unwrap();
        data.load_spells(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        data.enable_spell_effects(&root.join("mods/MagicalNights"))
            .unwrap();
        assert!(
            data.playable_spell("arcana_magic_harden_senses", |_| true)
                .is_some(),
            "fault: {:?}",
            data.spell_fault("arcana_magic_harden_senses")
        );
        assert!(
            data.playable_spell("arcana_magic_capacitance", |_| true)
                .is_some(),
            "faults: {:?} / {:?} / {:?}",
            data.spell_fault("arcana_magic_capacitance"),
            data.spell_fault("arcana_aftermath_capacitance_zap"),
            data.spell_fault("arcana_aftermath_capacitance_stun")
        );
        let make = |wave, known: &[(&str, u8)]| {
            let floor = Cell {
                terrain: data.terrain("t_floor").unwrap(),
                furniture: None,
            };
            let map = Map::from_cells(&data, 4, 1, vec![floor; 4]);
            let mut w = World::new(map, Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(Survivor::new(&data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_needs().unwrap();
            w.enable_disease_progression().unwrap();
            w.enable_parasites().unwrap();
            w.enable_starting_surgery(&["bio_power_storage"], 8)
                .unwrap();
            w.enable_magic(8, known).unwrap();
            w
        };
        let old = make(crate::Wave::of_release("0.260.0").unwrap(), &[]);
        assert!(old.playable_spell("arcana_magic_harden_senses").is_none());
        assert!(old.playable_spell("arcana_magic_capacitance").is_none());

        let mut w = make(
            crate::Wave::CURRENT,
            &[
                ("arcana_magic_harden_senses", 1),
                ("arcana_magic_capacitance", 1),
            ],
        );
        let second = w.elapsed_moves() / 100;
        let _ = w.dose_at(
            crate::Dose {
                id: "blind",
                seconds: 60,
                part: None,
                intensity: 1,
            },
            second,
        );
        let _ = w.dose_at(
            crate::Dose {
                id: "dazed",
                seconds: 60,
                part: None,
                intensity: 1,
            },
            second,
        );
        assert!(
            w.cast_spell("arcana_magic_harden_senses", Point { x: 0, y: 0 })
                .unwrap()
                .success
        );
        assert!(w.has_spell_effect("hardened_senses"));
        assert!(w.has_spell_effect("magic_sign_exertion"));
        assert!(w
            .native_modifiers()
            .all(|m| m.id != "blind" && m.id != "dazed"));

        w.drain_bionic_power_j(150_000);
        let before_moves = w.elapsed_moves();
        let before_j = w.bionic_power_j();
        assert!(
            w.cast_spell("arcana_magic_capacitance", Point { x: 0, y: 0 })
                .unwrap()
                .success
        );
        assert!(
            w.bionic_power_j() > before_j,
            "expected capacitance to restore bionic power"
        );
        assert!(w.has_spell_effect("zapped"));
        assert!(
            w.elapsed_moves() >= before_moves + 400,
            "expected capacitance stun (-400 moves)"
        );
    }
}
