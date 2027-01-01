//! Expand only an explicitly selected spell pack. Legacy spellbooks and
//! fingerprints must retain their original set of supported definitions.
use super::super::optional::{all, id, load};
pub(crate) use super::chains::Followup;
use super::coverage::Roster;
use super::{damage, energy, Catalog, Scale, Spell, SpellEffect, SpellEnergy};
use crate::crafting::{RecipeCatalog, Requirements};
use crate::{random::Random, FieldKind};
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;
use std::{collections::BTreeMap, ops::RangeInclusive, path::Path};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SpellShape {
    Blast,
    Projectile,
    Cone,
    Line,
}

#[derive(Debug, Serialize)]
struct SpellField {
    kind: FieldKind,
    intensity: Scale,
    chance: u32,
    variance: f64,
}

#[derive(Debug, Serialize)]
pub struct SpellRules {
    #[serde(skip_serializing_if = "Option::is_none")]
    field: Option<SpellField>,
    pub shape: SpellShape,
    pub skill: String,
    pub difficulty: u8,
    pub scale_per: bool,
    pub(crate) melee_edge: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) followups: Vec<Followup>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) melee_types: Vec<crate::DamageType>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) targets: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) modifiers: Option<Box<PhysicalEffect>>,
    pub components: Option<Requirements>,
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
    pub(crate) speed: i16,
    pub(crate) speed_step: i16,
    pub(crate) intensity_cap: u16,
    pub(crate) strength: i16,
    pub(crate) dexterity: i16,
    pub(crate) perception: i16,
    pub(crate) intelligence: i16,
    duration: Scale,
    dot: Scale,
}
/// The subset of BN's effect_type modifiers consumed by physical spell effects.
#[derive(Debug, Serialize)]
pub(crate) struct PhysicalEffect {
    pub(crate) cap: u32,
    pub(crate) periodic: Vec<(String, i32, u32)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) ticks: Vec<(String, i32, u32)>,
}

impl PhysicalEffect {
    fn read(mods: &Value) -> Result<Self> {
        let cap = mods
            .get("max_duration")
            .map(|v| {
                u32::try_from(super::super::food::duration(v).context("bad effect duration")?)
                    .context("invalid effect cap")
            })
            .transpose()?
            .unwrap_or(u32::MAX);
        let base = &mods["base_mods"];
        let mut periodic = Vec::new();
        let mut ticks = Vec::new();
        for stat in [
            "fatigue", "hunger", "thirst", "health", "stamina", "pain", "vomit",
        ] {
            let amount = base[format!("{stat}_min")][0].as_i64();
            let chance = base[format!("{stat}_chance")][0].as_u64();
            let tick = base[format!("{stat}_tick")][0].as_u64();
            if amount == Some(0) && tick == Some(0) {
                // BN uses a zero first entry for an effect that ticks only on resisted targets.
                continue;
            }
            if let Some(interval) = tick.filter(|_| chance.is_none()) {
                ensure!(interval > 0, "invalid effect tick");
                ticks.push((
                    stat.to_owned(),
                    i32::try_from(amount.unwrap_or(1))?,
                    u32::try_from(interval)?,
                ));
            } else if amount.is_some() || chance.is_some() {
                let denominator = u32::try_from(chance.unwrap_or(1))?;
                ensure!(denominator > 0, "invalid effect probability");
                periodic.push((
                    stat.to_owned(),
                    i32::try_from(amount.unwrap_or(1))?,
                    denominator,
                ));
            }
        }
        Ok(Self {
            cap,
            periodic,
            ticks,
        })
    }
}

impl SpellRules {
    /// Additional effects run in source order and share the outer casting cost.
    pub fn followups(&self) -> impl ExactSizeIterator<Item = (&str, bool)> {
        self.followups.iter().map(|s| (s.id.as_str(), s.hit_self))
    }

    fn duration_cap(&self) -> u32 {
        self.modifiers.as_ref().map_or(u32::MAX, |m| m.cap)
    }

    pub fn field_kind(&self) -> Option<FieldKind> {
        self.field.as_ref().map(|f| f.kind)
    }

