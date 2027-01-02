//! The native file records active traits and accumulated experience, not a
//! sequence of drinks or book lessons. Keep that baseline distinct from
//! subsequent CRT actions so a zero-turn save can be checked and restarted.

mod body;

use super::{BnSave, Catalog, Player, World};
use crate::{
    catalog::Kind,
    world::{
        bionics::{fueled, Bionics},
        magic::experience_limit,
        rules::Wave,
    },
    Spell,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize, Default)]
#[serde(default)]
pub(super) struct Native {
    my_bionics: Vec<Implant>,
    values: Value,
    power_level: Value,
    max_power_level: Value,
    magic: Option<Spellbook>,
    learned_recipes: Vec<String>,
    my_perks: Vec<String>,
}
impl Native {
    pub(super) fn values(&self) -> Option<&serde_json::Map<String, Value>> {
        self.values.as_object()
    }
}
#[derive(Deserialize)]
pub(super) struct Implant {
    id: String,
    #[serde(default)]
    powered: bool,
    #[serde(default)]
    ammo_count: u32,
    #[serde(default)]
    charge: i32,
    #[serde(default)]
    auto_start_threshold: Option<f64>,
    #[serde(default)]
    show_sprite: Option<bool>,
    #[serde(default)]
    bionic_tags: BTreeSet<String>,
    #[serde(default)]
    energy_stored: Value,
}
#[derive(Deserialize)]
struct Spellbook {
    mana: u32,
    #[serde(default)]
    spellbook: Vec<Lesson>,
}
#[derive(Deserialize)]
struct Lesson {
    id: String,
    xp: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Progress {
    mutations: BTreeSet<String>,
    // The standalone spell pack omits ordinary mutation definitions.
    // Keep only class identity in this case, without rerunning grants.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    spell_classes: BTreeSet<String>,
    implants: BTreeMap<String, u16>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    fuel: BTreeMap<String, u32>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    startup: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    auto_start: BTreeMap<String, u8>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    hidden: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    waste_fuel: BTreeSet<String>,
    active: BTreeSet<String>,
    power_j: u64,
    mana: Option<u32>,
    pub(super) spells: BTreeMap<String, u32>,
    recipes: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(in crate::world) perks: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "body::ImportedBody::is_empty")]
    body: body::ImportedBody,
}

pub(super) const CAPPED_SPELL_XP: &str = "Spell experience limited to the maximum level.";

fn valid_id(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= 256 && !id.chars().any(char::is_control)
}

/// A native level-zero spell is learned even when its XP is still zero.
/// Both teacher and student use the same bounds and optional-pack policy.
/// `find` returns the definition of a spell that the reader of the book can
/// use.
fn read_spells<'a>(
    lessons: Vec<Lesson>,
    data: &Catalog,
    find: impl Fn(&str) -> Option<&'a Spell>,
    warnings: &mut BTreeSet<String>,
) -> Result<BTreeMap<String, u32>> {
    let mut seen = BTreeSet::new();
    let mut spells = BTreeMap::new();
    for lesson in lessons {
        ensure!(
            valid_id(&lesson.id) && seen.insert(lesson.id.clone()) && lesson.xp <= i32::MAX as u32,
            "invalid or duplicate BN spell"
        );
        if !data.spell_progression() {
            warnings.insert("Use --magical-nights to import supported spells and mana.".into());
            continue;
        }
        let Some(spell) = find(&lesson.id) else {
            warnings.insert("Unavailable or unsupported spells were omitted.".into());
            continue;
        };
        let limit = experience_limit(spell);
        if lesson.xp > limit {
            warnings.insert(CAPPED_SPELL_XP.into());
        }
        spells.insert(lesson.id, lesson.xp.min(limit));
    }
    Ok(spells)
}

pub(super) fn resident_spells(
    row: &Value,
    data: &Catalog,
    warnings: &mut BTreeSet<String>,
) -> Result<BTreeMap<String, u32>> {
    if !data.spell_teachers_enabled() {
        return Ok(BTreeMap::new());
    }
    let Some(book) = row["magic"].get("spellbook") else {
        return Ok(BTreeMap::new());
    };
    ensure!(
        book.as_array().is_some_and(|v| v.len() <= 4096),
        "invalid BN resident spell book"
    );
    // Instruction covers only the spells from before the first rule wave.
    let taught = |id: &str| data.spell(id).filter(|s| s.supported());
    read_spells(Vec::<Lesson>::deserialize(book)?, data, taught, warnings)
}

