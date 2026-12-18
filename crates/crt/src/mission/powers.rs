//! Optional starting supplies are part of the original campaign. Ordinary
//! professions keep their supported implants even without the extra kit.

use anyhow::{ensure, Context, Result};
use crt_core::{character::CharacterProfile, overmap::Site, Catalog, Direction, World};
use serde::{Deserialize, Serialize};
use std::path::Path;

use super::Mission;

#[derive(Clone, Copy, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PowerOptions {
    pub augmentation_kit: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub surgery_kit: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub mutation_kit: bool,
    pub magical_nights: bool,
    /// Saves from the introductory spell implementation omit this field.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub spell_progression: bool,
}

impl PowerOptions {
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
            !self.spell_progression || self.magical_nights,
            "progression requires magic"
        );
        if self.magical_nights {
            // The overlay already supplied the pack's spells and items.
            // Preserve replacements selected by subsequent packs.
            if let Some(root) = selected_magic {
                if self.spell_progression {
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
                catalog.enable_spell_progression(&root)?;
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
        if self.surgery_kit {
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
            if self.surgery_kit {
                world.enable_surgery(&modules, 0, character.stats.intelligence)?;
            } else {
                world.enable_bionics(&modules, 0)?;
            }
        }
        if self.mutation_kit {
            world.enable_mutation_progression()?;
        }
        let data = world.map().catalog();
        let kind = |id: &str| {
            data.item_kind(id)
                .with_context(|| format!("missing starting item {id}"))
        };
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
        }
        if self.magical_nights {
            ensure!(
                self.spell_progression == data.spell_progression(),
                "spell rules do not match campaign"
            );
            if imported {
                ensure!(world.magic_enabled(), "missing imported spell book");
            } else {
                world.enable_magic(character.stats.intelligence, &[])?;
                world.give_starting_item(kind("wizard_beginner")?)?;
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