    pub(crate) fn field_roll(&self, level: u8, rng: &mut Random) -> Option<u8> {
        let field = self.field.as_ref()?;
        let base = field.intensity.at(level);
        let variance = (f64::from(base) * field.variance) as i32;
        let intensity = if variance > 0 {
            base - variance + rng.below(2 * variance as u64 + 1) as i32
        } else {
            base
        };
        if intensity <= 0 || field.chance > 1 && rng.below(u64::from(field.chance)) != 0 {
            return None;
        }
        Some(intensity.min(3) as u8)
    }

    /// BN converts duration in moves to whole seconds before adding an effect.
    pub fn duration(&self, level: u8) -> u32 {
        (self.duration.at(level).max(0) as u32 / 100).min(self.duration_cap())
    }
    fn longest(&self, level: u8, random: bool) -> u32 {
        if random {
            self.duration(level)
                .max(self.duration.limit.max(0) as u32 / 100)
                .min(self.duration_cap())
        } else {
            self.duration(level)
        }
    }
    pub fn damage_per_turn(&self, level: u8) -> u16 {
        self.dot.at(level).clamp(0, 65535) as u16
    }
}

impl Spell {
    /// The shortest and the longest time in seconds that the status can last.
    /// They differ only when each cast rolls its own time.
    pub fn seconds(&self, level: u8) -> RangeInclusive<u32> {
        self.rules.as_ref().map_or(0..=0, |r| {
            r.duration(level)..=r.longest(level, self.flags.contains("RANDOM_DURATION"))
        })
    }
}

impl Catalog {
    pub fn spell_progression(&self) -> bool {
        self.magic.progression.is_some()
    }

    /// Read BN's actual requirement groups and effect modifiers before the
    /// physical manuals are filtered by the available spell implementations.
    pub fn enable_spell_progression(&mut self, root: &Path) -> Result<()> {
        self.resolve_magic(root, false, false)
    }

    /// Load only physical objects named by creation spells. The full mod
    /// overlay may already have provided those objects and all its books.
    pub fn enable_arcana(&mut self, root: &Path) -> Result<()> {
        self.load_arcana(root, false)
    }
    /// Keep previous campaigns on the original roster and fingerprints.
    pub fn enable_spell_effects(&mut self, root: &Path) -> Result<()> {
        self.load_arcana(root, true)
    }
    fn load_arcana(&mut self, root: &Path, extended: bool) -> Result<()> {
        ensure!(
            !self.spell_progression(),
            "spell progression already enabled"
        );
        for row in load(
            &root.join("ter_fur_transform"),
            &all(&["ter_furn_transform"]),
        )? {
            if matches!(
                row["id"].as_str(),
                Some("druidic_renewal" | "move_earth" | "fungicide")
            ) {
                self.magic.transformations.insert(id(&row)?.to_owned(), row);
            }
        }
        let objects = self
            .magic
            .spells
            .values()
            .filter(|s| s.original["effect"] == "spawn_item")
            .filter_map(|s| s.original["effect_str"].as_str().map(str::to_owned))
            .collect();
        for file in ["ethereal_items.json", "class_items.json"] {
            self.load_conjurations(&root.join("items").join(file), &objects)?;
        }
        if extended {
            self.load_conjurations(&root.join("items/mana_crystals.json"), &objects)?;
            self.load_summon_types(root)?;
        }
        self.resolve_magic(root, true, extended)?;
        for file in ["spell_scrolls.json", "martial_notes.json"] {
            self.load_spellbooks(&root.join("items").join(file))?;
        }
        Ok(())
    }

