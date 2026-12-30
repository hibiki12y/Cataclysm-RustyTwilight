use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{
    training::MAX_LEVEL, AgeRange, CharacterCatalog, CharacterProfile, Profession, Scenario, Trait,
};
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
    /// The survivor's personal name, independent of account and profession.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Project the BN shelter just like the other scenario locations. Older
    /// saves start at the original homestead and must keep that layout.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub map_start: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub single_pool: bool,
    pub scenario: String,
    pub profession: String,
    pub female: bool,
    pub age: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height_cm: Option<u8>,
    /// Extra CBMs purchased with trait points. The profession's own devices are free.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bionics: Vec<String>,
    pub location: Option<String>,
    pub stats: Attributes,
    pub traits: Vec<String>,
    /// One requested starting martial art per trait that grants training.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub styles: BTreeMap<String, String>,
    /// Purchased levels before adding the profession's bonuses.
    pub skills: BTreeMap<String, u8>,
    pub freeform: bool,
}

impl Default for CharacterOptions {
    fn default() -> Self {
        Self {
            name: None,
            map_start: false,
            single_pool: false,
            scenario: "evacuee".into(),
            profession: "unemployed".into(),
            female: false,
            age: None,
            height_cm: None,
            bionics: Vec::new(),
            location: None,
            stats: Attributes::default(),
            traits: Vec::new(),
            styles: BTreeMap::new(),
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

/// Starting budgets and choices offered by the active BN world.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct CreationRules {
    pub initial: Points,
    pub trait_limit: i32,
    pub single_pool: bool,
    pub freeform: bool,
    pub enforce_profession_age: bool,
}

impl Default for CreationRules {
    fn default() -> Self {
        Self {
            initial: Points {
                stats: 6,
                traits: 0,
                skills: 2,
            },
            trait_limit: 12,
            single_pool: true,
            freeform: true,
            enforce_profession_age: true,
        }
    }
}

impl CreationRules {
    /// BN resets an out-of-range integer option to its own default.
    pub fn from_catalog(data: &Catalog) -> Self {
        let defaults = Self::default();
        let options = data.options();
        let points = |name: &str, default| {
            options
                .int(name)
                .filter(|n| (0..=1000).contains(n))
                .map_or(default, |n| n as i32)
        };
        let pools = options.text("CHARACTER_POINT_POOLS");
        Self {
            initial: Points {
                stats: points("INITIAL_STAT_POINTS", defaults.initial.stats),
                traits: points("INITIAL_TRAIT_POINTS", defaults.initial.traits),
                skills: points("INITIAL_SKILL_POINTS", defaults.initial.skills),
            },
            trait_limit: points("MAX_TRAIT_POINTS", defaults.trait_limit),
            single_pool: pools != Some("multi_pool"),
            freeform: !matches!(pools, Some("multi_pool" | "no_freeform")),
            enforce_profession_age: options
                .bool("ENFORCE_PROFESSION_AGE_RANGE")
                .unwrap_or(defaults.enforce_profession_age),
        }
    }
}

impl CharacterOptions {
    fn points(&self, initial: Points, occupation: i32, good: i32, bad: i32) -> Result<Points> {
        let mut stat = initial.stats;
        let a = self.stats;
        for value in [a.strength, a.dexterity, a.intelligence, a.perception] {
            ensure!((4..=20).contains(&value), "stat must be in 4..=20");
            stat -= i32::from(value) - 8 + i32::from(value.saturating_sub(14));
        }
        let mut skills = initial.skills - occupation;
        for (id, &level) in &self.skills {
            ensure!(
                (2..=MAX_LEVEL).contains(&level),
                "{id}: purchase levels 2 through 10"
            );
            // The first point buys two levels. After that BN prices the next
            // step using the level before buying it.
            skills -= 1 + (2..i32::from(level)).map(|n| (n + 1) / 2).sum::<i32>();
        }
        let traits = initial.traits + bad - good;
        let left = Points {
            stats: stat.min(stat + traits).min(stat + traits + skills),
            traits: stat + traits + skills.min(0),
            skills: stat + traits + skills,
        };
        if self.single_pool || (self.map_start && self.freeform) {
            return Ok(Points {
                stats: left.skills,
                traits: left.skills,
                skills: left.skills,
            });
        }
        Ok(left)
    }
}

/// Previewing an expensive profession is allowed before the player balances
/// the build. The same checks run again when committing a new character.
pub struct CharacterPreview {
    pub profile: CharacterProfile,
    /// Installed modules including free profession and scenario hardware.
    pub implants: Vec<String>,
    /// Resolved martial arts, including fixed grants and unrequested defaults.
    pub styles: BTreeMap<String, String>,
    /// Legal alternatives in BN declaration order, keyed by granting trait.
    pub style_choices: BTreeMap<String, Vec<String>>,
    /// Positive points used against the limit, including free locked traits.
    pub advantages: i32,
    /// Negative points used against the limit, expressed as a positive number.
    pub disadvantages: i32,
    /// Maximum positive and negative points in the selected world.
    pub trait_limit: i32,
}

impl CharacterPreview {
    pub fn check_budget(&self, freeform: bool) -> Result<()> {
        if !freeform {
            ensure!(
                self.advantages <= self.trait_limit && self.disadvantages <= self.trait_limit,
                "exceeded the {} point trait limit",
                self.trait_limit
            );
            let left = self.profile.points;
            ensure!(
                left.stats >= 0 && left.traits >= 0 && left.skills >= 0,
                "insufficient character points"
            );
        }
        Ok(())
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

impl Profession {
    /// Scenario starts show the same levels as in-game training, even if a
    /// mod grants more than the training limit.
    pub fn starting_skills(&self) -> BTreeMap<String, u8> {
        self.skills
            .iter()
            .map(|(id, &level)| (id.clone(), level.min(MAX_LEVEL)))
            .collect()
    }
}

impl Scenario {
    /// Resolve a requested random starting location once, independently of
    /// the draws for age and equipment. A preview and launch share the seed.
    pub fn random_start_location(&self, seed: u64) -> Option<&str> {
        let slots = self.weighted_start_locations();
        if slots.is_empty() {
            return None;
        }
        let mut rng = Random(seed ^ u64::from_le_bytes(*b"location"));
        Some(&slots[rng.below(slots.len() as u64) as usize])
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

    /// Retain only compatible purchases when changing profession, scenario or sex.
    /// Submitting a new game always uses the strict resolver, never this helper.
    pub fn retain_compatible_traits(&self, data: &Catalog, options: &mut CharacterOptions) {
        let (Some(scene), Some(job)) = (
            self.scenarios.get(&options.scenario),
            self.professions.get(&options.profession),
        ) else {
            return;
        };
        let mut picked = scene.forced_traits.union(&job.traits).cloned().collect();
        let blocked = self.blocked_traits(data, options, false);
        options.traits.retain(|id| {
            !blocked.contains(id.as_str())
                && self
                    .traits
                    .get(id)
                    .is_some_and(|t| self.can_pick(t, scene, job, options.female, &picked))
                && picked.insert(id.clone())
        });
        options.retain_compatible_styles(data, &picked);
    }

    /// Traits offered by a scenario and profession, before picking the
    /// mandatory cosmetic defaults. A chosen trait can always be removed.
    pub fn available_traits(&self, data: &Catalog, options: &CharacterOptions) -> Vec<&str> {
        let (Some(scene), Some(job)) = (
            self.scenarios.get(&options.scenario),
            self.professions.get(&options.profession),
        ) else {
            return Vec::new();
        };
        let picked = scene
            .forced_traits
            .iter()
            .chain(&job.traits)
            .chain(&options.traits)
            .filter(|id| self.traits.contains_key(*id))
            .cloned()
            .collect();
        let blocked = self.blocked_traits(data, options, true);
        self.traits
            .values()
            .filter(|t| {
                !blocked.contains(t.id.as_str())
                    && self.can_pick(t, scene, job, options.female, &picked)
            })
            .map(|t| t.id.as_str())
            .collect()
    }

    fn can_pick(
        &self,
        t: &Trait,
        scene: &Scenario,
        job: &Profession,
        female: bool,
        picked: &BTreeSet<String>,
    ) -> bool {
        !picked.contains(&t.id)
            && (t.starting_trait
                || scene.traits.contains(&t.id)
                || job.allowed_traits.contains(&t.id))
            && !scene.forbidden_traits.contains(&t.id)
            && !job.forbidden_traits.contains(&t.id)
            && !t.flags.contains(if female {
                "MALE_EXCLUSIVE"
            } else {
                "FEMALE_EXCLUSIVE"
            })
            && !self.conflict(&t.id, picked)
    }

    fn select_traits(
        &self,
        scene: &Scenario,
        job: &Profession,
        options: &CharacterOptions,
        rng: &mut Random,
    ) -> Result<(BTreeSet<String>, i32, i32)> {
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
            ensure!(
                self.can_pick(t, scene, job, options.female, &picked),
                "conflicting or unavailable trait {id}"
            );
            good += i32::from(t.points).max(0);
            bad -= i32::from(t.points).min(0);
            picked.insert(id.clone());
        }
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
        Ok((picked, good, bad))
    }

    pub fn create(
        &self,
        data: &Catalog,
        options: &CharacterOptions,
        seed: u64,
    ) -> Result<CharacterProfile> {
        let preview = self.preview(data, options, seed)?;
        preview.check_budget(options.freeform)?;
        Ok(preview.profile)
    }

    /// Resolve the actual seeded gear, skills and mandatory traits even when
    /// the point allocation is not yet affordable.
    pub fn preview(
        &self,
        data: &Catalog,
        options: &CharacterOptions,
        seed: u64,
    ) -> Result<CharacterPreview> {
        let mut preview = self.preview_unpacked(data, options, seed)?;
        if options.map_start {
            let job = &self.professions[&options.profession];
            let profile = &mut preview.profile;
            profile.items = self.packed_items(data, job, options, &profile.traits, seed)?;
            profile.known_books = books(data, &profile.items);
        }
        Ok(preview)
    }

    /// Earlier starts laid most contents beside their holder and gave a drink
    /// the default charges of its type. Rebuild their original profile before
    /// checking the saved rules or replaying.
    pub fn preview_unpacked(
        &self,
        data: &Catalog,
        options: &CharacterOptions,
        seed: u64,
    ) -> Result<CharacterPreview> {
        ensure!(
            !(options.freeform && options.single_pool),
            "choose one point pool"
        );
        if let Some(name) = &options.name {
            ensure!(
                !name.trim().is_empty()
                    && name == name.trim()
                    && name.chars().count() <= 32
                    && !name.chars().any(char::is_control),
                "invalid survivor name"
            );
        }
        let scene = self
            .scenarios
            .get(&options.scenario)
            .with_context(|| format!("unknown scenario {}", options.scenario))?;
        let rules = if options.map_start {
            ensure!(scene.selectable(data), "unavailable scenario {}", scene.id);
            CreationRules::from_catalog(data)
        } else {
            CreationRules::default()
        };
        ensure!(
            !options.single_pool || rules.single_pool,
            "single pool is disabled"
        );
        ensure!(!options.freeform || rules.freeform, "freeform is disabled");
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
        if let Some(height) = options.height_cm {
            ensure!((145..=200).contains(&height), "height outside 145..=200 cm");
        }
        let (traits, mut advantages, mut disadvantages) =
            self.select_traits(scene, job, options, &mut rng)?;
        let styles = options.resolve_styles(data, &traits)?;
        let implants = if options.map_start {
            self.resolve_implants(data, options)?
        } else {
            ensure!(
                options.bionics.is_empty(),
                "bionics require a scenario start"
            );
            Vec::new()
        };
        for id in &options.bionics {
            let points = i32::from(data.bionic(id).context("unknown implant")?.points);
            advantages += points.max(0);
            disadvantages -= points.min(0);
        }
        let points = options.points(
            rules.initial,
            i32::from(scene.points) + i32::from(job.points),
            advantages,
            disadvantages,
        )?;
        if options.map_start {
            // BN charges nothing for locked traits, but they occupy space on
            // the traits and bionics tabs. A grant alone can fill its entire
            // limit without invalidating the profession. Profession CBMs
            // are installed after character creation and use neither limit.
            let mut good = 0;
            let mut bad = 0;
            for id in scene.forced_traits.union(&job.traits) {
                let cost = i32::from(self.traits[id].points);
                good += cost.max(0);
                bad -= cost.min(0);
            }
            advantages += good.min(rules.trait_limit);
            disadvantages += bad.min(rules.trait_limit);
        }
        let bounds = job
            .age
            .filter(|_| rules.enforce_profession_age)
            .unwrap_or(AgeRange { min: 16, max: 55 });
        let age = options.age.unwrap_or_else(|| {
            bounds.min + rng.below(u64::from(bounds.max - bounds.min) + 1) as u8
        });
        ensure!(
            (bounds.min..=bounds.max).contains(&age),
            "age outside profession range {}..={}",
            bounds.min,
            bounds.max
        );
        // Rebuilding an older character with no explicit selection still
        // uses its original first location. New web rolls store a concrete ID.
        let location = options.location.as_ref().unwrap_or(&scene.allowed_locs[0]);
        ensure!(
            scene.allowed_locs.contains(location)
                || (options.map_start && scene.weighted_start_locations().contains(location))
                || (options.freeform && self.locations.contains_key(location)),
            "invalid starting location {location}"
        );
        let mut skills = if options.map_start {
            job.starting_skills()
        } else {
            job.skills.clone()
        };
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
            if options.map_start {
                // The first purchase buys two ranks as a unit. A rank-nine
                // professional can still spend one point to reach the cap.
                let room = MAX_LEVEL - *add;
                ensure!(
                    room > 0 && level <= room.max(2),
                    "{id}: skill already at maximum"
                );
                *add += level.min(room);
            } else {
                *add = add.checked_add(level).context("skill level overflow")?;
            }
        }
        let items = self.starting_items(data, job, options, &traits, &mut rng)?;
        let known_books = books(data, &items);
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
        let profile = CharacterProfile {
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
        };
        Ok(CharacterPreview {
            profile,
            implants,
            styles: styles.selected,
            style_choices: styles.choices,
            advantages,
            disadvantages,
            trait_limit: rules.trait_limit,
        })
    }
}

/// The survivor has read the books that lie open in the outfit.
fn books(data: &Catalog, items: &[super::StartingItem]) -> BTreeSet<String> {
    items
        .iter()
        .filter(|item| {
            data.item_definition(&item.id)
                .is_some_and(|d| d.kind == "BOOK")
        })
        .map(|item| item.id.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::checkout::implants;

    /// What: a drink without an amount fills its default or named vessel, and
    /// an amount is kept. Why: only default bottles of clean water were full,
    /// and a canteen held one sip. How: compare the amounts of one outfit with
    /// those of the older rule, which an older save still uses.
    #[test]
    fn drinks_without_an_amount_fill_their_vessels() -> Result<()> {
        let data = implants();
        let mut catalog = data.character_catalog()?;
        let job = catalog.professions.get_mut("medic").unwrap();
        job.items.clear();
        job.items.insert(
            "both".into(),
            serde_json::json!({"entries": [
                {"item":"water_clean", "count":2},
                {"item":"water_clean", "charges":1},
                {"item":"water_clean", "container-item":"canteen"},
                {"item":"lighter", "charges":25},
                {"item":"sports_drink"}
            ]}),
        );
        let options = CharacterOptions {
            profession: "medic".into(),
            map_start: true,
            ..Default::default()
        };
        let amounts = |items: &[super::super::StartingItem]| -> Vec<_> {
            items.iter().map(|item| item.charges).collect()
        };
        let items = catalog.preview(data, &options, 42)?.profile.items;
        assert_eq!(items[0].count, 2);
        assert_eq!(items[2].container.as_deref(), Some("canteen"));
        assert_eq!(
            amounts(&items),
            [Some(2), Some(1), Some(6), Some(25), Some(2)]
        );
        let old = catalog.preview_unpacked(data, &options, 42)?;
        assert_eq!(
            amounts(&old.profile.items),
            [None, Some(1), None, Some(25), None]
        );
        Ok(())
    }

    /// Frail fills ten of the patient's twelve negative points without
    /// financing other purchases. Two one-point traits fit, a faulty CBM
    /// goes over, and freeform can still take all three.
    #[test]
    fn scenario_traits_share_the_limit_without_changing_the_budget() -> Result<()> {
        let data = implants();
        let catalog = data.character_catalog()?;
        let mut options = CharacterOptions {
            map_start: true,
            scenario: "patient".into(),
            ..Default::default()
        };
        let base = catalog.preview(data, &options, 42)?;
        assert_eq!((base.advantages, base.disadvantages), (0, 10));
        assert_eq!(base.profile.points.skills, 16);
        options.traits = vec!["MYOPIC".into(), "BADHEARING".into()];
        let full = catalog.preview(data, &options, 42)?;
        assert_eq!(full.disadvantages, 12);
        assert_eq!(full.profile.points.skills, 18);
        full.check_budget(false)?;
        options.bionics.push("bio_ankles".into());
        for single_pool in [false, true] {
            options.single_pool = single_pool;
            let over = catalog.preview(data, &options, 42)?;
            assert_eq!(over.disadvantages, 13);
            assert_eq!(over.profile.points.skills, 19);
            assert!(catalog.create(data, &options, 42).is_err());
        }
        options.single_pool = false;
        options.freeform = true;
        catalog.create(data, &options, 42)?;
        options.bionics.clear();
        options.traits.push("ILLITERATE".into());
        options.freeform = false;
        assert!(catalog.create(data, &options, 42).is_err());
        options.map_start = false;
        assert_eq!(catalog.create(data, &options, 42)?.points.skills, 24);
        Ok(())
    }

    /// Davy Jones starts with more disadvantages than a player can buy.
    /// He can start and add advantages, but cannot take another drawback.
    /// Check that a different job's built-in CBMs consume no trait points.
    #[test]
    fn profession_grants_can_fill_but_never_exceed_a_limit() -> Result<()> {
        let data = implants();
        let catalog = data.character_catalog()?;
        let mut options = CharacterOptions {
            map_start: true,
            scenario: "lakesurface".into(),
            profession: "davy_jones".into(),
            ..Default::default()
        };
        let base = catalog.preview(data, &options, 42)?;
        assert_eq!((base.advantages, base.disadvantages), (7, 12));
        assert_eq!(base.profile.points.skills, 5);
        base.check_budget(false)?;
        options.traits.push("SPIRITUAL".into());
        let bought = catalog.preview(data, &options, 42)?;
        assert_eq!((bought.advantages, bought.disadvantages), (8, 12));
        assert_eq!(bought.profile.points.skills, 4);
        bought.check_budget(false)?;
        options.traits.push("QUICK".into());
        let full = catalog.preview(data, &options, 42)?;
        assert_eq!(full.advantages, 12);
        full.check_budget(false)?;
        options.stats.strength -= 1;
        options.traits.push("STRONGSTOMACH".into());
        let over = catalog.preview(data, &options, 42)?;
        assert_eq!(over.advantages, 13);
        assert_eq!(over.profile.points.skills, 0);
        assert!(over.check_budget(false).is_err());
        options.traits.pop();
        options.traits.push("BADHEARING".into());
        assert_eq!(catalog.preview(data, &options, 42)?.disadvantages, 13);
        assert!(catalog.create(data, &options, 42).is_err());
        let firefighter = CharacterOptions {
            map_start: true,
            profession: "bionic_firefighter".into(),
            ..Default::default()
        };
        let fire = catalog.preview(data, &firefighter, 42)?;
        assert!(!fire.implants.is_empty());
        assert_eq!((fire.advantages, fire.disadvantages), (0, 0));
        assert_eq!(fire.profile.points.skills, 3);
        Ok(())
    }

    fn world_rules(pool: &str) -> Result<Catalog> {
        Catalog::from_json(
            &serde_json::json!([
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2},
                {"type":"EXTERNAL_OPTION","name":"INITIAL_STAT_POINTS","stype":"int","value":1},
                {"type":"EXTERNAL_OPTION","name":"INITIAL_TRAIT_POINTS","stype":"int","value":3},
                {"type":"EXTERNAL_OPTION","name":"INITIAL_SKILL_POINTS","stype":"int","value":5},
                {"type":"EXTERNAL_OPTION","name":"MAX_TRAIT_POINTS","stype":"int","value":2},
                {"type":"EXTERNAL_OPTION","name":"CHARACTER_POINT_POOLS","stype":"string","value":pool},
                {"type":"EXTERNAL_OPTION","name":"ENFORCE_PROFESSION_AGE_RANGE","stype":"bool","value":false},
                {"type":"EXTERNAL_OPTION","name":"CITY_SIZE","stype":"int","value":0}
            ])
            .to_string(),
        )
    }

    fn characters() -> Result<CharacterCatalog> {
        CharacterCatalog::from_json(
            r#"[
                {"type":"scenario","id":"evacuee","name":"Start","points":0,"allowed_locs":["home"],"forced_traits":["scar"]},
                {"type":"scenario","id":"city","name":"City","points":0,"allowed_locs":["home"],"flags":["CITY_START"]},
                {"type":"profession","id":"unemployed","name":"Worker","points":1,"age":42},
                {"type":"mutation","id":"scar","name":"Scar","points":-3},
                {"type":"mutation","id":"perk","name":"Perk","points":2,"starting_trait":true},
                {"type":"mutation","id":"extra","name":"Extra","points":1,"starting_trait":true}
            ]"#,
        )
    }

    /// Deleting one of two inherited slots leaves the other selectable.
    /// Preview and launch agree, while an older implicit start keeps its ID.
    #[test]
    fn weighted_location_and_legacy_default() -> Result<()> {
        let data = world_rules("any")?;
        let catalog = CharacterCatalog::from_json(
            r#"[
                {"type":"scenario","id":"home","name":"Home","points":0,"allowed_locs":["a","b","a"]},
                {"type":"scenario","id":"evacuee","copy-from":"home","delete":{"allowed_locs":"a"},"extend":{"allowed_locs":["c","c"]}},
                {"type":"profession","id":"unemployed","name":"Worker","points":0}
            ]"#,
        )?;
        let scenario = &catalog.scenarios["evacuee"];
        assert_eq!(scenario.allowed_locs, ["b", "c"]);
        assert_eq!(scenario.weighted_start_locations(), ["b", "a", "c", "c"]);
        let mut options = CharacterOptions {
            map_start: true,
            ..Default::default()
        };
        assert_eq!(catalog.create(&data, &options, 42)?.location, "b");
        let seed = (0..64)
            .find(|&seed| scenario.random_start_location(seed) == Some("a"))
            .expect("a remaining inherited slot");
        options.location = scenario.random_start_location(seed).map(str::to_owned);
        let preview = catalog.preview(&data, &options, seed)?;
        assert_eq!(preview.profile.location, "a");
        assert_eq!(catalog.create(&data, &options, seed)?, preview.profile);
        options.location = Some("missing".to_owned());
        assert!(catalog.create(&data, &options, seed).is_err());
        Ok(())
    }

    /// A world can fund traits and skills without increasing the stats budget.
    /// Check both previews and launches at the new cap and one point above it.
    #[test]
    fn world_budgets_keep_grants_free_and_enforce_their_own_trait_limit() -> Result<()> {
        let data = world_rules("no_freeform")?;
        let catalog = characters()?;
        let mut options = CharacterOptions {
            map_start: true,
            traits: vec!["perk".into()],
            ..Default::default()
        };
        let preview = catalog.preview(&data, &options, 42)?;
        assert_eq!((preview.advantages, preview.disadvantages), (2, 2));
        assert_eq!(
            preview.profile.points,
            Points {
                stats: 1,
                traits: 2,
                skills: 6
            }
        );
        assert_eq!(catalog.create(&data, &options, 42)?, preview.profile);
        options.stats.strength = 10;
        assert_eq!(
            catalog.preview(&data, &options, 42)?.profile.points.stats,
            -1
        );
        assert!(catalog.create(&data, &options, 42).is_err());
        options.single_pool = true;
        assert_eq!(
            catalog.create(&data, &options, 42)?.points,
            Points {
                stats: 4,
                traits: 4,
                skills: 4
            }
        );
        options.traits.push("extra".into());
        let over = catalog.preview(&data, &options, 42)?;
        assert_eq!((over.advantages, over.profile.points.skills), (3, 3));
        assert!(over.check_budget(false).is_err());
        assert!(catalog.create(&data, &options, 42).is_err());
        options.single_pool = false;
        options.freeform = true;
        assert!(catalog.preview(&data, &options, 42).is_err());
        assert!(catalog.create(&data, &options, 42).is_err());
        catalog.create(&world_rules("any")?, &options, 42)?;
        Ok(())
    }

    /// Turning off cities and job age limits changes scenario starts only.
    /// A legacy character still uses its fixed age, original points and modes.
    #[test]
    fn world_restrictions_apply_to_scenario_starts_only() -> Result<()> {
        let data = world_rules("multi_pool")?;
        let catalog = characters()?;
        let mut options = CharacterOptions {
            map_start: true,
            ..Default::default()
        };
        for age in [16, 55] {
            options.age = Some(age);
            assert_eq!(catalog.create(&data, &options, 42)?.age, age);
        }
        for age in [15, 56] {
            options.age = Some(age);
            assert!(catalog.preview(&data, &options, 42).is_err());
        }
        options.age = None;
        for (single_pool, freeform) in [(true, false), (false, true)] {
            options.single_pool = single_pool;
            options.freeform = freeform;
            assert!(catalog.preview(&data, &options, 42).is_err());
            assert!(catalog.create(&data, &options, 42).is_err());
        }
        options.freeform = false;
        options.scenario = "city".into();
        assert!(catalog.preview(&data, &options, 42).is_err());
        assert!(catalog.create(&data, &options, 42).is_err());
        options.map_start = false;
        options.single_pool = true;
        let legacy = catalog.create(&data, &options, 42)?;
        assert_eq!((legacy.age, legacy.points.skills), (42, 7));
        options.age = Some(16);
        assert!(catalog.create(&data, &options, 42).is_err());
        Ok(())
    }

    /// BN accepts both numeric endpoints and resets out-of-range values to
    /// the default for the affected option without changing the others.
    #[test]
    fn point_options_use_bn_bounds() -> Result<()> {
        let data = Catalog::from_json(
            r#"[
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2},
                {"type":"EXTERNAL_OPTION","name":"INITIAL_STAT_POINTS","stype":"int","value":-1},
                {"type":"EXTERNAL_OPTION","name":"INITIAL_TRAIT_POINTS","stype":"int","value":1000},
                {"type":"EXTERNAL_OPTION","name":"INITIAL_SKILL_POINTS","stype":"int","value":1001},
                {"type":"EXTERNAL_OPTION","name":"MAX_TRAIT_POINTS","stype":"int","value":0}
            ]"#,
        )?;
        let rules = CreationRules::from_catalog(&data);
        assert_eq!(
            rules.initial,
            Points {
                stats: 6,
                traits: 1000,
                skills: 2
            }
        );
        assert_eq!(rules.trait_limit, 0);
        assert!(rules.single_pool && rules.freeform && rules.enforce_profession_age);
        Ok(())
    }
}
