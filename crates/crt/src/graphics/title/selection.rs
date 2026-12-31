//! Resolve previews using the same scenario constraints, point pools and
//! seeded item groups as a campaign launched from the command line.

use crate::{
    controls::Session,
    mission::{InjuryStart, Start},
    view::Language,
};
use anyhow::{ensure, Context, Result};
use crt_core::{
    character::{CharacterCatalog, CharacterOptions, CharacterProfile},
    Catalog, MapLibrary, Survivor,
};
use std::path::Path;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Field {
    Seed,
    Scenario,
    Profession,
    Gender,
    Location,
    Skill,
    Level,
    Points,
    Hordes,
    RandomNpcs,
}
impl Field {
    pub(super) const ALL: [Self; 10] = [
        Self::Seed,
        Self::Scenario,
        Self::Profession,
        Self::Gender,
        Self::Location,
        Self::Skill,
        Self::Level,
        Self::Points,
        Self::Hordes,
        Self::RandomNpcs,
    ];
    pub(super) fn label(self, language: Language) -> &'static str {
        use Field::*;
        let (ko, en) = match self {
            Seed => ("세계 시드", "World seed"),
            Scenario => ("시나리오", "Scenario"),
            Profession => ("직업", "Profession"),
            Gender => ("성별", "Gender"),
            Location => ("시작 위치", "Start location"),
            Skill => ("기술", "Skill"),
            Level => ("구매 레벨", "Buy levels"),
            Points => ("포인트 규칙", "Point rules"),
            Hordes => ("떠도는 무리", "Wandering hordes"),
            RandomNpcs => ("무작위 주민", "Random survivors"),
        };
        language.text(ko, en)
    }
}

pub(super) struct Creator {
    pub data: Catalog,
    pub characters: CharacterCatalog,
    maps: MapLibrary,
    scenarios: Vec<String>,
    skills: Vec<String>,
}

impl Creator {
    pub fn load(root: &Path) -> Result<Self> {
        let (data, maps) = Catalog::load_with_start_maps(root)?;
        let characters = data.character_catalog()?;
        let scenarios: Vec<_> = characters
            .scenarios
            .values()
            .filter(|s| {
                s.selectable(&data)
                    && !s.allowed_locs.is_empty()
                    && characters
                        .professions
                        .keys()
                        .any(|id| characters.permits(&s.id, id))
            })
            .map(|s| s.id.clone())
            .collect();
        let skills: Vec<_> = characters
            .skills
            .values()
            .filter(|s| !s.tags.contains("contextual_skill"))
            .map(|s| s.id.clone())
            .collect();
        ensure!(
            !scenarios.is_empty() && !skills.is_empty(),
            "No playable scenarios or skills"
        );
        Ok(Self {
            data,
            maps,
            characters,
            scenarios,
            skills,
        })
    }

    pub fn maps(&self) -> &MapLibrary {
        &self.maps
    }

    pub fn session(&self, draft: &Draft) -> Result<Session<'_>> {
        let start = Start {
            seed: Some(draft.seed()?),
            campaign: true,
            wandering_hordes: draft.wandering_hordes,
            random_npcs: draft.random_npcs,
            combat: true,
            ranged: true,
            injury_start: Some(InjuryStart::default()),
            character: Some(&draft.options),
            survivor: Some(Survivor::new(&self.data)),
            ..Default::default()
        };
        let mut mission = start.build(&self.data, Some(&self.maps))?;
        if mission.world.in_wave(crt_core::gates::UI_PICKUP_RULES) {
            mission.world.set_pickup_limit_capacity(true)?;
        }
        Ok(Session::new(mission))
    }
}

pub(super) struct Draft {
    pub seed_input: String,
    pub editing: bool,
    pub wandering_hordes: bool,
    pub random_npcs: bool,
    pub options: CharacterOptions,
    pub skill: String,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            seed_input: "42".into(),
            editing: false,
            wandering_hordes: false,
            random_npcs: false,
            options: CharacterOptions::default(),
            skill: "survival".into(),
        }
    }
}

fn cycle(values: &[String], current: &str, by: i32) -> String {
    let start = values.iter().position(|v| v == current).unwrap_or(0) as i32;
    values[(start + by).rem_euclid(values.len() as i32) as usize].clone()
}

impl Draft {
    pub fn normalize(&mut self, creator: &Creator) {
        if !creator.scenarios.contains(&self.options.scenario) {
            self.options.scenario = creator.scenarios[0].clone();
        }
        if !creator.skills.contains(&self.skill) {
            self.skill = creator.skills[0].clone();
        }
        let c = &creator.characters;
        let opts = &mut self.options;
        if !c.permits(&opts.scenario, &opts.profession) {
            opts.profession = c
                .professions
                .values()
                .filter(|p| c.permits(&opts.scenario, &p.id))
                .min_by_key(|p| p.points)
                .expect("playable scenario")
                .id
                .clone();
        }
        let locs = &c.scenarios[&opts.scenario].allowed_locs;
        if !opts.location.as_ref().is_some_and(|id| locs.contains(id)) {
            opts.location = Some(locs[0].clone());
        }
    }