    fn resolve_magic(&mut self, root: &Path, arcana: bool, extended: bool) -> Result<()> {
        ensure!(
            !self.spell_progression(),
            "spell progression already enabled"
        );
        let recipes = RecipeCatalog::from_json(&super::super::read_data_file(
            &root.join("requirements/spell_requirements.json"),
        )?)?;
        let mut effects = BTreeMap::new();
        for row in load(&root.join("effects"), &all(&["effect_type"]))? {
            effects.insert(id(&row)?.to_owned(), row);
        }
        let mut spells = BTreeMap::new();
        let pack = Expansion {
            effects: &effects,
            recipes: &recipes,
            arcana: arcana.then_some(&*self),
            extended,
            later: false,
            items: false,
        };
        for (id, original) in &self.magic.spells {
            let mut spell = Spell::read(&original.original)?;
            spell
                .expand(&pack)
                .with_context(|| format!("reading spell {id}"))?;
            spells.insert(id.clone(), spell);
        }
        if extended {
            super::chains::validate(&mut spells);
            self.load_later_summons(root)?;
            let mut later_effects = effects.clone();
            for id in [
                "magic_sign_exertion",
                "hardened_senses",
                "zapped",
                "arcana_evil_mimic",
            ] {
                if let Some(raw) = self
                    .effect_types
                    .get(id)
                    .and_then(|e| e.spell_mods.as_ref())
                {
                    later_effects
                        .entry(id.to_owned())
                        .or_insert_with(|| raw.clone());
                }
            }
            let pack = Expansion {
                effects: &later_effects,
                recipes: &recipes,
                arcana: Some(&*self),
                extended,
                later: true,
                items: false,
            };
            let later = Roster::new(self, &spells, &pack);
            self.magic.later = later;
        }
        self.magic.spells = spells;
        self.magic.progression = Some(if extended {
            3
        } else if arcana {
            2
        } else {
            1
        });
        if extended {
            self.resolve_item_spells();
        }
        Ok(())
    }
}

/// The parts of a pack that spells refer to, and the rules they may use.
pub(super) struct Expansion<'a> {
    pub(super) effects: &'a BTreeMap<String, Value>,
    pub(super) recipes: &'a RecipeCatalog,
    pub(super) arcana: Option<&'a Catalog>,
    pub(super) extended: bool,
    pub(super) items: bool,
    /// Accept the rules that came after the extended pack.
    pub(super) later: bool,
}

