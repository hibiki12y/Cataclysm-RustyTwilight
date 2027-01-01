//! BN palette layers for terrain, furniture and item and monster placements.
//! Palettes are layered in declaration order. A null placement is a no-op.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use serde_json::Value;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::annotations::Placed;
use super::known::Known;
use super::nested::Nest;
use super::start::Fixture;
use super::weights::{Selection, Weighted};
use super::{ItemPlacement, MonsterPlacement, Piece, SpawnKind, SpawnRule};
use crate::{random::Random, Catalog, Cell, Definition};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Layer {
    Terrain,
    Furniture,
}

impl Layer {
    fn lookup<'a>(self, catalog: &'a Catalog, id: &str) -> Result<Option<&'a Definition>> {
        match (self, id) {
            (Self::Terrain, "t_null") | (Self::Furniture, "f_null") => Ok(None),
            (Self::Terrain, _) => catalog
                .terrain(id)
                .map(Some)
                .with_context(|| format!("unknown terrain {id}")),
            (Self::Furniture, _) => catalog
                .furniture(id)
                .map(Some)
                .with_context(|| format!("unknown furniture {id}")),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Param {
    param: String,
    fallback: Option<String>,
}

type Arguments<'a> = BTreeMap<&'a str, (&'a str, Option<Layer>)>;

impl Param {
    fn value<'a>(&'a self, args: &Arguments<'a>, layer: Option<Layer>) -> Result<&'a str> {
        if let Some(&(value, kind)) = args.get(self.param.as_str()) {
            ensure!(
                layer.is_none() || layer == kind,
                "wrong type for parameter {}",
                self.param
            );
            return Ok(value);
        }
        self.fallback
            .as_deref()
            .with_context(|| format!("missing parameter {}", self.param))
    }
}

#[derive(Debug, Deserialize)]
struct Parameter {
    #[serde(rename = "type")]
    kind: String,
    default: Selection,
}

impl Parameter {
    fn layer(&self) -> Option<Layer> {
        match self.kind.as_str() {
            "ter_str_id" => Some(Layer::Terrain),
            "furn_str_id" => Some(Layer::Furniture),
            _ => None,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Tile {
    Id(String),
    Terrain {
        ter: String,
        #[serde(rename = "palette")]
        _paint: Option<String>,
    },
    Furniture {
        furn: String,
        #[serde(rename = "palette")]
        _paint: Option<String>,
    },
    Param(Param),
    Switch {
        switch: Param,
        cases: BTreeMap<String, String>,
    },
}

impl Tile {
    fn validate(&self, layer: Layer, catalog: &Catalog) -> Result<()> {
        match self {
            Self::Terrain { .. } => ensure!(layer == Layer::Terrain, "ter in furniture"),
            Self::Furniture { .. } => ensure!(layer == Layer::Furniture, "furn in terrain"),
            _ => {}
        }
        match self {
            Self::Id(id) | Self::Terrain { ter: id, .. } | Self::Furniture { furn: id, .. } => {
                layer.lookup(catalog, id)?;
            }
            Self::Param(param) => {
                if let Some(fallback) = &param.fallback {
                    layer.lookup(catalog, fallback)?;
                }
            }
            Self::Switch { cases, .. } => {
                ensure!(!cases.is_empty(), "empty switch");
                for id in cases.values() {
                    layer.lookup(catalog, id)?;
                }
            }
        }
        Ok(())
    }

    fn id<'a>(&'a self, args: &Arguments<'a>, layer: Layer) -> Result<&'a str> {
        match self {
            Self::Id(id) | Self::Terrain { ter: id, .. } | Self::Furniture { furn: id, .. } => {
                Ok(id)
            }
            Self::Param(param) => param.value(args, Some(layer)),
            Self::Switch { switch, cases } => {
                let value = switch.value(args, None)?;
                cases
                    .get(value)
                    .map(String::as_str)
                    .with_context(|| format!("unhandled case {value} for {}", switch.param))
            }
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Rule {
    One(Tile),
    Alternatives(Weighted<Tile>),
    Distribution { distribution: Weighted<Tile> },
}

impl Rule {
    fn tiles(&self) -> impl Iterator<Item = &Tile> {
        let (one, many) = match self {
            Self::One(tile) => (Some(tile), None),
            Self::Alternatives(weights)
            | Self::Distribution {
                distribution: weights,
            } => (None, Some(weights)),
        };
        one.into_iter()
            .chain(many.into_iter().flat_map(Weighted::values))
    }

    fn pick(&self, rng: &mut Random) -> &Tile {
        match self {
            Self::One(tile) => tile,
            Self::Alternatives(weights)
            | Self::Distribution {
                distribution: weights,
            } => weights.pick(rng),
        }
    }
}

/// Multiple pieces on one key run in order. An array here is not a weighted choice.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Pieces<T> {
    One(T),
    Many(Vec<T>),
}

impl<T> Pieces<T> {
    fn rules(&self) -> &[T] {
        match self {
            Self::One(rule) => std::slice::from_ref(rule),
            Self::Many(rules) => rules,
        }
    }
}

#[derive(Debug, Deserialize)]
struct Mapping {
    terrain: Option<Rule>,
    furniture: Option<Rule>,
    #[serde(default, deserialize_with = "crate::present")]
    item: Option<Pieces<SpawnRule>>,
    #[serde(default, deserialize_with = "crate::present")]
    monster: Option<Pieces<SpawnRule>>,
    #[serde(default, deserialize_with = "crate::present")]
    items: Option<Pieces<ItemPlacement>>,
    #[serde(default, deserialize_with = "crate::present")]
    monsters: Option<Pieces<MonsterPlacement>>,
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}

/// Remembers the unique `Catalog::id` that last passed validation.
#[derive(Default)]
pub(super) struct Verified(std::sync::OnceLock<u64>);

impl Verified {
    pub(super) fn matches(&self, id: u64) -> bool {
        self.0.get() == Some(&id)
    }

    pub(super) fn record(&self, id: u64) {
        let _ = self.0.set(id);
    }

    pub(super) fn clear(&mut self) {
        self.0 = std::sync::OnceLock::new();
    }
}

impl std::fmt::Debug for Verified {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Verified").field(&self.0.get()).finish()
    }
}

/// BN has separate layers for direct placements and group draws.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Palette {
    palettes: Vec<Selection>,
    parameters: BTreeMap<String, Parameter>,
    terrain: BTreeMap<String, Rule>,
    furniture: BTreeMap<String, Rule>,
    mapping: BTreeMap<String, Mapping>,
    item: BTreeMap<String, Pieces<SpawnRule>>,
    monster: BTreeMap<String, Pieces<SpawnRule>>,
    items: BTreeMap<String, Pieces<ItemPlacement>>,
    monsters: BTreeMap<String, Pieces<MonsterPlacement>>,
    /// Only the extended map index interprets these symbols. None marks an
    /// unsupported layer (e.g. a vehicle) on a key that may never be used.
    #[serde(skip)]
    overlays: BTreeMap<String, Option<Vec<Nest>>>,
    #[serde(skip)]
    pub(super) fixtures: BTreeMap<String, Vec<Fixture>>,
    /// Vehicles of the projected index. They never count against a map.
    #[serde(skip)]
    pub(super) placed: BTreeMap<String, Vec<Placed>>,
    /// Keys that clear their square first; only the maps of the new rules have them.
    #[serde(skip)]
    pub(super) removals: BTreeSet<String>,
    #[serde(skip)]
    validated: Verified,
}

#[derive(Deserialize)]
pub(crate) struct NamedPalette {
    pub id: String,
    #[serde(flatten)]
    pub palette: Palette,
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}

impl NamedPalette {
    pub(crate) fn into_parts(mut self) -> (String, Palette) {
        self.palette.overlays(self.extra);
        (self.id, self.palette)
    }
}

pub(super) fn check_key(key: &str) -> Result<()> {
    ensure!(
        key.graphemes(true).count() == 1 && key.width() == 1 && !key.chars().any(char::is_control),
        "expected a single one-column map key, got {key:?}"
    );
    Ok(())
}

impl Palette {
    /// Preserve unknown named layers per key. A map can safely use the other
    /// letters of a palette that also contains unsupported pieces.
    #[cfg(test)]
    pub(super) fn validated_for(&self, id: u64) -> bool {
        self.validated.matches(id)
    }

    pub(super) fn overlays(&mut self, extra: BTreeMap<String, Value>) {
        self.validated.clear();
        let mut add = |key: String, kind: &str, value: Value| {
            if kind.starts_with("//") {
                return;
            }
            let slot = self.overlays.entry(key).or_insert_with(|| Some(Vec::new()));
            if let Some(list) = slot {
                if kind == "nested" {
                    if let Ok(pieces) = serde_json::from_value::<Pieces<Nest>>(value) {
                        match pieces {
                            Pieces::One(nest) => list.push(nest),
                            Pieces::Many(nests) => list.extend(nests),
                        }
                        return;
                    }
                }
                *slot = None;
            }
        };
        for (key, mapping) in &mut self.mapping {
            for (kind, value) in std::mem::take(&mut mapping.extra) {
                add(key.clone(), &kind, value);
            }
        }
        for (kind, values) in extra {
            if let Value::Object(keys) = values {
                for (key, value) in keys {
                    add(key, &kind, value);
                }
            }
        }
    }

    /// Check all included palettes before admitting a map, even alternatives
    /// that the first preview seed would miss.
    pub(super) fn all_overlays<'a>(
        &'a self,
        palettes: &'a BTreeMap<String, Palette>,
    ) -> Option<BTreeMap<&'a str, Option<Vec<&'a Nest>>>> {
        let mut keys = BTreeMap::new();
        let mut pending = vec![self];
        let mut seen = BTreeSet::new();
        while let Some(palette) = pending.pop() {
            for id in palette.palettes.iter().flat_map(Selection::values) {
                if seen.insert(id) {
                    pending.push(palettes.get(id)?);
                }
            }
            for (key, rules) in &palette.overlays {
                let slot = keys.entry(key.as_str()).or_insert_with(|| Some(Vec::new()));
                if let Some(rules) = rules {
                    if let Some(out) = slot {
                        out.extend(rules);
                    }
                } else {
                    *slot = None;
                }
            }
        }
        Some(keys)
    }

    pub(super) fn uses_any(
        &self,
        palettes: &BTreeMap<String, Palette>,
        targets: &BTreeMap<String, BTreeSet<String>>,
        rows: &[String],
    ) -> bool {
        if targets.is_empty() {
            return false;
        }
        let mut pending = vec![self];
        let mut seen = BTreeSet::new();
        while let Some(palette) = pending.pop() {
            for id in palette.palettes.iter().flat_map(Selection::values) {
                if seen.insert(id) {
                    if let Some(keys) = targets.get(id) {
                        if rows
                            .iter()
                            .flat_map(|row| row.graphemes(true))
                            .any(|key| keys.contains(key))
                        {
                            return true;
                        }
                    }
                    if let Some(next) = palettes.get(id) {
                        pending.push(next);
                    }
                }
            }
        }
        false
    }

    /// CRT missions take only terrain and furniture from named BN palettes.
    pub(crate) fn clear_spawns(&mut self) {
        self.validated.clear();
        self.item.clear();
        self.monster.clear();
        self.items.clear();
        self.monsters.clear();
        for entry in self.mapping.values_mut() {
            entry.item = None;
            entry.monster = None;
            entry.items = None;
            entry.monsters = None;
        }
    }

    /// For each layer BN loads "mapping" first and the layer's own dictionary second.
    fn rules(&self) -> impl Iterator<Item = (&str, Layer, &Rule)> {
        self.mapping
            .iter()
            .flat_map(|(key, entry)| {
                [
                    (Layer::Terrain, &entry.terrain),
                    (Layer::Furniture, &entry.furniture),
                ]
                .into_iter()
                .filter_map(move |(layer, rule)| rule.as_ref().map(|r| (key.as_str(), layer, r)))
            })
            .chain(
                self.terrain
                    .iter()
                    .map(|(k, r)| (k.as_str(), Layer::Terrain, r)),
            )
            .chain(
                self.furniture
                    .iter()
                    .map(|(k, r)| (k.as_str(), Layer::Furniture, r)),
            )
    }

    fn layer<'a, T>(
        &'a self,
        mapped: fn(&Mapping) -> &Option<Pieces<T>>,
        direct: &'a BTreeMap<String, Pieces<T>>,
    ) -> impl Iterator<Item = (&'a str, &'a T)> {
        self.mapping
            .iter()
            .filter_map(move |(key, entry)| mapped(entry).as_ref().map(|r| (key, r)))
            .chain(direct)
            .flat_map(|(key, pieces)| pieces.rules().iter().map(move |r| (key.as_str(), r)))
    }

    fn spawn_rules(&self) -> impl Iterator<Item = (&str, Piece<'_>)> {
        let items = self
            .layer(|m| &m.items, &self.items)
            .map(|(k, r)| (k, Piece::Items(r)));
        let monsters = self
            .layer(|m| &m.monsters, &self.monsters)
            .map(|(k, r)| (k, Piece::Monsters(r)));
        let item = self
            .layer(|m| &m.item, &self.item)
            .map(|(k, r)| (k, Piece::Direct(SpawnKind::Item, r)));
        let monster = self
            .layer(|m| &m.monster, &self.monster)
            .map(|(k, r)| (k, Piece::Direct(SpawnKind::Monster, r)));
        items.chain(monsters).chain(item).chain(monster)
    }

    pub(super) fn validate(&self, catalog: Known) -> Result<()> {
        for (key, fixtures) in &self.fixtures {
            check_key(key)?;
            for fixture in fixtures {
                fixture.check(None, catalog)?;
            }
        }
        for (key, piece) in self.spawn_rules() {
            check_key(key)?;
            piece
                .validate(None, catalog)
                .with_context(|| format!("placement key {key:?}"))?;
        }
        for (name, param) in &self.parameters {
            if let Some(layer) = param.layer() {
                for id in param.default.values() {
                    layer
                        .lookup(&catalog, id)
                        .with_context(|| format!("parameter {name}"))?;
                }
            }
        }
        for (key, layer, rule) in self.rules() {
            check_key(key)?;
            for tile in rule.tiles() {
                tile.validate(layer, &catalog)
                    .with_context(|| format!("{layer:?} key {key:?}"))?;
            }
        }
        for id in self.palettes.iter().flat_map(Selection::values) {
            ensure!(catalog.palettes.contains_key(id), "unknown palette {id}");
        }
        Ok(())
    }
}

/// Check every edge, including branches that a given seed would never select.
pub(crate) fn validate_palettes(catalog: &Catalog) -> Result<()> {
    for (name, palette) in &catalog.palettes {
        palette
            .validate(catalog.into())
            .with_context(|| format!("palette {name}"))?;
    }
    super::check_cycles("palette", &catalog.palettes, |entry| {
        entry.palettes.iter().flat_map(Selection::values)
    })
}

#[derive(Default)]
struct Layers<'a> {
    terrain: Vec<&'a Rule>,
    furniture: Vec<&'a Rule>,
    spawns: Vec<Piece<'a>>,
    nests: Vec<&'a Nest>,
    fixtures: Vec<&'a Fixture>,
    placed: Vec<&'a Placed>,
    removes: bool,
}

#[derive(Default)]
pub(crate) struct Placements<'a> {
    keys: BTreeMap<&'a str, Layers<'a>>,
    args: Arguments<'a>,
}

impl Palette {
    /// Choose each included palette and parameter once per map, then roll alternatives per cell.
    pub(crate) fn prepare<'a>(
        &'a self,
        catalog: &'a Catalog,
        rng: &mut Random,
    ) -> Result<Placements<'a>> {
        self.prepare_layers(catalog, rng, None)
    }

    pub(super) fn prepare_layers<'a>(
        &'a self,
        catalog: &'a Catalog,
        rng: &mut Random,
        extended: Option<&'a BTreeMap<String, Palette>>,
    ) -> Result<Placements<'a>> {
        if extended.is_none() {
            if !self.validated.matches(catalog.id) {
                self.validate(catalog.into())?;
                self.validated.record(catalog.id);
            }
        } else {
            self.validate(catalog.into())?;
        }
        let mut out = Placements::default();
        let mut pending = vec![(self, false)];
        // Acyclic palettes can still double the amount of work at each level by including
        // the same child twice. Bound both the pending stack and the flattened rules.
        let mut remaining = usize::from(u16::MAX);
        let mut reserve = |n| -> Result<()> {
            remaining = remaining
                .checked_sub(n)
                .context("palette expansion too large")?;
            Ok(())
        };
        while let Some((palette, exit)) = pending.pop() {
            if !exit {
                reserve(palette.palettes.len())?;
                pending.push((palette, true));
                let start = pending.len();
                for selection in &palette.palettes {
                    let id = selection.pick(rng);
                    let palette = extended
                        .unwrap_or(&catalog.palettes)
                        .get(id)
                        .with_context(|| format!("missing palette {id}"))?;
                    pending.push((palette, false));
                }
                pending[start..].reverse();
                continue;
            }
            reserve(palette.parameters.len())?;
            for (name, param) in &palette.parameters {
                out.args
                    .insert(name, (param.default.pick(rng), param.layer()));
            }
            if extended.is_some() {
                for (key, fixtures) in &palette.fixtures {
                    reserve(fixtures.len())?;
                    out.keys.entry(key).or_default().fixtures.extend(fixtures);
                }
                for key in &palette.removals {
                    reserve(1)?;
                    out.keys.entry(key).or_default().removes = true;
                }
                for (key, placed) in &palette.placed {
                    out.keys.entry(key).or_default().placed.extend(placed);
                }
                for (key, nests) in &palette.overlays {
                    if let Some(nests) = nests {
                        reserve(nests.len())?;
                        out.keys.entry(key).or_default().nests.extend(nests);
                    }
                }
            }
            for (key, piece) in palette.spawn_rules() {
                reserve(1)?;
                out.keys.entry(key).or_default().spawns.push(piece);
            }
            for (key, layer, rule) in palette.rules() {
                reserve(1)?;
                let layers = out.keys.entry(key).or_default();
                match layer {
                    Layer::Terrain => layers.terrain.push(rule),
                    Layer::Furniture => layers.furniture.push(rule),
                }
            }
        }
        Ok(out)
    }
}