    pub fn seed(&self) -> Result<u64> {
        self.seed_input.parse().context("Invalid world seed")
    }
    pub fn preview(&self, creator: &Creator) -> Result<CharacterProfile> {
        creator
            .characters
            .create(&creator.data, &self.options, self.seed()?)
    }
    pub fn digit(&mut self, ch: char) {
        if ch != '\u{8}' && (!self.editing || self.seed_input == "0") {
            self.seed_input.clear();
        }
        self.editing = true;
        if ch == '\u{8}' {
            self.seed_input.pop();
        } else if ch.is_ascii_digit() && self.seed_input.len() < 20 {
            self.seed_input.push(ch);
            if self.seed_input.parse::<u64>().is_err() {
                self.seed_input.pop();
            }
        }
        if self.seed_input.is_empty() {
            self.seed_input.push('0');
        }
    }
    pub fn change(&mut self, creator: &Creator, field: Field, by: i32) {
        use Field::*;
        self.editing = false;
        let c = &creator.characters;
        let opts = &mut self.options;
        match field {
            Seed => {
                self.seed_input = self
                    .seed()
                    .unwrap_or_default()
                    .wrapping_add_signed(i64::from(by))
                    .to_string()
            }
            Scenario => {
                opts.scenario = cycle(&creator.scenarios, &opts.scenario, by);
                self.normalize(creator);
            }
            Profession => {
                let jobs = c
                    .professions
                    .keys()
                    .filter(|id| c.permits(&opts.scenario, id))
                    .cloned()
                    .collect::<Vec<_>>();
                opts.profession = cycle(&jobs, &opts.profession, by);
            }
            Gender => opts.female = !opts.female,
            Location => {
                let locations = &c.scenarios[&opts.scenario].allowed_locs;
                opts.location = Some(cycle(
                    locations,
                    opts.location.as_deref().unwrap_or_default(),
                    by,
                ));
            }
            Skill => self.skill = cycle(&creator.skills, &self.skill, by),
            Level => {
                let level = opts.skills.get(&self.skill).copied().unwrap_or(0);
                let step = i32::from(level.saturating_sub(1));
                let next = (step + by).clamp(0, 9) as u8;
                if next == 0 {
                    opts.skills.remove(&self.skill);
                } else {
                    opts.skills.insert(self.skill.clone(), next + 1);
                }
            }
            Points => opts.freeform = !opts.freeform,
            Hordes => self.wandering_hordes = !self.wandering_hordes,
            RandomNpcs => self.random_npcs = !self.random_npcs,
        }
    }

    pub fn value(&self, creator: &Creator, field: Field, language: Language) -> String {
        use Field::*;
        let c = &creator.characters;
        let o = &self.options;
        let tr = |ko, en| language.text(ko, en);
        match field {
            Seed => self.seed_input.clone(),
            Scenario => c.scenarios[&o.scenario].name.clone(),
            Profession => {
                let p = &c.professions[&o.profession];
                if o.female {
                    p.female_name.clone()
                } else {
                    p.name.clone()
                }
            }
            Gender => if o.female {
                tr("여성", "Female")
            } else {
                tr("남성", "Male")
            }
            .into(),
            Location => {
                let id = o.location.as_deref().unwrap_or_default();
                match id {
                    "sloc_shelter" => tr("대피소", "Shelter").to_owned(),
                    "sloc_house" => tr("주택", "House").to_owned(),
                    "sloc_house_boarded" => {
                        tr("주택 (판자로 덧댐)", "House (boarded up)").to_owned()
                    }
                    "sloc_grocery_store" => tr("식료품점", "Grocery store").to_owned(),
                    "sloc_field" => tr("평야", "Field").to_owned(),
                    "sloc_forest" => tr("숲", "Forest").to_owned(),
                    "sloc_refugee_center" => tr("난민 센터", "Refugee center").to_owned(),
                    "sloc_hospital" => tr("병원", "Hospital").to_owned(),
                    _ => id.strip_prefix("sloc_").unwrap_or(id).replace('_', " "),
                }
            }
            Skill => language.skill(&self.skill).to_owned(),
            Level => format!(
                "+{}     {} {}",
                o.skills.get(&self.skill).unwrap_or(&0),
                tr("선택한 기술", "Selected skills"),
                o.skills.len()
            ),
            RandomNpcs => if self.random_npcs {
                tr("켬", "On")
            } else {
                tr("끔", "Off")
            }
            .into(),
            Hordes => if self.wandering_hordes {
                tr("켬", "On")
            } else {
                tr("끔", "Off")
            }
            .into(),
            Points => if o.freeform {
                tr("자유 선택제", "Freeform")
            } else {
                tr("기본 포인트", "Standard")
            }
            .into(),
        }
    }
}