impl Spell {
    pub(super) fn expand(&mut self, pack: &Expansion<'_>) -> Result<()> {
        let &Expansion {
            effects,
            recipes,
            arcana,
            extended,
            later,
            items,
        } = pack;
        let row = &self.original;
        self.effect = None;
        let name = row["effect"].as_str().unwrap_or("");
        let creates = arcana.is_some() && name == "spawn_item";
        let blink = arcana.is_some()
            && name == "target_attack"
            && self.flags.contains("SWAP_POS")
            && self.targets.contains("ground")
            && self.power.base == 0;
        let melee = extended
            && self.flags.contains("PHYSICAL")
            && row["energy_source"] == "STAMINA"
            && self.flags.contains("MOD_MELEE_MOVES")
            && self.flags.contains("MOD_MELEE_STAM");
        let swap = extended
            && self.flags.contains("SWAP_POS")
            && name == "target_attack"
            && self.targets.contains("hostile");
        // Unscaled monster-only attacks use the monster spell actor. There is
        // no player spellbook path for those automatic summons.
        // A conjured vehicle that stays (BN `spawn_summoned_vehicle`).
        let conjures = matches!(self.rite, Some(crate::Rite::Vehicle(_)));
        let permanent = extended
            && (self.scale_int || items)
            && name == "summon"
            && self.flags.contains("HOSTILE_SUMMON")
            && self.flags.contains("PERMANENT");
        if !extended && row.get("extra_effects").is_some()
            || row.get("targeted_monster_ids").is_some() && !swap && !items
            || self.flags.contains("RANDOM_TARGET")
                && !(later || extended && self.id == "manatouched_seeker_bolts")
            || !melee
                && (self.flags.contains("MOD_MELEE_STAM") || self.flags.contains("MOD_MELEE_MOVES"))
            || !later && (row.get("min_accuracy").is_some() || self.flags.contains("WONDER"))
            || ["spell_components", "effect_filter"]
                .iter()
                .any(|k| row.get(*k).is_some())
            || ["RANDOM_AOE", "MOD_MELEE_DAMAGE"]
                .iter()
                .any(|k| self.flags.contains(*k))
            || !items
                && (self.flags.contains("DIVIDE_DAMAGE") || self.flags.contains("DAMAGE_TERRAIN"))
            || self.flags.contains("SWAP_POS") && !blink && !swap
            || self.flags.contains("PERMANENT") && !creates && !permanent && !conjures
            || (self.energy.base < 0 || self.time.base < 0) && !melee
            || self.level_cap > 60
        {
            return Ok(());
        }
        let field = if let Some(id) = row.get("field_id") {
            // More supported spells would change the lessons of older games.
            let kind = id.as_str().and_then(if items {
                FieldKind::spell_field
            } else {
                FieldKind::from_id
            });
            let Some(kind) = kind.filter(|kind| items || kind.classic()) else {
                return Ok(());
            };
            if arcana.is_none()
                || matches!(
                    kind,
                    FieldKind::Web | FieldKind::FungalHaze | FieldKind::FungicidalGas
                )
            {
                return Ok(());
            }
            let intensity = Scale::read(
                row,
                "min_field_intensity",
                "max_field_intensity",
                "field_intensity_increment",
            )?;
            let chance = row
                .get("field_chance")
                .map_or(Ok(1u32), |v| serde_json::from_value(v.clone()))?;
            let variance = row
                .get("field_intensity_variance")
                .map_or(Ok(0.0f64), |v| serde_json::from_value(v.clone()))?;
            ensure!(
                chance > 0
                    && (0.0..=1.0).contains(&variance)
                    && (1..=65535).contains(&intensity.base)
                    && (1..=65535).contains(&intensity.limit),
                "invalid field parameters"
            );
            Some(SpellField {
                kind,
                intensity,
                chance,
                variance,
            })
        } else {
            None
        };
        // CRT melee weapons currently expose bash and one cutting or stabbing edge.
        // Only accept a bonus we can combine into the spell's own damage type.
        let mut melee_types = Vec::new();
        let melee_edge = if melee {
            use crate::DamageType::*;
            let Some(list) = row["melee_dam"].as_array() else {
                return Ok(());
            };
            for kind in list {
                match kind.as_str() {
                    Some("physical") => melee_types.extend([Bash, Cut, Stab]),
                    Some("elemental") => melee_types.extend([Acid, Heat, Cold, Electric]),
                    Some(k) => {
                        if let Some(d) = damage(k) {
                            melee_types.push(d)
                        } else {
                            return Ok(());
                        }
                    }
                    None => return Ok(()),
                }
            }
            melee_types.sort_unstable();
            melee_types.dedup();
            false
        } else if let Some(kinds) = row.get("melee_dam") {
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
        let mut product = None;
        let effect = match row["effect"].as_str() {
            // Its own effect never runs: the list of extra spells replaces it.
            _ if later && self.flags.contains("WONDER") => (power != 0
                && row["extra_effects"]
                    .as_array()
                    .is_some_and(|r| !r.is_empty()))
            .then_some(SpellEffect::Wonder),
            _ if self.rite.is_some() => Some(SpellEffect::Rite),
            Some("directed_push")
                if extended
                    && hostile
                    && self.range(self.level_cap) > 0
                    && power != 0
                    && self.radius.base == 0 =>
            {
                Some(SpellEffect::Push)
            }
            Some("dash") if extended && self.targets.contains("ground") => Some(SpellEffect::Dash),
            Some("target_attack") if swap && power == 0 => Some(SpellEffect::Swap),
            Some("ter_transform")
                if self.targets.contains("ground")
                    && arcana.is_some_and(|d| {
                        d.magic.transformations.contains_key(effect_str)
                            || items && d.magic.item_transforms.contains_key(effect_str)
                    }) =>
            {
                product = Some(effect_str.to_owned());
                Some(SpellEffect::Transform)
            }
            Some("spawn_item")
                if creates
                    && (own || self.targets.contains("none"))
                    && (duration.base >= 100 || self.flags.contains("PERMANENT"))
                    && arcana
                        .and_then(|d| d.item_definition(effect_str))
                        .is_some_and(|it| !it.liquid || self.flags.contains("PERMANENT")) =>
            {
                product = Some(effect_str.to_owned());
                Some(SpellEffect::Create)
            }
            Some("summon")
                if self.targets.contains("ground")
                    && (duration.base >= 100 || permanent)
                    && arcana
                        .and_then(|d| d.monster_definition(effect_str))
                        .is_some() =>
            {
                product = Some(effect_str.to_owned());
                Some(SpellEffect::Summon)
            }
            Some("teleport_random")
                if arcana.is_some()
                    && (self.targets.contains("none") || items && own)
                    && !self.flags.contains("UNSAFE_TELEPORT") =>
            {
                Some(SpellEffect::Teleport)
            }
            Some("pain_split") if arcana.is_some() && own => Some(SpellEffect::Redistribute),
            _ if blink => Some(SpellEffect::Blink),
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
                        "bio_boost"
                        | "blademaster_repose"
                        | "mana_fatigue"
                        | "bio_weave"
                        | "adventure_cure"
                        | "biomancer_visceral_side_effects"
                            if extended && own =>
                        {
                            mods = effects.get(effect_str).context("missing physical effect")?;
                        }
                        "downed" | "stunned" | "blind" if hostile => {}
                        "corroding" if later && hostile => {}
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
                        "magic_sign_exertion"
                        | "hardened_senses"
                        | "zapped"
                        | "arcana_evil_mimic"
                            if later && own =>
                        {
                            mods = effects
                                .get(effect_str)
                                .context("missing later self effect")?;
                        }
                        _ if items && effects.contains_key(effect_str) => {
                            mods = &effects[effect_str];
                        }
                        _ => return Ok(()),
                    }
                    if duration.base >= 100 {
                        status = Some(effect_str.to_owned())
                    }
                }
                if power < 0
                    && (own || arcana.is_some() && self.targets.contains("ally"))
                    && (status.is_none() || items)
                {
                    Some(SpellEffect::Heal)
                } else if items
                    && own
                    && power == 0
                    && self.power.limit == 0
                    && effect_str.is_empty()
                    && field.is_none()
                {
                    // Arcana uses a silent, zero-power attack as a weighted empty WONDER entry.
                    Some(SpellEffect::Attack(crate::DamageType::True))
                } else if (hostile || extended && own && power > 0 || items && field.is_some())
                    && (power > 0
                        || self.power.limit > 0
                        || status.is_some()
                        || later && field.is_some())
                {
                    damage(row["damage_type"].as_str().unwrap_or("true")).map(SpellEffect::Attack)
                } else if (own || items && self.targets.contains("ally"))
                    && status.is_some()
                    && power == 0
                {
                    Some(SpellEffect::Enchant)
                } else {
                    None
                }
            }
            Some("recover_energy") if own || items => match effect_str {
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
            field,
            shape,
            skill: row["skill"].as_str().unwrap_or("spellcraft").to_owned(),
            difficulty: u8::try_from(row["difficulty"].as_u64().unwrap_or(0))?,
            scale_per: row["scale_per"] == true,
            melee_edge,
            melee_types,
            modifiers: (extended
                && !mods.is_null()
                && (items
                    || matches!(
                        effect_str,
                        "bio_boost"
                            | "blademaster_repose"
                            | "mana_fatigue"
                            | "bio_weave"
                            | "adventure_cure"
                            | "biomancer_visceral_side_effects"
                            | "magic_sign_exertion"
                    )))
            .then(|| PhysicalEffect::read(mods).map(Box::new))
            .transpose()?,
            targets: row
                .get("targeted_monster_ids")
                .map(|v| serde_json::from_value(v.clone()))
                .transpose()?
                .unwrap_or_default(),
            followups: row
                .get("extra_effects")
                .map(|v| serde_json::from_value(v.clone()))
                .transpose()?
                .unwrap_or_default(),
            speed: modifier("base_mods", "speed_mod"),
            speed_step: modifier("scaling_mods", "speed_mod"),
            intensity_cap: u16::try_from(mods["max_intensity"].as_u64().unwrap_or(1))?.max(1),
            strength: modifier("base_mods", "str_mod"),
            dexterity: modifier("base_mods", "dex_mod"),
            perception: modifier("base_mods", "per_mod"),
            intelligence: modifier("base_mods", "int_mod"),
            status,
            product,
            components,
            duration,
            dot,
        });
        self.effect = effect;
        Ok(())
    }
}