impl Progress {
    pub(super) fn mutation_ids(&self) -> impl Iterator<Item = &str> {
        self.mutations.iter().map(String::as_str)
    }

    pub(super) fn unmodified_rider(&self) -> bool {
        self.mutations.is_empty() && self.implants.is_empty()
    }

    pub(super) fn read(
        player: &mut Player,
        data: &Catalog,
        wave: Wave,
        warnings: &mut BTreeSet<String>,
    ) -> Result<Self> {
        let input = std::mem::take(&mut player.progress);
        ensure!(input.my_bionics.len() <= 4096, "too many BN implants");
        let mut result = Self::default();
        let resumes = wave.reaches(crate::world::gates::SM_IMPORT_BODY);
        let standalone_class =
            |id: &str| data.mutation(id).is_none() && data.spell_class_grants(id).is_some();
        player.traits.retain(|id| {
            if standalone_class(id) {
                result.spell_classes.insert(id.clone());
                return false;
            }
            if data.mutation(id).is_some_and(|m| !m.debug) {
                return true;
            }
            warnings.insert("Unknown or debug inborn traits were omitted.".into());
            false
        });
        for (id, state) in &player.mutations {
            ensure!(valid_id(id) && state.is_object(), "invalid BN mutation");
            if standalone_class(id) {
                result.spell_classes.insert(id.clone());
                continue;
            }
            let Some(def) = data.mutation(id).filter(|m| !m.debug) else {
                warnings.insert("Unknown or debug mutations were omitted.".into());
                continue;
            };
            if !player.traits.contains(id) {
                result.mutations.insert(id.clone());
            }
            if !def.supported() {
                warnings
                    .insert("Some mutation names are retained without all their effects.".into());
            }
            if resumes {
                result.body.read_mutation(data, id, state, warnings)?;
            } else if state["powered"] == true {
                warnings.insert("Active mutation timers were reset.".into());
            }
        }
        // What every import kept takes its slots first.
        let earlier = |id: &str| {
            data.bionic(id).is_some_and(|b| {
                data.bionic_support(b, Some(wave)) || b.food_parasite_immune || b.taste_blocker()
            })
        };
        let limited =
            !wave.reaches(crate::world::gates::SM_CBM_SLOTS) || data.counts_bionic_slots();
        let mut slots = body::Slots::default();
        for module in input.my_bionics.iter().filter(|m| earlier(&m.id)) {
            slots.add(data, &module.id);
        }
        for module in input.my_bionics {
            ensure!(valid_id(&module.id), "invalid BN implant id");
            let Some(b) = data.bionic(&module.id).filter(|b| {
                data.bionic_support(b, Some(wave))
                    || b.food_parasite_immune
                    || b.taste_blocker()
                    || body::keeps(&b.id, wave)
                    || ups_bionic(b, wave)
            }) else {
                warnings.insert(if resumes {
                    body::omitted(&module.id)
                } else {
                    "Unsupported bionic modules were omitted.".into()
                });
                continue;
            };
            if limited && !earlier(&module.id) && !slots.take(data, &module.id) {
                warnings.insert(body::crowded(&module.id));
                continue;
            }
            if module.show_sprite == Some(false) {
                result.hidden.insert(module.id.clone());
            }
            let generator = data.implant_rules() && fueled(b);
            if generator {
                if module.bionic_tags.contains("SAFE_FUEL_OFF") {
                    result.waste_fuel.insert(module.id.clone());
                }
                if b.time == 1 && module.powered && module.charge > 0 {
                    ensure!(module.charge == 1, "invalid generator timer");
                    result.startup.insert(module.id.clone());
                }
                if let Some(n) = module.auto_start_threshold {
                    if n != -1. {
                        ensure!(
                            (0.0..=1.0).contains(&n),
                            "invalid automatic generator threshold"
                        );
                        result
                            .auto_start
                            .insert(module.id.clone(), (n * 100.).round() as u8);
                    }
                }
            }
            let switch = data.added_bionic(b, Some(wave)) == Some(Kind::Switch);
            // BN writes 0 or 1. The first second after a switch is free.
            if switch && module.powered && module.charge > 0 {
                result.startup.insert(module.id.clone());
            }
            let on = module.powered
                && (data.surgical_switch(b)
                    || generator
                    || b.taste_blocker()
                    || switch
                    || body::keeps_on(&b.id, wave)
                    || ups_bionic(b, wave));
            if resumes {
                result.body.read_module(data, wave, &module, on)?;
            }
            if on {
                result.active.insert(module.id.clone());
            } else if module.powered || module.ammo_count != 0 {
                warnings.insert("Some bionic activation or ammunition states were reset.".into());
            }
            let count = result.implants.entry(module.id).or_default();
            *count = count.checked_add(1).context("too many BN implants")?;
        }
        if data.implant_rules() {
            // A deployed BN weapon appears both in my_bionics and as the
            // current fake weapon. The activation is the sole owner in CRT.
            if let Some(weapon) = result
                .active
                .iter()
                .filter_map(|id| data.bionic(id))
                .find(|b| b.implant_weapon())
                .and_then(|b| b.fake_item.as_deref())
            {
                if let Some(item) = player.weapon.take() {
                    ensure!(
                        item["typeid"] == weapon || item["typeid"] == "null",
                        "conflicting physical and bionic weapons"
                    );
                }
            }
            for name in result.implants.keys() {
                let b = data.bionic(name).expect("known implant");
                if !b.generator() || b.fuel_capacity == 0 {
                    continue;
                }
                for id in &b.fuel_options {
                    if let Some(v) = input.values.get(id) {
                        let n = v
                            .as_str()
                            .and_then(|s| s.parse::<u32>().ok())
                            .or_else(|| v.as_u64().and_then(|n| n.try_into().ok()))
                            .context("invalid BN bionic fuel")?;
                        if n > 0 {
                            result.fuel.insert(id.clone(), n);
                        }
                    }
                }
            }
            Bionics::validate_fuel(data, &result.implants, &result.fuel, Some(wave))?;
        }
        result.power_j = u64::from(crate::catalog::joules(&input.power_level)?);
        let capacity = Bionics::check_import(
            data,
            &result.implants,
            &result.active,
            result.power_j,
            Some(wave),
        )?;
        if !input.max_power_level.is_null() {
            let limit = u64::from(crate::catalog::joules(&input.max_power_level)?);
            ensure!(result.power_j <= limit, "BN power exceeds stated capacity");
            if capacity != limit {
                warnings
                    .insert("Storage capacity was recalculated from the installed modules.".into());
            }
        }
        if let Some(book) = input.magic {
            let limit = crate::world::magic::maximum_mana(u8::try_from(player.int_max)?);
            if data.spell_progression() {
                if book.mana > limit {
                    warnings.insert("Mana limited to the CRT maximum.".into());
                }
                result.mana = Some(book.mana.min(limit));
            }
            let known = |id: &str| data.playable_spell(id, |number| wave.reaches(number));
            result.spells = read_spells(book.spellbook, data, known, warnings)?;
        }
        if !input.learned_recipes.is_empty() {
            let catalog = data.recipe_catalog()?;
            let mut seen = BTreeSet::new();
            for id in input.learned_recipes {
                ensure!(
                    valid_id(&id) && seen.insert(id.clone()),
                    "invalid or duplicate BN recipe"
                );
                if catalog.get(&id).is_some_and(|r| !r.never_learn) {
                    result.recipes.insert(id);
                } else {
                    warnings.insert("Unavailable or non-learnable recipes were omitted.".into());
                }
            }
        }
        if !input.my_perks.is_empty() {
            read_perks(input.my_perks, data, wave, &mut result, warnings)?;
        }
        Ok(result)
    }

