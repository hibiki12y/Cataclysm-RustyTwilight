//! Resolve nested chunks on demand. A chunk is available if all its variants
//! are supported and depend only on available chunks, at most 16 levels deep.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

use serde_json::Value;

use super::{rooms, Mode, Template, MAX_DEPTH};
use crate::mapgen::known::Known;
use crate::mapgen::library::Body;
use crate::mapgen::weights::Weighted;
use crate::mapgen::{annotations, start, NamedPalette, Palette};
use crate::Catalog;

pub(super) type Variants = Weighted<Template>;
/// Find the variants of an available chunk.
pub(super) type Lookup<'a> = dyn Fn(&str) -> Option<&'a Variants> + 'a;

#[derive(Debug, Default)]
struct Chunk {
    variants: Vec<(Body, u32)>,
    ready: OnceLock<Option<Ready>>,
}

#[derive(Debug)]
struct Ready {
    variants: Variants,
    level: usize,
}

#[derive(Default, Debug)]
pub(in crate::mapgen) struct Library {
    chunks: BTreeMap<String, Chunk>,
    wing: BTreeMap<String, Vec<(Body, u32)>>,
    wing_ready: OnceLock<BTreeMap<String, Variants>>,
    /// Only the scenario projection has its own palettes.
    palettes: Option<Palettes>,
    pub(in crate::mapgen) snippets: annotations::Snippets,
    /// The projection that reads the records of the new rules.
    ruled: bool,
    /// The token of the catalog that belongs to these maps.
    owner: Option<Arc<()>>,
}

type Wave28Keys = BTreeMap<String, BTreeSet<String>>;

#[derive(Default, Debug)]
struct Palettes {
    records: Vec<Body>,
    ready: OnceLock<(BTreeMap<String, Palette>, Wave28Keys)>,
}

/// The chunks that the current one was requested by, innermost first.
struct Trail<'a> {
    id: &'a str,
    depth: usize,
    parent: Option<&'a Trail<'a>>,
}

impl Trail<'_> {
    fn contains(&self, id: &str) -> bool {
        self.id == id || self.parent.is_some_and(|p| p.contains(id))
    }
}

fn read_all<'a>(
    variants: &'a [(Body, u32)],
    read: impl Fn(Value) -> Option<Template> + 'a,
) -> Option<Vec<(Template, u32)>> {
    // Do not change the distribution by dropping just one variant.
    variants
        .iter()
        .map(|(body, weight)| Some((read(body.value())?, *weight)))
        .collect()
}

impl Library {
    pub(in crate::mapgen) fn projection() -> Self {
        Self {
            palettes: Some(Palettes::default()),
            ..Self::default()
        }
    }

    pub(in crate::mapgen) fn ruled() -> Self {
        Self {
            ruled: true,
            ..Self::projection()
        }
    }

    pub(in crate::mapgen) fn mode(&self) -> Mode {
        match (&self.palettes, self.ruled) {
            (None, _) => Mode::Plain,
            (Some(_), false) => Mode::Start,
            (Some(_), true) => Mode::Ruled,
        }
    }

    pub(in crate::mapgen) fn bind(&mut self, catalog: &Catalog) {
        self.owner = Some(Arc::clone(&catalog.token));
    }

    /// The first answer about a map is kept, so another catalog would silently
    /// get the answer for this one.
    pub(in crate::mapgen) fn check_catalog(&self, catalog: &Catalog) {
        debug_assert!(
            (self.owner.iter()).all(|owner| Arc::ptr_eq(owner, &catalog.token)),
            "these maps were loaded with another catalog"
        );
    }

    pub(in crate::mapgen) fn projected(&self) -> bool {
        self.palettes.is_some()
    }

    pub(in crate::mapgen) fn add(&mut self, id: &str, body: Body, weight: u32) {
        let chunk = self.chunks.entry(id.to_owned()).or_default();
        chunk.variants.push((body, weight));
    }

    /// Rooms of the security wing are read a second time with more operations.
    pub(in crate::mapgen) fn add_wing(&mut self, id: &str, body: Body, weight: u32) {
        if rooms::extended(id) {
            let variants = self.wing.entry(id.to_owned()).or_default();
            variants.push((body, weight));
        }
    }

    pub(in crate::mapgen) fn add_palette(&mut self, body: Body) {
        if let Some(palettes) = &mut self.palettes {
            palettes.records.push(body);
        }
    }

    pub(super) fn palettes<'a>(&'a self, catalog: &'a Catalog) -> &'a BTreeMap<String, Palette> {
        self.check_catalog(catalog);
        match &self.palettes {
            Some(palettes) => {
                &palettes
                    .ready
                    .get_or_init(|| palettes.read(catalog, self.ruled))
                    .0
            }
            None => &catalog.palettes,
        }
    }

    pub(in crate::mapgen) fn uses_wave28_palette(
        &self,
        catalog: &Catalog,
        spec: &Template,
    ) -> bool {
        self.check_catalog(catalog);
        let Some(palettes) = &self.palettes else {
            return false;
        };
        let (table, wave28) = palettes
            .ready
            .get_or_init(|| palettes.read(catalog, self.ruled));
        spec.spec.palette.uses_any(table, wave28, &spec.spec.rows)
    }

