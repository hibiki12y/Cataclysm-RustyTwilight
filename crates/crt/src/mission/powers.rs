//! Optional starting supplies are part of the original campaign. Ordinary
//! professions keep their supported implants even without the extra kit.

use anyhow::{ensure, Context, Result};
use crt_core::{character::CharacterProfile, overmap::Site, Catalog, Direction, World};
use serde::{Deserialize, Serialize};
use std::path::Path;

use super::Mission;

/// Keep setup Copy while saves store the original BN ids, independent of
/// catalog ordering or any future additions to the list of starters.
#[derive(Clone, Copy, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Vec<String>", into = "Vec<&'static str>")]
pub(crate) struct StartingPowers(u16);

impl StartingPowers {
    const IDS: [&'static str; 10] = [
        "BIOLUM1",
        "BIOLUM2",
        "M_BLOOM",
        "NAUSEA",
        "SHELL2",
        "VINES3",
        "VOMITOUS",
        "WEB_ROPE",
        "WEB_WEAVER",
        "WINGS_INSECT",
    ];
    fn ids(self) -> impl Iterator<Item = &'static str> {
        Self::IDS
            .into_iter()
            .enumerate()
            .filter_map(move |(i, id)| (self.0 & (1 << i) != 0).then_some(id))
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.0 == 0
    }
    pub(crate) fn add(&mut self, id: &str) -> Result<()> {
        let i = Self::IDS
            .iter()
            .position(|&name| name == id)
            .with_context(|| format!("unsupported active mutation {id}"))?;
        ensure!(self.0 & (1 << i) == 0, "duplicate active mutation {id}");
        self.0 |= 1 << i;
        Ok(())
    }
}
impl TryFrom<Vec<String>> for StartingPowers {
    type Error = anyhow::Error;
    fn try_from(ids: Vec<String>) -> Result<Self> {
        let mut powers = Self::default();
        for id in ids {
            powers.add(&id)?;
        }
        Ok(powers)
    }
}
impl From<StartingPowers> for Vec<&'static str> {
    fn from(powers: StartingPowers) -> Self {
        powers.ids().collect()
    }
}

#[derive(Clone, Copy, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PowerOptions {
    pub augmentation_kit: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub surgery_kit: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub mutation_kit: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub smart_purifier: bool,
    #[serde(skip_serializing_if = "StartingPowers::is_empty")]
    pub(crate) active_mutations: StartingPowers,
    pub magical_nights: bool,
    /// Enabled automatically when a web/mod campaign loads spell mods without `--magical-nights`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub mod_magic: bool,
    /// Saves from the introductory spell implementation omit this field.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub spell_progression: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub arcana: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub implants: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub spell_effects: bool,
}

impl PowerOptions {
    /// Enable expanded spells and teachers when a browser/lobby world selects `MagicalNights`.
    pub(crate) fn prepare_mod_magic(
        catalog: &mut Catalog,
        plan: Option<&crt_core::mods::ModPlan>,
    ) -> Result<()> {
        if !catalog.spell_progression() {
            if let Some(root) = plan.and_then(|p| p.root("MagicalNights")) {
                catalog.enable_spell_effects(root)?;
                catalog.enable_spell_teachers(root)?;
            }
        }
        Ok(())
    }

    /// Teacher spellbooks affect the immutable import as well as play. Load
    /// the class definitions from the same pack before parsing any actors.
    pub(crate) fn load_teachers(
        self,
        catalog: &mut Catalog,
        data_dir: &Path,
        selected: Option<&Path>,
    ) -> Result<()> {
        if self.spell_effects && (!self.mod_magic || selected.is_some()) {
            let fallback;
            let root = if let Some(root) = selected {
                root
            } else {
                fallback = data_dir
                    .parent()
                    .context("missing BN data directory")?
                    .join("mods/MagicalNights");
                &fallback
            };
            catalog.enable_spell_teachers(root)?;
        }
        Ok(())
    }