    pub(super) fn validate(&self, save: &BnSave) -> Result<()> {
        self.body.validate(save)?;
        ensure!(
            self.mutations.is_disjoint(&save.profile.traits)
                && self.spell_classes.is_disjoint(&save.profile.traits)
                && self.spell_classes.is_disjoint(&self.mutations)
                && self
                    .mutations
                    .iter()
                    .chain(&self.spell_classes)
                    .chain(self.implants.keys())
                    .chain(self.spells.keys())
                    .chain(&self.recipes)
                    .chain(&self.perks)
                    .all(|id| valid_id(id))
                && (self.perks.is_empty() || save.in_wave(crate::world::gates::LUA_PERKS))
                && self.startup.is_subset(&self.active)
                && self
                    .hidden
                    .iter()
                    .chain(&self.waste_fuel)
                    .all(|id| self.implants.contains_key(id))
                && self
                    .auto_start
                    .iter()
                    .all(|(id, n)| self.implants.contains_key(id) && *n <= 100)
                && self.fuel.len() <= 64
                && self.fuel.iter().all(|(s, n)| valid_id(s) && *n > 0)
                && self.implants.len() <= 4096
                && self.implants.values().all(|&n| n != 0)
                && self.implants.values().map(|&n| u64::from(n)).sum::<u64>() <= 4096
                && self.active.iter().all(|id| self.implants.contains_key(id))
                && self.mana.map_or(self.spells.is_empty(), |n| n
                    <= crate::world::magic::maximum_mana(save.profile.stats.intelligence))
                && self.spells.values().all(|&n| n <= i32::MAX as u32),
            "invalid imported BN abilities"
        );
        Ok(())
    }

