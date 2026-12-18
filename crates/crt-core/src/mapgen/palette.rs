//! The terrain and furniture projection of a BN palette.
//! Palettes are layered in declaration order. A null placement is a no-op.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::weights::{Selection, Weighted};
use crate::{random::Random, Catalog, Cell, Definition};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layer {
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

#[derive(Debug, Deserialize)]
struct Mapping {
    terrain: Option<Rule>,
    furniture: Option<Rule>,
}

/// Non-map layers (items, monsters, traps, etc.) are outside this projection.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Palette {
    palettes: Vec<Selection>,
    parameters: BTreeMap<String, Parameter>,
    terrain: BTreeMap<String, Rule>,
    furniture: BTreeMap<String, Rule>,
    mapping: BTreeMap<String, Mapping>,
}

#[derive(Deserialize)]
pub(crate) struct NamedPalette {
    pub id: String,
    #[serde(flatten)]
    pub palette: Palette,
}

pub(super) fn check_key(key: &str) -> Result<()> {
    ensure!(
        key.graphemes(true).count() == 1 && key.width() == 1 && !key.chars().any(char::is_control),
        "expected a single one-column map key, got {key:?}"
    );
    Ok(())
}

impl Palette {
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

    fn validate(&self, catalog: &Catalog) -> Result<()> {
        for (name, param) in &self.parameters {
            if let Some(layer) = param.layer() {
                for id in param.default.values() {
                    layer
                        .lookup(catalog, id)
                        .with_context(|| format!("parameter {name}"))?;
                }
            }
        }
        for (key, layer, rule) in self.rules() {
            check_key(key)?;
            for tile in rule.tiles() {
                tile.validate(layer, catalog)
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
    let mut complete = BTreeSet::new();
    let mut visiting = BTreeSet::new();
    for (name, palette) in &catalog.palettes {
        palette
            .validate(catalog)
            .with_context(|| format!("palette {name}"))?;
        let mut pending = vec![(name, false)];
        while let Some((id, exit)) = pending.pop() {
            if exit {
                visiting.remove(id);
                complete.insert(id);
            } else if !complete.contains(id) {
                ensure!(visiting.insert(id), "palette cycle involving {id}");
                let entry = catalog
                    .palettes
                    .get(id)
                    .with_context(|| format!("unknown palette {id} included by {name}"))?;
                pending.push((id, true));
                pending.extend(
                    entry
                        .palettes
                        .iter()
                        .flat_map(Selection::values)
                        .map(|id| (id, false)),
                );
            }
        }
    }
    Ok(())
}

#[derive(Default)]
struct Layers<'a> {
    terrain: Vec<&'a Rule>,
    furniture: Vec<&'a Rule>,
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
        self.validate(catalog)?;
        let mut out = Placements::default();
        let mut pending = vec![(self, false)];
        while let Some((palette, exit)) = pending.pop() {
            if !exit {
                pending.push((palette, true));
                let start = pending.len();
                for selection in &palette.palettes {
                    let id = selection.pick(rng);
                    pending.push((&catalog.palettes[id], false));
                }
                pending[start..].reverse();
                continue;
            }
            for (name, param) in &palette.parameters {
                out.args
                    .insert(name, (param.default.pick(rng), param.layer()));
            }
            for (key, layer, rule) in palette.rules() {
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
    pub fn cell<'a>(
        &self,
        catalog: &'a Catalog,
        key: &str,
        fill: Option<&'a Definition>,
        rng: &mut Random,
    ) -> Result<Cell<'a>> {
        let mut terrain = fill;
        let mut furniture = None;
        if let Some(layers) = self.keys.get(key) {
            for rule in &layers.terrain {
                let id = rule.pick(rng).id(&self.args, Layer::Terrain)?;
                terrain = Layer::Terrain.lookup(catalog, id)?.or(terrain);
            }
            for rule in &layers.furniture {
                let id = rule.pick(rng).id(&self.args, Layer::Furniture)?;
                furniture = Layer::Furniture.lookup(catalog, id)?.or(furniture);
            }
        }
        let Some(terrain) = terrain else {
            bail!("undefined terrain for {key:?}")
        };
        Ok(Cell { terrain, furniture })
    }
}
