//! Keep campaign creation and standalone profile inspection on the same
//! resolver. Only explicit options replace the valley's traditional outfit.
use std::{collections::BTreeSet, ffi::OsString, path::Path};

use anyhow::{bail, ensure, Context, Result};
use crt_core::character::{CharacterCatalog, CharacterOptions};
use crt_core::Catalog;

use crate::{print_ids, SurvivorOptions};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Query {
    Profile,
    Professions,
    Scenarios,
    Locations,
    Traits,
    Skills,
}

#[derive(Default)]
pub struct Creation {
    options: CharacterOptions,
    flags: BTreeSet<String>,
}

impl Creation {
    pub fn is_empty(&self) -> bool {
        self.flags.is_empty()
    }

    pub fn has_scenario(&self) -> bool {
        self.flags.contains("--scenario")
    }

    pub fn parse(&mut self, flag: &str, value: Option<OsString>) -> Result<()> {
        let new = self.flags.insert(flag.to_owned());
        ensure!(
            new || matches!(flag, "--skill" | "--trait"),
            "{flag} can only be used once"
        );
        match flag {
            "--female" => {
                self.options.female = true;
                return Ok(());
            }
            "--freeform" => {
                self.options.freeform = true;
                return Ok(());
            }
            _ => {}
        }
        let arg = value
            .and_then(|s| s.into_string().ok())
            .filter(|s| !s.is_empty() && !s.starts_with("--"))
            .with_context(|| format!("{flag} requires a value"))?;
        let number = || {
            arg.parse::<u8>()
                .with_context(|| format!("{flag} requires an unsigned integer"))
        };
        match flag {
            "--scenario" => self.options.scenario = arg,
            "--profession" => self.options.profession = arg,
            "--age" => self.options.age = Some(number()?),
            "--start-location" => self.options.location = Some(arg),
            "--intelligence" => self.options.stats.intelligence = number()?,
            "--perception" => self.options.stats.perception = number()?,
            "--trait" => {
                ensure!(!self.options.traits.contains(&arg), "duplicate trait {arg}");
                self.options.traits.push(arg);
            }
            "--skill" => {
                let (id, level) = arg.split_once(':').context("--skill requires ID:LEVEL")?;
                let level = level.parse::<u8>().context("--skill requires ID:LEVEL")?;
                ensure!(
                    !id.is_empty() && self.options.skills.insert(id.to_owned(), level).is_none(),
                    "missing or repeated skill {id}"
                );
            }
            _ => bail!("unknown creation option {flag}"),
        }
        Ok(())
    }

    pub fn finish(
        mut self,
        stats: &SurvivorOptions,
        campaign: bool,
        query: Option<Query>,
    ) -> Result<Option<CharacterOptions>> {
        if let Some(q) = query {
            if q != Query::Profile {
                ensure!(
                    self.flags
                        .iter()
                        .all(|f| matches!(q, Query::Professions | Query::Locations)
                            && f == "--scenario"),
                    "only --list-professions and --list-start-locations take a --scenario filter"
                );
                return Ok((!self.flags.is_empty()).then_some(self.options));
            }
        } else if self.flags.is_empty() {
            return Ok(None);
        }
        ensure!(
            campaign || query == Some(Query::Profile),
            "character options require --campaign or --character-info"
        );
        let options = &mut self.options;
        options.stats.strength = stats.strength.unwrap_or(8);
        options.stats.dexterity = stats.dexterity.unwrap_or(8);
        if let Some(level) = stats.melee {
            ensure!(
                !options.skills.contains_key("melee"),
                "choose either --skill melee:LEVEL or --melee"
            );
            if level != 0 {
                options.skills.insert("melee".into(), level);
            }
        }
        Ok(Some(self.options))
    }
}

impl Query {
    pub fn run(
        self,
        root: &Path,
        selected: Option<&Catalog>,
        options: Option<&CharacterOptions>,
        seed: Option<u64>,
    ) -> Result<()> {
        let characters = match selected {
            Some(data) => data.character_catalog()?,
            None => CharacterCatalog::load(root)?,
        };
        ensure!(
            self == Self::Profile || seed.is_none(),
            "character lists do not use a seed"
        );
        match self {
            Self::Profile => {
                let vanilla;
                let data = match selected {
                    Some(data) => data,
                    None => {
                        vanilla = Catalog::load_for_mission(root)?;
                        &vanilla
                    }
                };
                let profile = characters.create(
                    data,
                    options.context("missing character settings")?,
                    seed.unwrap_or(42),
                )?;
                println!("{}", serde_json::to_string(&profile)?);
            }
            Self::Locations => {
                if let Some(filter) = options {
                    let scene = characters
                        .scenarios
                        .get(&filter.scenario)
                        .with_context(|| format!("unknown scenario {}", filter.scenario))?;
                    print_ids(scene.allowed_locs.iter().map(String::as_str))?;
                } else {
                    print_ids(characters.start_locations())?;
                }
            }
            Self::Professions => {
                if let Some(filter) = options {
                    ensure!(
                        characters.scenarios.contains_key(&filter.scenario),
                        "unknown scenario {}",
                        filter.scenario
                    );
                }
                print_ids(
                    characters
                        .professions
                        .keys()
                        .filter(|id| {
                            options.map_or(true, |filter| characters.permits(&filter.scenario, id))
                        })
                        .map(String::as_str),
                )?;
            }
            Self::Traits => print_ids(
                characters
                    .traits
                    .values()
                    .filter(|t| t.starting_trait)
                    .map(|t| t.id.as_str()),
            )?,
            Self::Skills => print_ids(characters.skills.keys().map(String::as_str))?,
            Self::Scenarios => print_ids(characters.scenarios.keys().map(String::as_str))?,
        }
        Ok(())
    }
}