    pub(crate) fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The optional pack is a sibling of data/json. Resolve it only when
    /// a new campaign requests it or the saved setup names it.
    pub(crate) fn load(
        self,
        catalog: &mut Catalog,
        data_dir: &Path,
        selected_magic: Option<&Path>,
    ) -> Result<()> {
        ensure!(
            (!self.spell_progression || self.magical_nights || self.mod_magic)
                && (!self.arcana || self.spell_progression)
                && (!self.spell_effects || self.arcana),
            "progression requires magic"
        );
        if self.implants {
            catalog.enable_implant_rules();
        }
        if self.mod_magic && !self.magical_nights {
            if let Some(root) = selected_magic.filter(|_| !catalog.spell_progression()) {
                if self.spell_effects {
                    catalog.enable_spell_effects(root)?;
                } else if self.arcana {
                    catalog.enable_arcana(root)?;
                } else if self.spell_progression {
                    catalog.enable_spell_progression(root)?;
                }
            }
            return Ok(());
        }
        if self.magical_nights {
            // The overlay already supplied the pack's spells and items.
            // Preserve replacements selected by subsequent packs.
            if let Some(root) = selected_magic {
                if self.spell_effects {
                    catalog.enable_spell_effects(root)?;
                } else if self.arcana {
                    catalog.enable_arcana(root)?;
                } else if self.spell_progression {
                    catalog.enable_spell_progression(root)?;
                }
                return Ok(());
            }
            let root = data_dir
                .parent()
                .context("missing BN data directory")?
                .join("mods/MagicalNights");
            ensure!(
                catalog.load_spells(&root.join("Spells"))? > 0,
                "missing Magical Nights spells"
            );
            if self.spell_progression {
                if self.spell_effects {
                    catalog.enable_spell_effects(&root)?;
                } else if self.arcana {
                    catalog.enable_arcana(&root)?;
                } else {
                    catalog.enable_spell_progression(&root)?;
                }
                catalog.load_spellbooks(&root.join("items/martial_manuals.json"))?;
            }
            ensure!(
                catalog.load_spellbooks(&root.join("items/spellbooks.json"))? > 0,
                "missing Magical Nights spellbooks"
            );
        }
        Ok(())
    }

