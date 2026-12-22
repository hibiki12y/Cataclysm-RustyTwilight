//! BN vehicle parts, directional shapes, assembly lists and mapgen groups.
mod assembly;
use crate::{
    catalog::{
        self,
        optional::{self, Layers, Selection},
        records::Record,
    },
    fingerprint::Fingerprint,
};
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::Arc,
};

/// Only few members of the frequent mapgen, ammunition and construction
/// records concern vehicles.
pub(crate) const RECORDS: Selection<Row> = Selection {
    kinds: KINDS,
    project,
    whole: Row::Other,
};

/// A record that this catalog reads.
pub(crate) enum Row {
    /// A vehicle in the usual form, with a list of its parts.
    Vehicle(String, VehiclePrototype),
    Other(Value),
}

fn project(row: Record<'_>) -> Result<Option<Row>> {
    let value = match row.kind() {
        "mapgen" => {
            if row.get("om_terrain").is_none() {
                return Ok(None);
            }
            let mut map =
                row.pick(|key| matches!(key, "type" | "weight" | "disabled" | "om_terrain"))?;
            if row.inner("place_vehicles").is_some() {
                map["object"] = row.pick_inner(|key| key == "place_vehicles")?;
            }
            map
        }
        "AMMO" => {
            if row.get("fuel").is_none() {
                return Ok(None);
            }
            row.pick(|key| matches!(key, "type" | "id" | "ident" | "abstract" | "fuel"))?
        }
        "construction" if row.get("vehicle_start") != Some("true") => return Ok(None),
        "vehicle" => {
            if let Some((id, vehicle)) = assembly::read(row) {
                return Ok(Some(Row::Vehicle(id, vehicle)));
            }
            row.value()?
        }
        _ => row.value()?,
    };
    Ok(Some(Row::Other(value)))
}

const KINDS: &[&str] = &[
    "vehicle_part",
    "vehicle",
    "vehicle_group",
    "mapgen",
    "AMMO",
    "construction",
];

#[derive(Clone, Debug, Serialize)]
pub struct PartDefinition {
    pub item: String,
    pub location: String,
    pub symbol: char,
    pub durability: u16,
    // Independently fingerprinted in campaigns with wheel hazards.
    #[serde(skip)]
    pub bash_resist: u16,
    #[serde(skip)]
    pub bullet_resist: u16,
    pub flags: BTreeSet<String>,
    pub size_ml: u64,
    /// Included in the assembly rules fingerprint, separately from v31.
    #[serde(skip)]
    pub folded_ml: u64,
    pub power: i32,
    pub epower: i32,
    pub consumption: u32,
    pub fuels: Vec<String>,
    pub requirements: Value,
}