impl Placements<'_> {
    pub(super) fn fixtures(&self, key: &str) -> &[&Fixture] {
        self.keys
            .get(key)
            .map_or(&[], |layers| layers.fixtures.as_slice())
    }

    pub(super) fn removes(&self, key: &str) -> bool {
        self.keys.get(key).is_some_and(|layers| layers.removes)
    }

    pub(super) fn paints_terrain(&self, key: &str) -> bool {
        self.keys
            .get(key)
            .is_some_and(|layers| !layers.terrain.is_empty())
    }

    pub(super) fn placed(&self, key: &str) -> &[&Placed] {
        self.keys
            .get(key)
            .map_or(&[], |layers| layers.placed.as_slice())
    }

    pub(super) fn nests(&self, key: &str) -> &[&Nest] {
        self.keys
            .get(key)
            .map_or(&[], |layers| layers.nests.as_slice())
    }

    pub(super) fn pieces(&self, key: &str) -> &[Piece<'_>] {
        self.keys
            .get(key)
            .map_or(&[], |layers| layers.spawns.as_slice())
    }

    pub fn cell<'a>(
        &self,
        catalog: &'a Catalog,
        key: &str,
        fill: Option<&'a Definition>,
        rng: &mut Random,
    ) -> Result<Cell<'a>> {
        let mut terrain = fill;
        let mut furniture = None;
        self.paint_terrain(catalog, key, &mut terrain, &mut furniture, rng)?;
        self.paint_furniture(catalog, key, &mut furniture, rng)?;
        let Some(terrain) = terrain else {
            bail!("undefined terrain for {key:?}")
        };
        Ok(Cell { terrain, furniture })
    }

    /// An omitted or null layer leaves the underlying square intact.
    pub(super) fn paint_terrain<'a>(
        &self,
        catalog: &'a Catalog,
        key: &str,
        terrain: &mut Option<&'a Definition>,
        furniture: &mut Option<&'a Definition>,
        rng: &mut Random,
    ) -> Result<()> {
        if let Some(layers) = self.keys.get(key) {
            for rule in &layers.terrain {
                let id = rule.pick(rng).id(&self.args, Layer::Terrain)?;
                if let Some(tile) = Layer::Terrain.lookup(catalog, id)? {
                    if tile.flags.contains("WALL") {
                        *furniture = None;
                    }
                    *terrain = Some(tile);
                }
            }
        }
        Ok(())
    }

    pub(super) fn paint_furniture<'a>(
        &self,
        catalog: &'a Catalog,
        key: &str,
        furniture: &mut Option<&'a Definition>,
        rng: &mut Random,
    ) -> Result<()> {
        if let Some(layers) = self.keys.get(key) {
            for rule in &layers.furniture {
                let id = rule.pick(rng).id(&self.args, Layer::Furniture)?;
                *furniture = Layer::Furniture.lookup(catalog, id)?.or(*furniture);
            }
        }
        Ok(())
    }
}