    pub(super) fn kit_implants(self) -> &'static [&'static str] {
        if self.surgery_kit && self.implants {
            &[
                "bio_power_storage",
                "bio_batteries",
                "bio_ethanol",
                "bn_bio_solar",
                "bio_torsionratchet",
                "bio_climate",
                "bio_faraday",
            ]
        } else if self.surgery_kit {
            &["bio_power_storage", "bio_batteries", "bio_ethanol"]
        } else if self.augmentation_kit {
            &["bio_power_storage", "bio_batteries"]
        } else {
            &[]
        }
    }

    pub(super) fn enable(
        self,
        world: &mut World,
        character: &CharacterProfile,
        mut implants: Vec<String>,
        powers_allowed: bool,
    ) -> Result<()> {
        // A new BN import already applied its initial power, trait and
        // spell state atomically. Older CRT saves still use the old setup.
        let imported = world.mutations_enabled();
        if !imported {
            let traits: Vec<_> = character.traits.iter().map(String::as_str).collect();
            world.enable_mutations(&traits)?;
            for &id in self.kit_implants() {
                if !implants.iter().any(|b| b == id) {
                    implants.push(id.into());
                }
            }
            let modules: Vec<_> = implants.iter().map(String::as_str).collect();
            // A custom survivor can have functional CBMs without the
            // extra supplies and implants from the command-line surgery kit.
            if self.surgery_kit {
                world.enable_surgery(&modules, 0, character.stats.intelligence)?;
            } else if self.implants {
                world.enable_starting_surgery(&modules, character.stats.intelligence)?;
            } else {
                world.enable_bionics(&modules, 0)?;
            }
        }
        if !self.active_mutations.is_empty() {
            world.add_starting_powers(self.active_mutations.ids())?;
        }
        // Imported or profession traits and future doses may grant an
        // ability without an explicit starter. Retain older save rules.
        let abilities = powers_allowed
            && (self.mutation_kit
                || self.smart_purifier
                || world.mutations().any(|m| m.power.is_some()));
        if self.mutation_kit || abilities {
            world.enable_mutation_progression()?;
        }
        if abilities {
            world.enable_mutation_powers()?;
        }
        if self.smart_purifier {
            world.enable_smart_purification()?;
        }
        let data = world.map().catalog();
        let kind = |id: &str| {
            data.item_kind(id)
                .with_context(|| format!("missing starting item {id}"))
        };
        if self.smart_purifier {
            let id = world.give_starting_item(kind("purifier_smart_shot")?)?;
            ensure!(world.is_smart_shot(id), "missing smart purifier action");
        }
        if self.mutation_kit {
            world.give_starting_item(kind("syringe")?)?;
            for (name, count) in [
                ("iv_mutagen_alpha", 12),
                ("iv_mutagen_beast", 12),
                ("iv_mutagen", 1),
                ("iv_purifier", 1),
            ] {
                for _ in 0..count {
                    world.give_starting_injection(kind(name)?)?;
                }
            }
        }
        if self.augmentation_kit || self.surgery_kit {
            world.give_starting_item(kind("bio_flashlight")?)?;
            let cell = world.give_starting_item(kind("light_battery_cell")?)?;
            world.set_initial_charge(cell, 12)?;
        }
        if self.surgery_kit {
            let shelf = Direction::ALL
                .into_iter()
                .filter_map(|d| world.player().neighbor(d))
                .find(|&p| {
                    world.can_drop_at(p) && world.map().at(p).is_some_and(|c| c.terrain.cost > 0)
                })
                .context("no accessible square for Autodoc equipment")?;
            for id in ["autodoc", "autodoc_couch", "anesthetic_kit"] {
                world.place_single_by_id(shelf, id)?;
            }
            let flask = world.place_single_by_id(shelf, "flask_glass")?;
            world.place_liquid(flask, kind("chem_ethanol")?, 8)?;
            world.give_starting_item(kind("bio_power_storage_mkII")?)?;
            world.give_starting_item(kind("bio_targeting")?)?;
            if self.implants {
                for id in [
                    "bio_blade",
                    "bio_tools",
                    "bio_nanobots",
                    "bio_gas_remover",
                    "bio_syringe",
                    "pouch_autoclave",
                ] {
                    world.give_starting_item(kind(id)?)?;
                }
                world.place_single_by_id(shelf, "autoclave")?;
                let battery = world.place_single_by_id(shelf, "medium_storage_battery")?;
                world.set_initial_charge(battery, 6000)?;
                let jug = world.place_single_by_id(shelf, "jug_plastic")?;
                world.place_liquid(jug, kind("water_clean")?, 8)?;
            }
        }
        if self.magical_nights || self.mod_magic {
            ensure!(
                self.spell_progression == data.spell_progression()
                    && self.arcana == data.arcana_enabled()
                    && self.spell_effects == data.extended_spells(),
                "spell rules do not match campaign"
            );
            if imported {
                ensure!(world.magic_enabled(), "missing imported spell book");
            } else {
                let mut starters = std::collections::BTreeMap::<String, u8>::new();
                if world.in_wave(crt_core::gates::MAGIC_STARTING_SPELLS) {
                    if let Ok(chars) = data.character_catalog() {
                        if let Some(job) = chars.professions.get(&character.profession) {
                            for entry in &job.spells {
                                if let Some(spell) = world.playable_spell(&entry.id) {
                                    let level = entry.level.min(spell.level_cap);
                                    starters
                                        .entry(entry.id.clone())
                                        .and_modify(|v| *v = (*v).max(level))
                                        .or_insert(level);
                                }
                            }
                        }
                        for trait_id in &character.traits {
                            if let Some(tr) = chars.traits.get(trait_id) {
                                for (spell_id, raw_level) in &tr.spells_learned {
                                    if let Some(spell) = world.playable_spell(spell_id) {
                                        let level = (*raw_level).min(spell.level_cap);
                                        starters
                                            .entry(spell_id.clone())
                                            .and_modify(|v| *v = (*v).max(level))
                                            .or_insert(level);
                                    }
                                }
                            }
                        }
                    }
                }
                let known: Vec<(&str, u8)> = starters
                    .iter()
                    .map(|(id, &lvl)| (id.as_str(), lvl))
                    .collect();
                world.enable_magic(character.stats.intelligence, &known)?;
                if self.magical_nights {
                    world.give_starting_item(kind("wizard_beginner")?)?;
                }
            }
        }
        Ok(())
    }
}

impl Mission<'_> {
    /// Liquids need physical containers. Keep the two clearly labelled doses
    /// on the same north shelf as other supplies, including for distant starts.
    pub(super) fn stock_doses(&mut self) -> Result<()> {
        let shelf = self
            .valley
            .as_ref()
            .context("no valley")?
            .region
            .landmark(Site::Shelter)
            .and_then(|p| p.neighbor(Direction::North))
            .context("no shelter shelf")?;
        for id in ["mutagen_beast", "purifier"] {
            let liquid = self
                .world
                .map()
                .catalog()
                .item_kind(id)
                .context("missing dose")?;
            let flask = self.world.place_single_by_id(shelf, "flask_glass")?;
            self.world.place_liquid(flask, liquid, 1)?;
        }
        Ok(())
    }
}
