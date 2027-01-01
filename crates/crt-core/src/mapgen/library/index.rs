//! Maps with nested chunks or scenario projections. Each record is decoded and
//! checked once, when one of its ids is requested.

mod scenario;
pub(in crate::mapgen) use scenario::redirect_palette_rooms;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::{Context, Result};

use super::source::Body;
use super::{nested, Section, Targets};
use crate::mapgen::known::Known;
use crate::mapgen::neighbors::{Around, Neighbors};
use crate::overmap::SECTOR_SIZE;
use crate::{Catalog, GeneratedMap, MapSpec, Point};

/// Wave tier that unlocks a repaired `Extra::codex` template.
#[derive(Clone, Copy, Debug, Eq, PartialEq, PartialOrd)]
pub(super) enum CodexTier {
    B1,
    B2,
    W2B1,
}

#[derive(Debug)]
struct Extra {
    file: PathBuf,
    index: usize,
    weight: u32,
    size: (u16, u16),
    locations: Vec<(String, Point)>,
    repair: Repair,
    body: Body,
    state: OnceLock<State>,
    /// Repaired template used only when its `CodexTier` wave gate is active.
    codex: OnceLock<Option<(nested::Template, CodexTier)>>,
}

/// How to treat a projected record that needs more than its own section.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Repair {
    #[default]
    None,
    /// Admit only as a special section, without any change.
    Special,
    OmitRows,
    Clip,
}

#[derive(Debug)]
enum State {
    Supported(nested::Template),
    Special(nested::Template),
    /// Supported only by Wave 28+ mapgen rules (gunshow, wasp, stream chunks).
    Wave28(nested::Template),
    /// Floors and fixed stairs of an unsupported section.
    Base(MapSpec),
    Unsupported,
}

#[derive(Default, Debug)]
pub(in crate::mapgen) struct Index {
    extra: Vec<Extra>,
    sections: BTreeMap<String, Vec<Section>>,
    pub(in crate::mapgen) nested: nested::Library,
}

impl Repair {
    fn new(locations: &[(String, Point)]) -> Self {
        let all = |ids: fn(&str) -> bool| locations.iter().all(|(id, _)| ids(id));
        if all(|id| id == "lab_finale_1level_ice") {
            return Self::Special;
        }
        // Two Necropolis templates contain markers wholly below the
        // declared OMT grid. BN loads only placements inside a sibling.
        if all(|id| {
            matches!(
                id,
                "necropolis_a_1"
                    | "necropolis_a_2"
                    | "necropolis_a_3"
                    | "necropolis_a_10"
                    | "necropolis_a_11"
                    | "necropolis_a_12"
                    | "necropolis_d_79"
                    | "necropolis_d_80"
                    | "necropolis_d_81"
            )
        }) {
            return Self::OmitRows;
        }
        if all(|id| {
            matches!(
                id,
                "island_sand"
                    | "mi-go_camp1"
                    | "mi-go_camp2"
                    | "loffice_tower_13"
                    | "loffice_tower_14"
                    | "loffice_tower_15"
                    | "loffice_tower_16"
            )
        }) {
            return Self::Clip;
        }
        Self::None
    }
}

impl Index {
    pub(super) fn projection() -> Self {
        Self {
            nested: nested::Library::projection(),
            ..Self::default()
        }
    }

    pub(super) fn ruled() -> Self {
        Self {
            nested: nested::Library::ruled(),
            ..Self::default()
        }
    }

    pub(super) fn candidates(&self) -> impl Iterator<Item = &str> {
        self.sections.keys().map(String::as_str)
    }

    /// The targets must be valid and match the size of the map, if it has one.
    pub(super) fn add(
        &mut self,
        body: Body,
        targets: Targets,
        size: (u16, u16),
        weight: u32,
        (file, index): (&Path, usize),
    ) {
        self.extra.push(Extra {
            file: file.to_owned(),
            index,
            weight,
            size,
            locations: targets.origins(),
            repair: Repair::None,
            body,
            state: OnceLock::new(),
            codex: OnceLock::new(),
        });
    }

