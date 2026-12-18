//! Expand only an explicitly selected spell pack. Legacy spellbooks and
//! fingerprints must retain their original set of supported definitions.
use super::{damage, energy, Catalog, Scale, Spell, SpellEffect, SpellEnergy};
use crate::crafting::{RecipeCatalog, Requirements};
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;
use std::{collections::BTreeMap, path::Path};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SpellShape {
    Blast,
    Projectile,
    Cone,
    Line,
}

#[derive(Debug, Serialize)]
pub struct SpellRules {
    pub shape: SpellShape,
    pub skill: String,
    pub difficulty: u8,
    pub scale_per: bool,
    pub(crate) melee_edge: bool,
    pub components: Option<Requirements>,
    pub status: Option<String>,
    pub(crate) speed: i16,
    pub(crate) speed_step: i16,
    pub(crate) intensity_cap: u8,
    pub(crate) strength: i16,
    pub(crate) dexterity: i16,
    pub(crate) perception: i16,
    pub(crate) intelligence: i16,
    duration: Scale,
    dot: Scale,
}
impl SpellRules {
    /// BN converts duration in moves to whole seconds before adding an effect.
    pub fn duration(&self, level: u8) -> u32 {
        self.duration.at(level).max(0) as u32 / 100
    }
    pub(crate) fn longest(&self, level: u8, random: bool) -> u32 {
        if random {
            self.duration(level)
                .max(self.duration.limit.max(0) as u32 / 100)
        } else {
            self.duration(level)
        }
    }
    pub fn damage_per_turn(&self, level: u8) -> u16 {
        self.dot.at(level).clamp(0, 65535) as u16
    }
}

impl Catalog {
    pub fn spell_progression(&self) -> bool {
        self.magic.progression.is_some()
    }

    /// Read BN's actual requirement groups and effect modifiers before the
    /// physical manuals are filtered by the available spell implementations.
    pub fn enable_spell_progression(&mut self, root: &Path) -> Result<()> {
        ensure!(
            !self.spell_progression(),
            "spell progression already enabled"
        );
        let recipes = RecipeCatalog::from_json(&super::super::read_data_file(
            &root.join("requirements/spell_requirements.json"),
        )?)?;
        let mut effects = BTreeMap::new();
        for row in super::super::optional::load(&root.join("effects"), &["effect_type"])? {
            effects.insert(super::super::optional::id(&row)?.to_owned(), row);
        }
        let mut spells = BTreeMap::new();
        for (id, original) in &self.magic.spells {
            let mut spell = Spell::read(&original.original)?;
            spell
                .expand(&effects, &recipes)
                .with_context(|| format!("reading spell {id}"))?;
            spells.insert(id.clone(), spell);
        }
        self.magic.spells = spells;
        self.magic.progression = Some(1);
        Ok(())
    }
}