#[derive(Clone, Debug, Serialize)]
pub struct Mount {
    pub part: String,
    pub offset: [i16; 2],
    pub fuel: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct VehiclePrototype {
    pub name: String,
    pub parts: Vec<Mount>,
}

impl VehiclePrototype {
    fn check(&self, rules: &Rules) -> Result<()> {
        for (index, Mount { part, .. }) in self.parts.iter().enumerate() {
            ensure!(
                rules.parts.contains_key(part),
                "unknown vehicle part {part}"
            );
            ensure!(index < super::MAX_PARTS, "too many vehicle parts");
        }
        Ok(())
    }
}

#[derive(Debug, Serialize, Default)]
pub(super) struct Rules {
    pub parts: BTreeMap<String, PartDefinition>,
    pub prototypes: BTreeMap<String, VehiclePrototype>,
    pub groups: BTreeMap<String, Vec<(String, u32)>>,
    pub placements: BTreeMap<String, Vec<super::place::Variant>>,
    pub fuel_j: BTreeMap<String, u32>,
    #[serde(skip)]
    pub start: Option<Value>,
    #[serde(skip)]
    pub hash: u64,
}

#[derive(Clone, Debug)]
pub struct VehicleCatalog(pub(super) Arc<Rules>);

fn text(v: &Value) -> &str {
    v.as_str()
        .or_else(|| v["str"].as_str())
        .or_else(|| v["str_sp"].as_str())
        .unwrap_or_default()
}
fn apply_edits(row: &mut Value) -> Result<()> {
    let mut flags = BTreeSet::new();
    for (v, remove) in [
        (&row["flags"], false),
        (&row["extend"]["flags"], false),
        (&row["delete"]["flags"], true),
    ] {
        if !v.is_null() {
            for flag in catalog::string_set(v)? {
                if remove {
                    flags.remove(&flag);
                } else {
                    flags.insert(flag);
                }
            }
        }
    }
    row["flags"] = json!(flags);
    for field in ["size", "durability", "epower"] {
        if let Some(factor) = row["proportional"][field].as_f64() {
            ensure!(
                factor.is_finite() && factor > 0.0,
                "invalid vehicle multiplier"
            );
            let n = if field == "size" {
                catalog::volume_ml(&row[field])
            } else {
                row[field].as_i64()
            }
            .context("missing scaled field")?;
            let scaled = (n as f64 * factor) as i64;
            row[field] = if field == "size" {
                json!(format!("{scaled} ml"))
            } else {
                json!(scaled)
            };
        }
    }
    Ok(())
}
fn inherit(parent: &Value, child: &mut Value) -> Result<()> {
    let mut base = parent.clone();
    let object = base
        .as_object_mut()
        .context("invalid vehicle part parent")?;
    for key in ["shapes", "extend", "delete", "proportional"] {
        object.remove(key);
    }
    for work in ["install", "removal", "repair"] {
        if let Some(rule) = base["requirements"].get(work) {
            let target = &mut child["requirements"][work];
            if target.is_null() {
                *target = rule.clone();
            } else {
                optional::fill_missing(rule, target)?;
            }
        }
    }
    optional::fill_missing(&base, child)?;
    apply_edits(child)
}

fn read_part(row: &Value) -> Result<PartDefinition> {
    let mut fuels = match row.get("fuel_options") {
        Some(values) => serde_json::from_value(values.clone())?,
        None => Vec::new(),
    };
    if let Some(fuel) = row["fuel_type"].as_str() {
        if !fuels.iter().any(|v| v == fuel) {
            fuels.insert(0, fuel.to_owned());
        }
    }
    // BN derives FOLDABLE after applying parent data and flag edits. The
    // generated directional variants must inherit the resolved flag too.
    let mut flags = catalog::string_set(&row["flags"])?;
    let mut folded_ml = 0;
    if let Some(value) = row.get("folded_volume") {
        let ml = catalog::volume_ml(value).context("invalid folded vehicle volume")?;
        ensure!(ml >= 0, "negative folded vehicle volume");
        if ml > 0 {
            flags.insert("FOLDABLE".to_owned());
            folded_ml = ml as u64;
        }
    }
    let size_ml = match row.get("size") {
        None => 0,
        Some(v) => u64::try_from(catalog::volume_ml(v).context("invalid vehicle volume")?)?,
    };
    let integer = |key: &str| -> Result<i32> {
        Ok(serde_json::from_value(
            row.get(key).cloned().unwrap_or(json!(0)),
        )?)
    };
    let durability = u16::try_from(integer("durability")?)?;
    ensure!(durability > 0, "missing part durability");
    let protection = |kind: &str| -> Result<u16> {
        let rule = &row["damage_reduction"];
        let Some(value) = rule.get(kind).or_else(|| rule.get("all")) else {
            return Ok(0);
        };
        Ok(u16::try_from(
            value.as_u64().context("invalid vehicle resistance")?,
        )?)
    };
    Ok(PartDefinition {
        bash_resist: protection("bash")?,
        bullet_resist: protection("bullet")?,
        item: row["item"].as_str().context("missing part item")?.into(),
        location: text(&row["location"]).into(),
        symbol: text(&row["symbol"]).chars().next().unwrap_or('#'),
        flags,
        size_ml,
        folded_ml,
        durability,
        fuels,
        power: integer("power")?,
        epower: integer("epower")?,
        consumption: u32::try_from(integer("energy_consumption")?)?,
        requirements: row["requirements"].clone(),
    })
}

fn prototype(row: &Value, rules: &Rules) -> Result<VehiclePrototype> {
    let mut parts = vec![];
    let mut add = |offset: [i16; 2], entry: &Value| -> Result<()> {
        let part = entry
            .as_str()
            .or_else(|| entry["part"].as_str())
            .context("missing vehicle mount")?;
        ensure!(
            rules.parts.contains_key(part),
            "unknown vehicle part {part}"
        );
        parts.push(Mount {
            part: part.into(),
            offset,
            fuel: entry["fuel"].as_str().map(str::to_owned),
        });
        ensure!(parts.len() <= super::MAX_PARTS, "too many vehicle parts");
        Ok(())
    };
    if let Some(palette) = row["palette"].as_object() {
        let origin = &row["blueprint_origin"];
        for (y, line) in row["blueprint"]
            .as_array()
            .context("missing vehicle blueprint")?
            .iter()
            .enumerate()
        {
            for (x, ch) in line
                .as_str()
                .context("invalid blueprint")?
                .chars()
                .enumerate()
            {
                if let Some(entries) = palette.get(&ch.to_string()) {
                    let offset = [
                        x as i64 - origin["x"].as_i64().unwrap_or(0),
                        y as i64 - origin["y"].as_i64().unwrap_or(0),
                    ];
                    for entry in entries.as_array().context("invalid vehicle palette")? {
                        add([offset[0].try_into()?, offset[1].try_into()?], entry)?;
                    }
                }
            }
        }
    }
    for tile in row["parts"].as_array().into_iter().flatten() {
        let offset = [
            serde_json::from_value(tile["x"].clone())?,
            serde_json::from_value(tile["y"].clone())?,
        ];
        for part in tile["parts"]
            .as_array()
            .map_or(std::slice::from_ref(tile), Vec::as_slice)
        {
            add(offset, part)?;
        }
    }
    Ok(VehiclePrototype {
        name: text(&row["name"]).into(),
        parts,
    })
}

impl VehicleCatalog {
    pub(crate) fn load_layers(data: Layers) -> Result<Self> {
        let (rows, base_len) = data.rows_and_base_len(&RECORDS)?;
        Self::build_with_overlays(rows, base_len)
    }
    pub fn load(root: &Path) -> Result<Self> {
        Self::build(optional::load(root, &RECORDS)?)
    }
    pub fn from_json(text: &str) -> Result<Self> {
        let rows = optional::parse(text, KINDS)?;
        Self::build(rows.into_iter().map(Row::Other).collect())
    }
    pub fn parts(&self) -> &BTreeMap<String, PartDefinition> {
        &self.0.parts
    }
    pub fn prototypes(&self) -> &BTreeMap<String, VehiclePrototype> {
        &self.0.prototypes
    }
    pub fn groups(&self) -> &BTreeMap<String, Vec<(String, u32)>> {
        &self.0.groups
    }
    fn build(rows: Vec<Row>) -> Result<Self> {
        let n = rows.len();
        Self::build_with_overlays(rows, n)
    }
    fn build_with_overlays(rows: Vec<Row>, base_len: usize) -> Result<Self> {
        let mut rules = Rules::default();
        let mut raw = BTreeMap::new();
        let mut prototypes = vec![];
        for (index, row) in rows.into_iter().enumerate() {
            let overlay = index >= base_len;
            let mut row = match row {
                Row::Vehicle(id, vehicle) => {
                    prototypes.push((id, Ok(vehicle), overlay));
                    continue;
                }
                Row::Other(row) => row,
            };
            if row["type"] == "construction" {
                if row["vehicle_start"] == true && row["post_special"] == "done_vehicle" {
                    ensure!(
                        rules.start.replace(row).is_none() || overlay,
                        "duplicate vehicle construction"
                    );
                }
                continue;
            }
            if row["type"] == "mapgen" {
                super::place::read(&mut rules, &row)?;
                continue;
            }
            let id = optional::id(&row)?.to_owned();
            match row["type"].as_str() {
                Some("vehicle_part") => {
                    if row.get("copy-from").is_none() {
                        apply_edits(&mut row)?;
                    }
                    ensure!(overlay || !raw.contains_key(&id), "duplicate vehicle part");
                    optional::insert_revision(&mut raw, id, row)?;
                }
                Some("vehicle") => prototypes.push((id, Err(row), overlay)),
                Some("vehicle_group") => {
                    rules
                        .groups
                        .insert(id, serde_json::from_value(row["vehicles"].take())?);
                }
                Some("AMMO") => {
                    if let Some(energy) = row["fuel"]["energy"].as_f64() {
                        let joules = (energy * 1000.).round() as u32;
                        ensure!(joules > 0, "invalid fuel energy");
                        rules.fuel_j.insert(id, joules);
                    }
                }
                _ => {}
            }
        }
        for (id, row) in optional::inherit(raw, inherit)? {
            if row.get("abstract").is_some() && row.get("shapes").is_none() {
                continue;
            }
            let def = read_part(&row).with_context(|| format!("vehicle part {id}"))?;
            for shape in row["shapes"].as_array().into_iter().flatten() {
                let mut variant = def.clone();
                variant.symbol = text(&shape["symbol"])
                    .chars()
                    .next()
                    .context("invalid shape")?;
                let name = format!(
                    "{id}_{}",
                    shape["direction"].as_str().context("invalid direction")?
                );
                ensure!(
                    rules.parts.insert(name, variant).is_none(),
                    "duplicate vehicle shape"
                );
            }
            if row.get("abstract").is_none() {
                ensure!(
                    rules.parts.insert(id, def).is_none(),
                    "duplicate vehicle part"
                );
            }
        }
        for (id, row, overlay) in prototypes {
            let p = match row {
                Ok(vehicle) => vehicle.check(&rules).map(|()| vehicle),
                Err(row) => prototype(&row, &rules),
            }
            .with_context(|| format!("vehicle {id}"))?;
            ensure!(
                rules.prototypes.insert(id, p).is_none() || overlay,
                "duplicate vehicle"
            );
        }
        for (id, group) in &rules.groups {
            ensure!(
                !group.is_empty()
                    && group
                        .iter()
                        .all(|(id, w)| *w > 0 && rules.prototypes.contains_key(id)),
                "invalid vehicle group {id}"
            );
        }
        let mut hash = Fingerprint::new();
        hash.record(&rules)?;
        rules.hash = hash.finish();
        Ok(Self(Arc::new(rules)))
    }
}