    #[cfg(feature = "lua")]
    pub(in crate::mapgen) fn has_chunk(&self, catalog: &Catalog, id: &str) -> bool {
        self.chunk(catalog, id).is_some()
    }

    pub(super) fn chunk<'a>(&'a self, catalog: &'a Catalog, id: &str) -> Option<&'a Variants> {
        self.resolve(catalog, id, None, &Cell::new(false))
            .map(|ready| &ready.variants)
    }

    /// `cut` reports that a chain was longer than the limit. Then only the
    /// chunk at its start is known to be unavailable.
    fn resolve<'a>(
        &'a self,
        catalog: &'a Catalog,
        id: &str,
        parent: Option<&Trail<'_>>,
        cut: &Cell<bool>,
    ) -> Option<&'a Ready> {
        self.check_catalog(catalog);
        let chunk = self.chunks.get(id)?;
        if let Some(ready) = chunk.ready.get() {
            return ready.as_ref();
        }
        let depth = parent.map_or(0, |p| p.depth + 1);
        if parent.is_some_and(|p| p.contains(id)) {
            return None;
        }
        if depth == MAX_DEPTH {
            cut.set(true);
            return None;
        }
        let trail = Trail { id, depth, parent };
        let ready = self.check(catalog, chunk, &trail, cut);
        if ready.is_none() && cut.get() && depth > 0 {
            return None;
        }
        chunk.ready.get_or_init(|| ready).as_ref()
    }

    fn check(
        &self,
        catalog: &Catalog,
        chunk: &Chunk,
        trail: &Trail<'_>,
        cut: &Cell<bool>,
    ) -> Option<Ready> {
        let variants = read_all(&chunk.variants, |body| {
            Template::read_as(body, None, self.mode())
        })?;
        let level = Cell::new(0);
        let lookup = |id: &str| {
            let ready = self.resolve(catalog, id, Some(trail), cut)?;
            level.set(level.get().max(ready.level + 1));
            Some(&ready.variants)
        };
        let palettes = self.palettes(catalog);
        let supported = variants
            .iter()
            .all(|(t, _)| t.supported(Known::at_load(catalog), &lookup, palettes));
        (supported && level.get() < MAX_DEPTH).then(|| Ready {
            variants: Weighted::from_counts(variants).expect("positive chunk weights"),
            level: level.get(),
        })
    }

    /// Keep the standard table frozen for earlier campaign revisions. A room
    /// here can use the standard form of another room until that one is ready.
    pub(super) fn wing<'a>(&'a self, catalog: &'a Catalog, id: &str) -> Option<&'a Variants> {
        self.check_catalog(catalog);
        self.wing_ready
            .get_or_init(|| self.read_wing(catalog))
            .get(id)
            .or_else(|| self.chunk(catalog, id))
    }

    fn read_wing(&self, catalog: &Catalog) -> BTreeMap<String, Variants> {
        let palettes = self.palettes(catalog);
        let mut pending: Vec<_> = self
            .wing
            .iter()
            .filter_map(|(id, list)| Some((id.clone(), read_all(list, rooms::read)?)))
            .collect();
        let mut wing = BTreeMap::<String, Variants>::new();
        for _ in 0..MAX_DEPTH {
            let lookup = |id: &str| wing.get(id).or_else(|| self.chunk(catalog, id));
            let (ready, next): (Vec<_>, Vec<_>) = pending.into_iter().partition(|(_, list)| {
                list.iter()
                    .all(|(t, _)| t.supported(Known::at_load(catalog), &lookup, palettes))
            });
            if ready.is_empty() {
                break;
            }
            wing.extend(ready.into_iter().map(|(id, list)| {
                let list = Weighted::from_counts(list).expect("positive chunk weights");
                (id, list)
            }));
            pending = next;
        }
        wing
    }
}

impl Palettes {
    /// Skip a palette without a projection. An earlier one of that id remains.
    fn read(&self, catalog: &Catalog, ruled: bool) -> (BTreeMap<String, Palette>, Wave28Keys) {
        let mut result = BTreeMap::new();
        let mut wave28 = Wave28Keys::new();
        for body in &self.records {
            let mut value = body.value();
            let keys = if ruled {
                crate::mapgen::library::redirect_palette_rooms(&mut value)
            } else {
                BTreeSet::new()
            };
            let Some(fixtures) =
                start::project(&mut value, ruled).filter(|f| f.coordinates.is_empty())
            else {
                continue;
            };
            if let Ok(palette) = serde_json::from_value::<NamedPalette>(value) {
                let (id, mut palette) = palette.into_parts();
                palette.fixtures = fixtures.symbols;
                palette.removals = fixtures.removals;
                palette.placed = fixtures.placed.symbols;
                if keys.is_empty() {
                    wave28.remove(&id);
                } else {
                    wave28.insert(id.clone(), keys);
                }
                result.insert(id, palette);
            }
        }
        result.retain(|_, palette: &mut Palette| palette.validate(Known::at_load(catalog)).is_ok());
        wave28.retain(|id, _| result.contains_key(id));
        (result, wave28)
    }
}
