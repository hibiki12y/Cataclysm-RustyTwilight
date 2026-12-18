use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{AgeRange, CharacterCatalog, CharacterProfile, Profession, Scenario, Trait};
use crate::{random::Random, Catalog};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Attributes {
    pub strength: u8,
    pub dexterity: u8,
    pub intelligence: u8,
    pub perception: u8,
}

impl Default for Attributes {
    fn default() -> Self {
        Self {
            strength: 8,
            dexterity: 8,
            intelligence: 8,
            perception: 8,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct CharacterOptions {
    pub scenario: String,
    pub profession: String,
    pub female: bool,
    pub age: Option<u8>,
    pub location: Option<String>,
    pub stats: Attributes,
    pub traits: Vec<String>,
    /// Purchased levels before adding the profession's bonuses.
    pub skills: BTreeMap<String, u8>,
    pub freeform: bool,
}

impl Default for CharacterOptions {
    fn default() -> Self {
        Self {
            scenario: "evacuee".into(),
            profession: "unemployed".into(),
            female: false,
            age: None,
            location: None,
            stats: Attributes::default(),
            traits: Vec::new(),
            skills: BTreeMap::new(),
            freeform: false,
        }
    }
}

/// Maximum amounts still available for each purchase in BN's multi-pool mode.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Points {
    pub stats: i32,
    pub traits: i32,
    pub skills: i32,
}

impl CharacterOptions {
    fn points(&self, occupation: i32, good: i32, bad: i32) -> Result<Points> {
        let mut stat = 6;
        let a = self.stats;
        for value in [a.strength, a.dexterity, a.intelligence, a.perception] {
            ensure!((4..=20).contains(&value), "stat must be in 4..=20");
            stat -= i32::from(value) - 8 + i32::from(value.saturating_sub(14));
        }
        let mut skills = 2 - occupation;
        for (id, &level) in &self.skills {
            ensure!(
                (2..=10).contains(&level),
                "{id}: purchase levels 2 through 10"
            );
            // The first point buys two levels. After that BN prices the next
            // step using the level before buying it.
            skills -= 1 + (2..i32::from(level)).map(|n| (n + 1) / 2).sum::<i32>();
        }
        let traits = bad - good;
        let left = Points {
            stats: stat.min(stat + traits).min(stat + traits + skills),
            traits: stat + traits + skills.min(0),
            skills: stat + traits + skills,
        };
        if !self.freeform {
            ensure!(good <= 12 && bad <= 12, "exceeded the 12 point trait limit");
            ensure!(
                left.stats >= 0 && left.traits >= 0 && left.skills >= 0,
                "insufficient character points"
            );
        }
        Ok(left)
    }
}

impl Trait {
    fn conflicts(&self, other: &Self) -> bool {
        self.cancels.contains(&other.id)
            || self.prereqs.contains(&other.id)
            || self.changes_to.contains(&other.id)
            || !self.types.is_disjoint(&other.types)
    }
}

impl CharacterCatalog {
    pub fn permits(&self, scenario: &str, profession: &str) -> bool {
        let (Some(scene), Some(job)) = (
            self.scenarios.get(scenario),
            self.professions.get(profession),
        ) else {
            return false;
        };
        let listed = scene.professions.contains(profession);
        let ordinary = !job.flags.contains("SCEN_ONLY");
        let eligible = if scene.blacklist_professions || scene.professions.is_empty() {
            !listed && ordinary
        } else {
            listed || (ordinary && scene.add_professions)
        };
        eligible
            && job.traits.is_disjoint(&scene.forbidden_traits)
            && scene.forced_traits.is_disjoint(&job.forbidden_traits)
            && !scene.forced_traits.iter().any(|s| {
                job.traits.iter().any(|p| {
                    self.traits[s].conflicts(&self.traits[p])
                        || self.traits[p].conflicts(&self.traits[s])
                })
            })
    }

    /// As in newcharacter.cpp, walk each chain of lower or higher traits
    /// separately. A common ancestor alone does not make two traits exclusive.
    fn conflict(&self, id: &str, picked: &BTreeSet<String>) -> bool {
        let t = &self.traits[id];
        if picked
            .iter()
            .any(|p| t.conflicts(&self.traits[p]) || self.traits[p].conflicts(t))
        {
            return true;
        }
        for higher in [false, true] {
            let mut seen = BTreeSet::new();
            let mut stack = vec![t];
            while let Some(current) = stack.pop() {
                let links = if higher {
                    &current.changes_to
                } else {
                    &current.prereqs
                };
                for link in links {
                    if picked.contains(link) {
                        return true;
                    }
                    if seen.insert(link) {
                        if let Some(other) = self.traits.get(link) {
                            stack.push(other);
                        }
                    }
                }
            }
        }
        false
    }

    fn select_traits(
        &self,
        scene: &Scenario,
        job: &Profession,
        options: &CharacterOptions,
        rng: &mut Random,
    ) -> Result<(BTreeSet<String>, Points)> {
        let mut picked = scene
            .forced_traits
            .union(&job.traits)
            .cloned()
            .collect::<BTreeSet<_>>();
        let (mut good, mut bad) = (0, 0);
        for id in &options.traits {
            let t = self
                .traits
                .get(id)
                .with_context(|| format!("unknown trait {id}"))?;
            ensure!(!picked.contains(id), "duplicate or locked trait {id}");
            ensure!(
                t.starting_trait || scene.traits.contains(id) || job.allowed_traits.contains(id),
                "trait {id} is unavailable at creation"
            );
            ensure!(
                !scene.forbidden_traits.contains(id) && !job.forbidden_traits.contains(id),
                "forbidden trait {id}"
            );
            let exclusive = if options.female {
                "MALE_EXCLUSIVE"
            } else {
                "FEMALE_EXCLUSIVE"
            };
            ensure!(
                !t.flags.contains(exclusive) && !self.conflict(id, &picked),
                "conflicting trait {id}"
            );
            good += i32::from(t.points).max(0);
            bad -= i32::from(t.points).min(0);
            picked.insert(id.clone());
        }
        let points = options.points(i32::from(scene.points) + i32::from(job.points), good, bad)?;
        for kind in &self.mandatory {
            if picked.iter().any(|id| self.traits[id].types.contains(kind)) {
                continue;
            }
            let candidates = self
                .traits
                .values()
                .filter(|t| {
                    t.starting_trait
                        && t.points == 0
                        && t.types.contains(kind)
                        && !scene.forbidden_traits.contains(&t.id)
                        && !job.forbidden_traits.contains(&t.id)
                        && !self.conflict(&t.id, &picked)
                })
                .collect::<Vec<_>>();
            ensure!(!candidates.is_empty(), "no available {kind} trait");
            let hair = if options.female {
                "hair_long"
            } else {
                "hair_medium"
            };
            let choice = candidates
                .iter()
                .find(|t| kind == "hair_style" && t.id == hair)
                .copied()
                .unwrap_or_else(|| candidates[rng.below(candidates.len() as u64) as usize]);
            picked.insert(choice.id.clone());
        }
        Ok((picked, points))
    }

    pub fn create(
        &self,
        data: &Catalog,
        options: &CharacterOptions,
        seed: u64,
    ) -> Result<CharacterProfile> {
        let scene = self
            .scenarios
            .get(&options.scenario)
            .with_context(|| format!("unknown scenario {}", options.scenario))?;
        let job = self
            .professions
            .get(&options.profession)
            .with_context(|| format!("unknown profession {}", options.profession))?;
        ensure!(
            self.permits(&scene.id, &job.id),
            "{} does not permit {}",
            scene.id,
            job.id
        );
        let mut rng = Random(seed);
        let (traits, points) = self.select_traits(scene, job, options, &mut rng)?;
        let bounds = job.age.unwrap_or(AgeRange { min: 16, max: 55 });
        let age = options.age.unwrap_or_else(|| {
            bounds.min + rng.below(u64::from(bounds.max - bounds.min) + 1) as u8
        });
        ensure!(
            (bounds.min..=bounds.max).contains(&age),
            "age outside profession range {}..={}",
            bounds.min,
            bounds.max
        );
        let location = options.location.as_ref().unwrap_or(&scene.allowed_locs[0]);
        ensure!(
            scene.allowed_locs.contains(location)
                || (options.freeform && self.locations.contains_key(location)),
            "invalid starting location {location}"
        );
        let mut skills = job.skills.clone();
        for (id, &level) in &options.skills {
            let skill = self
                .skills
                .get(id)
                .with_context(|| format!("unknown skill {id}"))?;
            ensure!(
                !skill.tags.contains("contextual_skill"),
                "cannot purchase contextual skill {id}"
            );
            let add = skills.entry(id.clone()).or_default();
            *add = add.checked_add(level).context("skill level overflow")?;
        }
        let items = self.starting_items(data, job, options.female, &traits, &mut rng)?;
        let known_books = items
            .iter()
            .filter(|item| {
                data.item_definition(&item.id)
                    .is_some_and(|d| d.kind == "BOOK")
            })
            .map(|item| item.id.clone())
            .collect();
        let start_day = [
            ("SPR_START", 0),
            ("SUM_START", 30),
            ("AUT_START", 60),
            ("WIN_START", 90),
            ("SUM_ADV_START", 150),
        ]
        .into_iter()
        .find(|(flag, _)| scene.flags.contains(*flag))
        .map_or(15, |(_, day)| day);
        Ok(CharacterProfile {
            scenario: scene.id.clone(),
            profession: job.id.clone(),
            title: if options.female {
                job.female_name.clone()
            } else {
                job.name.clone()
            },
            female: options.female,
            age,
            cash: job
                .starting_cash
                .unwrap_or_else(|| rng.below(400_001) as i32 - 200_000),
            start_day,
            location: location.clone(),
            stats: options.stats,
            traits,
            skills,
            items,
            known_books,
            points,
        })
    }
}
