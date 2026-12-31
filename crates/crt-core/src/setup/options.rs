//! The world options that a player can choose, by the page of BN's options
//! (`add_options_world_default` in options.cpp). Only options with a rule in
//! CRT stand here: add a row together with its rule.

use std::{collections::BTreeMap, sync::OnceLock};

use serde::Serialize;

use super::{quoted, Bilingual};
use crate::{
    catalog::world_default,
    GameOptions,
    OptionValue::{self, Bool, Float, Int, Text},
};

/// What an option takes, for the control that a client shows.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OptionKind {
    Bool,
    /// A whole number. BN shows some of them as a percentage.
    Int {
        min: i64,
        max: i64,
        percent: bool,
    },
    /// Any number in the range. The step is what one key press changes.
    Float {
        min: f64,
        max: f64,
        step: f64,
    },
    /// One of the [`WorldOption::choices`].
    Choice,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct OptionChoice {
    pub id: &'static str,
    pub name: Bilingual,
}

/// A part of the page with a title of its own, which a player can fold.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct OptionGroup {
    pub id: &'static str,
    pub name: Bilingual,
    pub description: Bilingual,
}

/// A mod that sets the option, above every choice of the player.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct OptionFix {
    /// None if the core data sets it.
    pub mod_id: Option<String>,
    pub value: OptionValue,
}

/// One row of the page.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WorldOption {
    pub id: &'static str,
    /// BN leaves an empty line where this number changes.
    pub section: usize,
    pub group: Option<OptionGroup>,
    pub name: Bilingual,
    pub description: Bilingual,
    pub kind: OptionKind,
    pub choices: Vec<OptionChoice>,
    pub default: OptionValue,
    /// This option counts only while the named one is on.
    pub requires: Option<&'static str>,
    pub fixed: Option<OptionFix>,
}

struct Row {
    id: &'static str,
    group: Option<&'static str>,
    kind: OptionKind,
    choices: &'static [&'static str],
}

const fn row(id: &'static str, kind: OptionKind) -> Row {
    Row {
        id,
        group: None,
        kind,
        choices: &[],
    }
}

const fn switch(id: &'static str) -> Row {
    row(id, OptionKind::Bool)
}

const fn whole(id: &'static str, min: i64, max: i64) -> Row {
    let percent = false;
    row(id, OptionKind::Int { min, max, percent })
}

const fn percent(id: &'static str, min: i64, max: i64) -> Row {
    let percent = true;
    row(id, OptionKind::Int { min, max, percent })
}

const fn number(id: &'static str, min: f64, max: f64, step: f64) -> Row {
    row(id, OptionKind::Float { min, max, step })
}