    /// Index the records after all ids of the strict library are known.
    pub(super) fn finish<T>(&mut self, catalog: &Catalog, excluded: &BTreeMap<String, T>) {
        self.nested.bind(catalog);
        self.extra.retain_mut(|entry| {
            entry
                .locations
                .retain(|(id, _)| id != "null" && !excluded.contains_key(id));
            !entry.locations.is_empty()
        });
        for (record, entry) in self.extra.iter_mut().enumerate() {
            if self.nested.projected() {
                entry.repair = Repair::new(&entry.locations);
            }
            for (id, origin) in &entry.locations {
                let section = Section {
                    record,
                    origin: *origin,
                };
                match self.sections.get_mut(id) {
                    Some(sections) => sections.push(section),
                    None => {
                        self.sections.insert(id.clone(), vec![section]);
                    }
                }
            }
        }
    }

    fn state(&self, record: usize, catalog: &Catalog) -> &State {
        self.nested.check_catalog(catalog);
        let entry = &self.extra[record];
        entry
            .state
            .get_or_init(|| self.check(entry, catalog).unwrap_or(State::Unsupported))
    }

    fn check(&self, entry: &Extra, catalog: &Catalog) -> Option<State> {
        let mode = self.nested.mode();
        let known = Known::at_load(catalog);
        let Some(mut spec) = nested::Template::read_as(entry.body.value(), Some(entry.size), mode)
        else {
            let (special, wave28) = self.scenario_template(entry)?;
            let fits = special.size() == entry.size && self.nested.supports(known, &special);
            return fits.then_some(
                if wave28 || self.nested.uses_wave28_palette(catalog, &special) {
                    State::Wave28(special)
                } else {
                    State::Special(special)
                },
            );
        };
        if spec.size() != entry.size {
            return None;
        }
        if entry.repair != Repair::Special && self.nested.supports(known, &spec) {
            return Some(if self.nested.uses_wave28_palette(catalog, &spec) {
                State::Wave28(spec)
            } else {
                State::Supported(spec)
            });
        }
        let mut wave28 = false;
        match entry.repair {
            Repair::None => {
                if let Some((repaired, repaired_w28)) = self.scenario_template(entry) {
                    spec = repaired;
                    wave28 = repaired_w28;
                } else {
                    return spec.into_base().map(State::Base);
                }
            }
            Repair::Special => {}
            Repair::OmitRows => spec.omit_external_rows(),
            Repair::Clip => spec.clip = true,
        }
        self.nested.supports(known, &spec).then_some(
            if wave28 || self.nested.uses_wave28_palette(catalog, &spec) {
                State::Wave28(spec)
            } else {
                State::Special(spec)
            },
        )
    }