    pub(super) fn apply(
        &self,
        save: &BnSave,
        world: &mut World<'_>,
        extras: &[&str],
    ) -> Result<()> {
        let data = world.map().catalog();
        let intelligence = save.profile.stats.intelligence;
        if !self.recipes.is_empty() {
            let recipes = data.recipe_catalog()?;
            ensure!(
                self.recipes
                    .iter()
                    .all(|id| recipes.get(id).is_some_and(|r| !r.never_learn)),
                "changed imported recipe"
            );
        }
        ensure!(
            save.profile
                .traits
                .iter()
                .all(|id| data.mutation(id).is_some_and(|m| !m.debug)),
            "unavailable or debug inborn trait"
        );
        let traits: Vec<_> = save.profile.traits.iter().map(String::as_str).collect();
        world.enable_mutations(&traits)?;
        world.import_mutations(&self.mutations, &self.spell_classes)?;
        world.recalc_imported_health(save.health);
        // Check the original power before the optional starter kit adds storage.
        Bionics::check_import(
            data,
            &self.implants,
            &self.active,
            self.power_j,
            world.wave(),
        )?;
        let mut installed: Vec<_> = self
            .implants
            .iter()
            .flat_map(|(id, &n)| std::iter::repeat(id.as_str()).take(usize::from(n)))
            .collect();
        for &id in extras {
            if !installed.contains(&id) {
                installed.push(id);
            }
        }
        world.enable_imported_surgery(&installed, self.power_j, intelligence)?;
        world.activate_imported_bionics(&self.active)?;
        world.import_implant_fuel(&self.fuel, &self.startup, &self.auto_start)?;
        for id in &self.hidden {
            world.toggle_bionic_sprite(id)?;
        }
        for id in &self.waste_fuel {
            world.toggle_bionic_fuel_saving(id)?;
        }
        self.body.apply(world)?;
        if !self.perks.is_empty() {
            world.import_perks(&self.perks)?;
        }
        if data.spell_progression() {
            world.import_magic(intelligence, &self.spells, self.mana)?;
        } else {
            ensure!(
                self.mana.is_none() && self.spells.is_empty(),
                "missing imported spell rules"
            );
        }
        Ok(())
    }
}

pub(in crate::world) fn read_perks(
    input: Vec<String>,
    data: &Catalog,
    wave: Wave,
    result: &mut Progress,
    warnings: &mut BTreeSet<String>,
) -> Result<()> {
    if !wave.reaches(crate::world::gates::LUA_PERKS) {
        return Ok(());
    }
    let catalog = data.perk_catalog()?;
    for id in input {
        ensure!(valid_id(&id), "invalid BN perk id");
        if catalog.get(&id).is_none() {
            warnings.insert(format!("Unknown BN perk preserved: {id}"));
        }
        result.perks.insert(id);
    }
    Ok(())
}

impl BnSave {
    /// Earlier CRT imports did not store any data from the BN spell book.
    pub fn includes_progress(&self) -> bool {
        self.progress.is_some()
    }
    pub fn learned_recipes(&self) -> impl Iterator<Item = &str> {
        self.progress
            .iter()
            .flat_map(|p| &p.recipes)
            .map(String::as_str)
    }
}

/// The Unified Power System, which `enable_bionics` allows by the same rule.
fn ups_bionic(b: &crate::Bionic, wave: crate::Wave) -> bool {
    b.id == "bio_ups" && wave.reaches(crate::world::gates::ITEMS_UPS)
}