const fn one_of(id: &'static str, choices: &'static [&'static str]) -> Row {
    Row {
        choices,
        ..row(id, OptionKind::Choice)
    }
}

const fn category(id: &'static str) -> Row {
    Row {
        group: Some("item_category_spawn_rate"),
        ..number(id, 0.0, 20.0, 0.01)
    }
}

/// The rows between two empty lines of BN's page.
const SECTIONS: &[&[Row]] = &[
    &[
        whole("CITY_SIZE", 0, 16),
        whole("CITY_SPACING", 0, 8),
        number("SPECIALS_DENSITY", 0.01, 10.0, 0.1),
        whole("SPECIALS_SPACING", -1, 72),
        number("EXTRAS_DENSITY", 0.01, 10.0, 0.1),
        number("VEHICLE_DAMAGE", 0.0, 4.0, 0.1),
        switch("VEHICLE_LOCKS"),
        number("VEHICLE_SPAWNRATE", 0.0, 5.0, 0.01),
        number("SPAWN_DENSITY", 0.0, 50.0, 0.1),
        number("SPAWN_ANIMAL_DENSITY", 0.0, 50.0, 0.1),
        number("ROT_RATE", 0.0, 100.0, 0.05),
        number("NPC_DENSITY", 0.0, 100.0, 0.01),
        number("MONSTER_UPGRADE_FACTOR", 0.0, 100.0, 0.01),
        whole("EVOLVE_MAX_ITERS", 0, 200),
        switch("ALWAYS_EVOLVE"),
        whole("REVIVIFICATION_FREQUENCY", 1, 1000),
        switch("CROWD_CRUSH"),
    ],
    &[number("RESTOCK_DELAY_MULT", 0.01, 10.0, 0.01)],
    &[switch("canmutprofmut")],
    &[
        number("ITEM_SPAWNRATE", 0.01, 10.0, 0.01),
        category("SPAWN_RATE_ammo"),
        category("SPAWN_RATE_artifacts"),
        category("SPAWN_RATE_battery"),
        category("SPAWN_RATE_bionics"),
        category("SPAWN_RATE_books"),
        category("SPAWN_RATE_perishables_canned"),
        category("SPAWN_RATE_scrap_ceramics"),
        category("SPAWN_RATE_chems"),
        category("SPAWN_RATE_tools_chemistry"),
        category("SPAWN_RATE_clothing"),
        category("SPAWN_RATE_container"),
        category("SPAWN_RATE_cooking_ingredients"),
        category("SPAWN_RATE_tools_cooking"),
        category("SPAWN_RATE_deployables"),
        category("SPAWN_RATE_drugs"),
        category("SPAWN_RATE_scrap_electronics"),
        category("SPAWN_RATE_electronics"),
        category("SPAWN_RATE_tools_entry"),
        category("SPAWN_RATE_scrap_fabric"),
        category("SPAWN_RATE_tools_farming"),
        category("SPAWN_RATE_food"),
        category("SPAWN_RATE_fuel"),
        category("SPAWN_RATE_scrap_glass"),
        category("SPAWN_RATE_guns"),
        category("SPAWN_RATE_scrap_leather"),
        category("SPAWN_RATE_magazines"),
        category("SPAWN_RATE_maps"),
        category("SPAWN_RATE_scrap_metal"),
        category("SPAWN_RATE_scrap_misc"),
        category("SPAWN_RATE_mods"),
        category("SPAWN_RATE_mutagen"),
        category("SPAWN_RATE_other"),
        category("SPAWN_RATE_tools"),
        category("SPAWN_RATE_perishables"),
        category("SPAWN_RATE_scrap_plastic"),
        category("SPAWN_RATE_rocks"),
        category("SPAWN_RATE_scrap_rubber"),
        category("SPAWN_RATE_seeds"),
        category("SPAWN_RATE_soil"),
        category("SPAWN_RATE_spare_parts"),
        category("SPAWN_RATE_spellbooks"),
        category("SPAWN_RATE_valuables"),
        category("SPAWN_RATE_veh_parts"),
        category("SPAWN_RATE_weapons"),
        category("SPAWN_RATE_scrap_wood"),
        category("SPAWN_RATE_tools_workshop"),
    ],
    &[percent("MONSTER_RESILIENCE", 1, 1000)],
    &[
        whole("INITIAL_DAY", -1, 999),
        whole("SPAWN_DELAY", 0, 9999),
        whole("INITIAL_TIME", 0, 23),
        whole("SEASON_LENGTH", 14, 127),
        whole("SUNRISE_SUMMER", 0, 12),
        whole("SUNRISE_WINTER", 0, 12),
        whole("SUNRISE_EQUINOX", 0, 12),
        whole("SUNSET_SUMMER", 12, 23),
        whole("SUNSET_WINTER", 12, 23),
        whole("SUNSET_EQUINOX", 12, 23),
        percent("CONSTRUCTION_SCALING", 0, 1000),
        percent("VEHICLE_WORK_SCALING", 0, 1000),
        percent("CRAFTING_SPEED_MULT", 0, 1000),
        percent("GROWTH_SCALING", 0, 1000),
        percent("ANIMAL_LIFE_CYCLE_SCALING", 0, 1000),
        switch("ETERNAL_SEASON"),
    ],
    &[switch("BLACK_ROAD")],
    &[
        switch("STATIC_NPC"),
        one_of("STARTING_NPC", &["never", "always", "scenario"]),
        switch("RANDOM_NPC"),
    ],
    &[
        one_of(
            "CHARACTER_POINT_POOLS",
            &["any", "multi_pool", "no_freeform"],
        ),
        switch("ENFORCE_PROFESSION_AGE_RANGE"),
    ],
];

fn find(id: &str) -> Option<&'static Row> {
    SECTIONS.iter().copied().flatten().find(|row| row.id == id)
}

/// The default that BN declares, for an option of this page.
pub(super) fn default(id: &str) -> Option<OptionValue> {
    let row = find(id)?;
    if row.group == Some("item_category_spawn_rate") {
        return Some(Float(1.0));
    }
    world_default(id)
}

/// BN's texts and their translation, by the name of the option, the group or
/// `NAME=choice`. The Korean texts come from BN's cataclysm-bn.mo.
struct Texts {
    name: Bilingual,
    description: Bilingual,
}

fn texts(id: &str) -> &'static Texts {
    static TEXTS: OnceLock<BTreeMap<&'static str, Texts>> = OnceLock::new();
    let all = TEXTS.get_or_init(|| {
        let rows = include_str!("options.tsv").lines();
        rows.map(|line| {
            let mut fields = line.split('\t');
            let mut next = || fields.next().unwrap_or_default();
            let id = next();
            let (en, ko) = (next(), next());
            let name = Bilingual::new(ko, en);
            let (en, ko) = (next(), next());
            let description = Bilingual::new(ko, en);
            (id, Texts { name, description })
        })
        .collect()
    });
    &all[id]
}