    fn select<'a>(
        &'a self,
        catalog: &'a Catalog,
        id: &str,
        wanted: fn(&State) -> bool,
    ) -> impl Iterator<Item = (Section, u32)> + 'a {
        self.sections
            .get(id)
            .into_iter()
            .flatten()
            .filter(move |section| wanted(self.state(section.record, catalog)))
            .map(|&section| (section, self.extra[section.record].weight))
    }

    /// The weighted variants of an id. The list is empty for an unknown id.
    pub(in crate::mapgen) fn variants<'a>(
        &'a self,
        catalog: &'a Catalog,
        id: &str,
    ) -> impl Iterator<Item = (Section, u32)> + 'a {
        self.select(catalog, id, |state| matches!(state, State::Supported(_)))
    }

    pub(super) fn special<'a>(
        &'a self,
        catalog: &'a Catalog,
        id: &str,
    ) -> impl Iterator<Item = (Section, u32)> + 'a {
        self.select(catalog, id, |state| matches!(state, State::Special(_)))
    }

    pub(super) fn wave28<'a>(
        &'a self,
        catalog: &'a Catalog,
        id: &str,
    ) -> impl Iterator<Item = (Section, u32)> + 'a {
        self.select(catalog, id, |state| matches!(state, State::Wave28(_)))
    }

    fn codex_spec<'a>(
        &self,
        entry: &'a Extra,
        catalog: &Catalog,
        allow_b2: bool,
        allow_w2_b1: bool,
    ) -> Option<&'a nested::Template> {
        self.nested.check_catalog(catalog);
        let (spec, tier) = entry
            .codex
            .get_or_init(|| self.codex_template(entry, catalog))
            .as_ref()?;
        let allowed = match tier {
            CodexTier::B1 => true,
            CodexTier::B2 => allow_b2,
            CodexTier::W2B1 => allow_w2_b1,
        };
        allowed.then_some(spec)
    }

    /// Variants admitted only when their `CodexTier` gate is active,
    /// excluding records already present in `Supported`, `Special`, or `Wave28`.
    pub(super) fn codex_only<'a>(
        &'a self,
        catalog: &'a Catalog,
        id: &str,
        allow_b2: bool,
        allow_w2_b1: bool,
    ) -> impl Iterator<Item = (Section, u32)> + 'a {
        self.sections
            .get(id)
            .into_iter()
            .flatten()
            .filter(move |section| {
                let entry = &self.extra[section.record];
                !matches!(
                    self.state(section.record, catalog),
                    State::Supported(_) | State::Special(_) | State::Wave28(_)
                ) && self
                    .codex_spec(entry, catalog, allow_b2, allow_w2_b1)
                    .is_some()
            })
            .map(|&section| (section, self.extra[section.record].weight))
    }

    /// Keep an explicit base projection only for a single 24×24 section.
    /// A fully supported variant in MapLibrary always takes precedence.
    pub(super) fn base<'a>(
        &'a self,
        catalog: &'a Catalog,
        id: &'a str,
    ) -> impl Iterator<Item = (&'a MapSpec, u32)> + 'a {
        let sections = self.sections.get(id).into_iter().flatten();
        sections.filter_map(|section| {
            let entry = &self.extra[section.record];
            match self.state(section.record, catalog) {
                State::Base(spec) if entry.locations.len() == 1 => Some((spec, entry.weight)),
                _ => None,
            }
        })
    }

    /// Sorted ids with at least one supported variant.
    pub(super) fn ids<'a>(&'a self, catalog: &'a Catalog) -> impl Iterator<Item = &'a str> + 'a {
        self.sections
            .keys()
            .map(String::as_str)
            .filter(|id| self.variants(catalog, id).next().is_some())
    }

    pub(super) fn supported(&self, catalog: &Catalog) -> impl Iterator<Item = usize> + '_ {
        let known: Vec<_> = (0..self.extra.len())
            .filter(|&n| matches!(self.state(n, catalog), State::Supported(_)))
            .collect();
        known.into_iter()
    }

    pub(super) fn generate<'a>(
        &self,
        record: usize,
        catalog: &'a Catalog,
        seed: u64,
    ) -> Result<(GeneratedMap<'a>, u16)> {
        let entry = &self.extra[record];
        let (State::Supported(spec) | State::Special(spec) | State::Wave28(spec)) =
            self.state(record, catalog)
        else {
            anyhow::bail!("unsupported map record");
        };
        self.nested
            .generate(spec, catalog, seed)
            .with_context(|| format!("{}: mapgen entry {}", entry.file.display(), entry.index))
    }

    /// Draw a record between the neighbors of `around`, the members of its own grid among
    /// them. See `nested::Library::generate_ruled`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn generate_ruled<'a>(
        &self,
        record: usize,
        catalog: &'a Catalog,
        seed: u64,
        around: &Neighbors,
        turns: u16,
        rotate_neighbors: bool,
        codex_fixes: bool,
        codex_b2: bool,
        codex_w2_b1: bool,
        codex_w2_b2: bool,
    ) -> Result<(GeneratedMap<'a>, u16)> {
        let entry = &self.extra[record];
        let spec = if codex_fixes {
            self.codex_spec(entry, catalog, codex_b2, codex_w2_b1)
        } else {
            None
        };
        let spec = match spec {
            Some(spec) => spec,
            None => {
                let (State::Supported(spec) | State::Special(spec) | State::Wave28(spec)) =
                    self.state(record, catalog)
                else {
                    anyhow::bail!("unsupported map record");
                };
                spec
            }
        };
        let side = i32::from(SECTOR_SIZE);
        let grid = entry
            .locations
            .iter()
            .map(|(id, at)| {
                let at = (i32::from(at.x) / side, i32::from(at.y) / side);
                (at, id.as_str())
            })
            .collect();
        let around = Around::new(around, grid);
        self.nested
            .generate_ruled(
                spec,
                catalog,
                seed,
                &around,
                turns,
                rotate_neighbors,
                codex_fixes,
                codex_w2_b1,
                codex_w2_b2,
            )
            .with_context(|| format!("{}: mapgen entry {}", entry.file.display(), entry.index))
    }
}