impl Spell {
    fn expand(&mut self, effects: &BTreeMap<String, Value>, recipes: &RecipeCatalog) -> Result<()> {
        let row = &self.original;
        self.effect = None;
        if [
            "extra_effects",
            "field_id",
            "spell_components",
            "targeted_monster_ids",
            "effect_filter",
            "min_accuracy",
        ]
        .iter()
        .any(|k| row.get(*k).is_some())
            || [
                "RANDOM_AOE",
                "RANDOM_TARGET",
                "MOD_MELEE_STAM",
                "MOD_MELEE_DAMAGE",
                "MOD_MELEE_MOVES",
                "SWAP_POS",
                "WONDER",
                "PERMANENT",
                "DIVIDE_DAMAGE",
                "DAMAGE_TERRAIN",
            ]
            .iter()
            .any(|k| self.flags.contains(*k))
            || self.energy.base < 0
            || self.time.base < 0
            || self.level_cap > 60
        {
            return Ok(());
        }
        // CRT melee weapons currently expose bash and one cutting or stabbing edge.
        // Only accept a bonus we can combine into the spell's own damage type.
        let melee_edge = if let Some(kinds) = row.get("melee_dam") {
            let Some(kinds) = kinds.as_array() else {
                return Ok(());
            };
            if row["damage_type"] != "cut"
                || !kinds.iter().any(|k| k == "cut")
                || kinds.iter().any(|k| k != "cut" && k != "elemental")
            {
                return Ok(());
            }
            true
        } else {
            false
        };
        self.source = match row["energy_source"].as_str().unwrap_or("NONE") {
            "HP" => SpellEnergy::Health,
            "FATIGUE" => SpellEnergy::Fatigue,
            s => {
                if let Some(e) = energy(s) {
                    e
                } else {
                    return Ok(());
                }
            }
        };
        let components = if let Some(id) = row.get("components") {
            let req = recipes
                .requirements(id.as_str().context("invalid components id")?)
                .context("unknown spell requirements")?;
            if !req.tools.is_empty() || !req.qualities.is_empty() || req.components.is_empty() {
                return Ok(());
            }
            Some(req.clone())
        } else {
            None
        };
        let mut shape = SpellShape::Blast;
        let mut status = None;
        let effect_str = row["effect_str"].as_str().unwrap_or("");
        let duration = Scale::read(row, "min_duration", "max_duration", "duration_increment")?;
        let dot = Scale::read(row, "min_dot", "max_dot", "dot_increment")?;
        let hostile = self.targets.contains("hostile");
        let own = self.targets.contains("self");
        let power = self.power.base;
        let mut mods = &Value::Null;
        let effect = match row["effect"].as_str() {
            Some(
                name @ ("target_attack" | "projectile_attack" | "cone_attack" | "line_attack"),
            ) => {
                shape = match name {
                    "projectile_attack" => SpellShape::Projectile,
                    "cone_attack" => SpellShape::Cone,
                    "line_attack" => SpellShape::Line,
                    _ => SpellShape::Blast,
                };
                if !effect_str.is_empty() {
                    match effect_str {
                        "downed" | "stunned" | "blind" if hostile => {}
                        "cold" | "bio_acidburn" if duration.base == 0 && power > 0 => {}
                        "magic_slowed"
                        | "entangled"
                        | "root_impale"
                        | "effect_ethereal_grasp"
                        | "biomancer_dart_venom"
                            if hostile =>
                        {
                            mods = effects.get(effect_str).context("missing monster effect")?;
                        }
                        "haste" | "synaptic_stim" | "bless" | "invisibility" | "dark_sight"
                        | "ward_cold" | "ward_fire" | "ward_acid" | "ward_lightning"
                        | "ogres_strength" | "cats_grace" | "eagles_sight" | "foxs_cunning"
                            if own =>
                        {
                            mods = effects.get(effect_str).context("missing self effect")?;
                        }
                        _ => return Ok(()),
                    }
                    if duration.base >= 100 {
                        status = Some(effect_str.to_owned())
                    }
                }
                if power < 0 && own && status.is_none() {
                    Some(SpellEffect::Heal)
                } else if hostile && (power > 0 || self.power.limit > 0 || status.is_some()) {
                    damage(row["damage_type"].as_str().unwrap_or("true")).map(SpellEffect::Attack)
                } else if own && status.is_some() && power == 0 {
                    Some(SpellEffect::Enchant)
                } else {
                    None
                }
            }
            Some("recover_energy") if own => match effect_str {
                "PAIN" => Some(SpellEffect::Recover(SpellEnergy::Pain)),
                "FATIGUE" => Some(SpellEffect::Recover(SpellEnergy::Fatigue)),
                s => energy(s)
                    .filter(|e| *e != SpellEnergy::None)
                    .map(SpellEffect::Recover),
            },
            Some("noise") if power > 0 && (own || self.targets.contains("ground")) => {
                Some(SpellEffect::Noise)
            }
            _ => None,
        };
        if effect.is_none() {
            return Ok(());
        }
        let modifier = |group: &str, k: &str| mods[group][k][0].as_f64().unwrap_or(0.) as i16;
        self.rules = Some(SpellRules {
            shape,
            skill: row["skill"].as_str().unwrap_or("spellcraft").to_owned(),
            difficulty: u8::try_from(row["difficulty"].as_u64().unwrap_or(0))?,
            scale_per: row["scale_per"] == true,
            melee_edge,
            speed: modifier("base_mods", "speed_mod"),
            speed_step: modifier("scaling_mods", "speed_mod"),
            intensity_cap: u8::try_from(mods["max_intensity"].as_u64().unwrap_or(1))?.max(1),
            strength: modifier("base_mods", "str_mod"),
            dexterity: modifier("base_mods", "dex_mod"),
            perception: modifier("base_mods", "per_mod"),
            intelligence: modifier("base_mods", "int_mod"),
            status,
            components,
            duration,
            dot,
        });
        self.effect = effect;
        Ok(())
    }
}