/// Every option of the page in BN's order. `under` tells which of them the
/// mods fix: the options of the catalog, or those of [`mods::ModPlan::options`]
/// while the player still changes the list.
///
/// [`mods::ModPlan::options`]: crate::mods::ModPlan::options
pub fn world_options(under: &GameOptions) -> Vec<WorldOption> {
    let mut page = vec![];
    for (section, rows) in SECTIONS.iter().enumerate() {
        for row in *rows {
            let text = texts(row.id);
            page.push(WorldOption {
                id: row.id,
                section,
                group: row.group.map(|id| OptionGroup {
                    id,
                    name: texts(id).name.clone(),
                    description: texts(id).description.clone(),
                }),
                name: text.name.clone(),
                description: text.description.clone(),
                kind: row.kind,
                choices: (row.choices.iter())
                    .map(|&id| OptionChoice {
                        id,
                        name: texts(&format!("{}={id}", row.id)).name.clone(),
                    })
                    .collect(),
                default: default(row.id).expect("a default of BN"),
                requires: (row.id == "STARTING_NPC").then_some("STATIC_NPC"),
                fixed: under.fixed(row.id).map(|option| OptionFix {
                    mod_id: option.mod_id.clone(),
                    value: option.value.clone(),
                }),
            });
        }
    }
    page
}

fn unknown(id: &str) -> Bilingual {
    let id = quoted(id);
    Bilingual::new(
        format!("월드 설정 {id}은(는) 없습니다"),
        format!("There is no world option {id}."),
    )
}

/// What the option takes, for a value that it does not take.
fn refusal(row: &Row) -> Bilingual {
    let name = &texts(row.id).name;
    let (ko, en) = match row.kind {
        OptionKind::Bool => ("true 또는 false여야 합니다".into(), "true or false".into()),
        OptionKind::Int { min, max, .. } => (
            format!("{min} 이상 {max} 이하의 정수여야 합니다"),
            format!("a whole number from {min} to {max}"),
        ),
        OptionKind::Float { min, max, .. } => (
            format!("{min} 이상 {max} 이하의 수여야 합니다"),
            format!("a number from {min} to {max}"),
        ),
        OptionKind::Choice => {
            let choices = row.choices.join(", ");
            (
                format!("다음 중 하나여야 합니다: {choices}"),
                format!("one of {choices}"),
            )
        }
    };
    Bilingual::new(
        format!("{} ({}): {ko}", name.ko, row.id),
        format!("{} ({}) takes {en}.", name.en, row.id),
    )
}

fn check(row: &Row, value: OptionValue) -> Result<OptionValue, Bilingual> {
    let value = match (row.kind, value) {
        // JavaScript writes 1.0 as 1.
        (OptionKind::Float { .. }, Int(n)) => Float(n as f64),
        (_, value) => value,
    };
    let fits = match (row.kind, &value) {
        (OptionKind::Bool, Bool(_)) => true,
        (OptionKind::Int { min, max, .. }, Int(n)) => (min..=max).contains(n),
        (OptionKind::Float { min, max, .. }, Float(n)) => (min..=max).contains(n),
        (OptionKind::Choice, Text(id)) => row.choices.contains(&id.as_str()),
        _ => false,
    };
    fits.then_some(value).ok_or_else(|| refusal(row))
}

/// Options that change the data of a world, which is made before anybody
/// knows the rules of the game. CRT applies them only for the player.
const OF_THE_PLAYER: [&str; 2] = ["MONSTER_RESILIENCE", "GROWTH_SCALING"];

/// Whether a new game follows this value of a mod. It can be anything.
pub(crate) fn fits(id: &str, value: &OptionValue) -> bool {
    !OF_THE_PLAYER.contains(&id) && find(id).is_some_and(|row| check(row, value.clone()).is_ok())
}

pub(super) fn checked(
    options: BTreeMap<String, OptionValue>,
) -> Result<BTreeMap<String, OptionValue>, Bilingual> {
    let mut kept = BTreeMap::new();
    for (id, value) in options {
        let row = find(&id).ok_or_else(|| unknown(&id))?;
        let value = check(row, value)?;
        if Some(&value) != default(&id).as_ref() {
            kept.insert(id, value);
        }
    }
    Ok(kept)
}

pub(super) fn parse(id: &str, text: &str) -> Result<OptionValue, Bilingual> {
    let row = find(id).ok_or_else(|| unknown(id))?;
    let text = text.trim();
    let value = match row.kind {
        OptionKind::Bool => text.to_ascii_lowercase().parse().ok().map(Bool),
        OptionKind::Int { .. } => text.trim_end_matches('%').parse().ok().map(Int),
        OptionKind::Float { .. } => text.parse().ok().map(Float),
        OptionKind::Choice => Some(Text(text.to_owned())),
    };
    check(row, value.ok_or_else(|| refusal(row))?)
}

#[cfg(test)]
pub(super) fn ids() -> impl Iterator<Item = &'static str> {
    SECTIONS.iter().copied().flatten().map(|row| row.id)
}
