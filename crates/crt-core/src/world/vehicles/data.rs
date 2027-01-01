//! BN vehicle parts, directional shapes, assembly lists and mapgen groups.
mod assembly;
mod decks;
use crate::{
    catalog::{
        self,
        optional::{self, Layers, Selection},
        records::Record,
    },
    fingerprint::Fingerprint,
    DamageType,
};
use anyhow::{ensure, Context, Result};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{Arc, OnceLock},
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

/// The BN fields of a row that no rule above reads. They stay out of the
/// catalog fingerprint, so reading one never changes an older campaign. A
/// system names what it uses in `reads` and so binds it to its own games.
#[derive(Clone, Debug, Default)]
pub struct Extra(BTreeMap<String, Value>);

impl Extra {
    fn of(row: &Value, read: &[&str]) -> Self {
        let fields = row.as_object().into_iter().flatten();
        Self(
            fields
                .filter(|(name, _)| !name.starts_with("//") && !read.contains(&name.as_str()))
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect(),
        )
    }

    /// Read one field, after inheritance. `None` if the row has none.
    pub fn get<T: DeserializeOwned>(&self, name: &str) -> Result<Option<T>> {
        self.0
            .get(name)
            .map(T::deserialize)
            .transpose()
            .with_context(|| format!("vehicle field {name}"))
    }

    fn pick<'a>(&'a self, names: &'a [&str]) -> Vec<Option<&'a Value>> {
        names.iter().map(|&name| self.0.get(name)).collect()
    }
}

/// What `optional::inherit`, `apply_edits`, `read_part` and `prototype` use
/// up. `damage_reduction` is not here, because only two of its kinds have a
/// field of their own.
const PART_FIELDS: &[&str] = &[
    "type",
    "id",
    "abstract",
    "copy-from",
    "extend",
    "delete",
    "proportional",
    "shapes",
    "item",
    "location",
    "symbol",
    "durability",
    "flags",
    "size",
    "folded_volume",
    "power",
    "epower",
    "energy_consumption",
    "fuel_type",
    "fuel_options",
    "requirements",
];
const MODEL_FIELDS: &[&str] = &[
    "type",
    "id",
    "name",
    "parts",
    "palette",
    "blueprint",
    "blueprint_origin",
];
const MOUNT_FIELDS: &[&str] = &["x", "y", "z", "part", "parts", "fuel"];

#[derive(Clone, Debug, Serialize)]
pub struct PartDefinition {
    #[serde(skip)]
    pub(super) id: u16,
    #[serde(skip)]
    pub(super) location_rank: u8,
    pub item: String,
    pub location: String,
    pub symbol: char,
    #[serde(skip)]
    pub(super) broken_symbol: char,
    /// A BN color name.
    #[serde(skip)]
    pub(super) color: String,
    /// The tiles that stand in for `vp_<id>`, from BN `looks_like`.
    #[serde(skip)]
    pub(super) looks: Vec<String>,
    pub durability: u16,
    /// Comfort and floor insulation (2 m°C per unit). Invalid mod values
    /// matter only in campaigns which have enabled vehicle bedding.
    #[serde(skip)]
    pub(super) bedding: Option<(i32, i32)>,
    // Independently fingerprinted in campaigns with wheel hazards.
    #[serde(skip)]
    pub bash_resist: u16,
    #[serde(skip)]
    pub bullet_resist: u16,
    /// A blast takes a rotor before other parts.
    #[serde(skip)]
    pub(crate) rotor_diameter: u16,
    pub flags: BTreeSet<String>,
    #[serde(skip)]
    pub(crate) flag_bits: catalog::flags::PartFlags,
    pub size_ml: u64,
    /// Included in the assembly rules fingerprint, separately from v31.
    #[serde(skip)]
    pub folded_ml: u64,
    pub power: i32,
    pub epower: i32,
    pub consumption: u32,
    pub fuels: Vec<String>,
    pub requirements: Value,
    #[serde(skip)]
    pub extra: Extra,
}

impl PartDefinition {
    /// Explicit BN display name and optional gettext context from JSON `name`,
    /// if declared on the vehicle part itself (otherwise BN uses `self.item`).
    pub fn display_name(&self) -> Option<(&str, Option<&str>)> {
        let raw = self.extra.0.get("name")?;
        let text = raw
            .as_str()
            .or_else(|| raw["str"].as_str())
            .or_else(|| raw["str_sp"].as_str())
            .filter(|s| !s.is_empty())?;
        Some((text, raw["ctxt"].as_str()))
    }
    /// Explicit BN description from JSON `description`, if declared on the part.
    pub fn description(&self) -> Option<&str> {
        let raw = self.extra.0.get("description")?;
        raw.as_str()
            .or_else(|| raw["str"].as_str())
            .filter(|s| !s.is_empty())
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Mount {
    pub part: String,
    pub offset: [i16; 2],
    pub fuel: Option<String>,
    #[serde(skip)]
    pub extra: Extra,
}

#[derive(Clone, Debug, Serialize)]
pub struct VehiclePrototype {
    pub name: String,
    /// The lowest deck.
    pub parts: Vec<Mount>,
    /// The decks above it, from the bottom up.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub decks: Vec<Vec<Mount>>,
    /// The height in the data of the lowest deck.
    #[serde(skip)]
    pub(super) lowest: i8,
    #[serde(skip)]
    pub extra: Extra,
}

impl VehiclePrototype {
    fn check(&self, rules: &Rules) -> Result<()> {
        let mounts = self.parts.iter().chain(self.decks.iter().flatten());
        for (index, Mount { part, .. }) in mounts.enumerate() {
            ensure!(
                rules.parts.contains_key(part),
                "unknown vehicle part {part}"
            );
            ensure!(index < super::MAX_PARTS, "too many vehicle parts");
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Default)]
pub(super) struct Rules {
    pub parts: BTreeMap<String, PartDefinition>,
    pub prototypes: BTreeMap<String, VehiclePrototype>,
    pub groups: BTreeMap<String, Vec<(String, u32)>>,
    pub placements: BTreeMap<String, Vec<super::place::Variant>>,
    pub fuel_j: BTreeMap<String, u32>,
    #[serde(skip)]
    pub parts_vec: Vec<PartDefinition>,
    #[serde(skip)]
    pub part_ids: BTreeMap<String, u16>,
    #[serde(skip)]
    pub start: Option<Value>,
    #[serde(skip)]
    pub hash: u64,
    /// The one vehicle of a group that is left without the tall ones.
    #[serde(skip)]
    lone: BTreeMap<String, String>,
    /// See [`VehicleCatalog::of_wave`].
    #[serde(skip)]
    flat: OnceLock<Option<VehicleCatalog>>,
}

#[derive(Clone, Debug)]
pub struct VehicleCatalog(pub(super) Arc<Rules>);

fn text(v: &Value) -> &str {
    v.as_str()
        .or_else(|| v["str"].as_str())
        .or_else(|| v["str_sp"].as_str())
        .unwrap_or_default()
}

pub(super) const BEDDING: [&str; 2] = ["comfort", "floor_bedding_warmth"];

/// Like BN assign(int), apply each modifier to the parent's value once.
/// Leave bad values for the wave that uses them to reject.
fn resolve_bedding(parent: &Value, row: &mut Value) {
    for key in BEDDING {
        let base = || parent.get(key).map_or(Some(0), Value::as_i64);
        if let Some(delta) = row["relative"].get(key) {
            row[key] = json!(base().and_then(|n| n.checked_add(delta.as_i64()?)));
        } else if let Some(scale) = row["proportional"].get(key) {
            row[key] = json!(base().and_then(|n| {
                let scale = scale.as_f64()?;
                (scale > 0.0 && scale != 1.0).then_some((n as f64 * scale) as i64)
            }));
        }
    }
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
    // Scale what no rule reads yet as well, but leave a field alone that an
    // older rule reads without its multiplier.
    let scaled = row["proportional"].as_object().cloned();
    for (field, factor) in scaled.into_iter().flatten() {
        if let (false, Some(factor), Some(n)) = (
            PART_FIELDS.contains(&field.as_str()) || BEDDING.contains(&field.as_str()),
            factor.as_f64(),
            row[&field].as_f64(),
        ) {
            row[&field] = if row[&field].is_f64() {
                json!(n * factor)
            } else {
                json!((n * factor) as i64)
            };
        }
    }
    Ok(())
}
fn inherit(parent: &Value, child: &mut Value) -> Result<()> {
    resolve_bedding(parent, child);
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
    // BN: a copy looks like its parent, unless that is abstract and names
    // another look itself.
    if child.get("looks_like").is_none()
        && (parent.get("abstract").is_none() || parent.get("looks_like").is_none())
    {
        child["looks_like"] = child["copy-from"].clone();
    }
    optional::fill_missing(&base, child)?;
    apply_edits(child)
}

/// Where BN's search for a missing tile stops.
const LOOK_JUMPS: usize = 10;

/// Follow `looks_like` from part to part, as BN `find_tile_looks_like` does.
/// The last name may be furniture or terrain.
fn resolve_looks(parts: &mut BTreeMap<String, PartDefinition>) {
    let next: BTreeMap<_, _> = parts
        .iter()
        .map(|(id, def)| (id.clone(), def.looks.first().cloned()))
        .collect();
    for (id, def) in parts {
        def.looks.clear();
        let mut look = next[id].as_ref();
        while let Some(name) = look.filter(|_| def.looks.len() < LOOK_JUMPS) {
            let tile = format!("vp_{name}");
            if name == id || def.looks.contains(&tile) {
                break;
            }
            def.looks.push(tile);
            look = match next.get(name) {
                Some(further) => further.as_ref(),
                None => {
                    def.looks.push(name.clone());
                    None
                }
            };
        }
    }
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
        id: 0,
        location_rank: location_rank(text(&row["location"])),
        bash_resist: protection("bash")?,
        rotor_diameter: u16::try_from(integer("rotor_diameter")?)?,
        bullet_resist: protection("bullet")?,
        item: row["item"].as_str().context("missing part item")?.into(),
        location: text(&row["location"]).into(),
        symbol: text(&row["symbol"]).chars().next().unwrap_or('#'),
        broken_symbol: text(&row["broken_symbol"]).chars().next().unwrap_or('#'),
        color: text(&row["color"]).into(),
        looks: Some(text(&row["looks_like"]))
            .filter(|look| !look.is_empty())
            .map(str::to_owned)
            .into_iter()
            .collect(),
        flag_bits: catalog::flags::PartFlags::from_names(&flags),
        flags,
        size_ml,
        folded_ml,
        durability,
        bedding: integer(BEDDING[0]).ok().zip(integer(BEDDING[1]).ok()),
        fuels,
        power: integer("power")?,
        epower: integer("epower")?,
        consumption: u32::try_from(integer("energy_consumption")?)?,
        requirements: row["requirements"].clone(),
        extra: Extra::of(row, PART_FIELDS),
    })
}

impl PartDefinition {
    /// Check a vehicle part flag using the precomputed bitset for known hot flags.
    #[inline]
    pub(crate) fn has_flag(&self, flag: &str) -> bool {
        match catalog::flags::PartFlags::bit(flag) {
            0 => self.flags.contains(flag),
            mask => self.flag_bits.has(mask),
        }
    }

    /// What the part takes away from a blow of this kind. Bash and bullet
    /// keep the numbers that campaigns with wheel hazards are bound to.
    /// Everything else follows BN `load_damage_map`.
    pub fn resist(&self, kind: DamageType) -> u16 {
        let group = match kind {
            DamageType::Bash => return self.bash_resist,
            DamageType::Bullet => return self.bullet_resist,
            DamageType::True => return 0,
            DamageType::Cut | DamageType::Stab => "physical",
            _ => "non_physical",
        };
        let Some(rule) = self.extra.0.get("damage_reduction") else {
            return 0;
        };
        // BN calls it psi here and psionic in a monster attack.
        let name = match kind {
            DamageType::Psi => json!("psi"),
            _ => json!(kind),
        };
        [text(&name), group, "all"]
            .iter()
            .find_map(|&name| rule[name].as_f64())
            .map_or(0, |amount| amount as u16)
    }
}

fn prototype(row: &Value, rules: &Rules) -> Result<VehiclePrototype> {
    let mut parts = decks::Stack::default();
    let mut add = |offset: [i16; 2], z: i8, entry: &Value| -> Result<()> {
        let part = entry
            .as_str()
            .or_else(|| entry["part"].as_str())
            .context("missing vehicle mount")?;
        ensure!(
            rules.parts.contains_key(part),
            "unknown vehicle part {part}"
        );
        parts.add(
            z,
            Mount {
                part: part.into(),
                offset,
                fuel: entry["fuel"].as_str().map(str::to_owned),
                extra: Extra::of(entry, MOUNT_FIELDS),
            },
        );
        ensure!(parts.len() <= super::MAX_PARTS, "too many vehicle parts");
        Ok(())
    };
    if let Some(palette) = row["palette"].as_object() {
        let origin = &row["blueprint_origin"];
        for (z, y, line) in decks::blueprint(row)? {
            for (x, ch) in line.chars().enumerate() {
                if let Some(entries) = palette.get(&ch.to_string()) {
                    let offset = [
                        x as i64 - origin["x"].as_i64().unwrap_or(0),
                        y as i64 - origin["y"].as_i64().unwrap_or(0),
                    ];
                    for entry in entries.as_array().context("invalid vehicle palette")? {
                        add([offset[0].try_into()?, offset[1].try_into()?], z, entry)?;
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
        let z = decks::height(tile)?;
        for part in tile["parts"]
            .as_array()
            .map_or(std::slice::from_ref(tile), Vec::as_slice)
        {
            add(offset, z, part)?;
        }
    }
    parts.prototype(text(&row["name"]).into(), Extra::of(row, MODEL_FIELDS))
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
    /// Bind a game to the fields that its systems read.
    pub(super) fn record_extra(&self, hash: &mut Fingerprint, names: &[&str]) -> Result<()> {
        // A row without any of the names adds nothing, so data that lacks them
        // keeps the number that it has without the system.
        let mut record = |id: &str, extra: &Extra| {
            let values = extra.pick(names);
            if values.iter().all(Option::is_none) {
                return Ok(());
            }
            hash.record(&(id, values))
        };
        for (id, part) in self.parts() {
            record(id, &part.extra)?;
        }
        for (id, model) in self.prototypes() {
            record(id, &model.extra)?;
            for mount in model.parts.iter().chain(model.decks.iter().flatten()) {
                record(id, &mount.extra)?;
            }
        }
        Ok(())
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
                        resolve_bedding(&Value::Null, &mut row);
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
                let direction = shape["direction"].as_str().context("invalid direction")?;
                let name = format!("{id}_{direction}");
                variant.looks = match shape["looks_like"].as_str() {
                    Some(own) => vec![own.to_owned()],
                    None => def
                        .looks
                        .iter()
                        .map(|look| format!("{look}_{direction}"))
                        .collect(),
                };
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
        resolve_looks(&mut rules.parts);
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
        for (idx, (name, def)) in rules.parts.iter_mut().enumerate() {
            let id = u16::try_from(idx).context("too many vehicle part definitions")?;
            def.id = id;
            def.location_rank = location_rank(&def.location);
            rules.part_ids.insert(name.clone(), id);
            rules.parts_vec.push(def.clone());
        }
        Ok(Self(Arc::new(rules)))
    }

    #[inline]
    pub(super) fn part_id(&self, name: &str) -> Option<u16> {
        self.0.part_ids.get(name).copied()
    }

    #[inline]
    pub(super) fn part_def(&self, part: &super::VehiclePart) -> &PartDefinition {
        if let Some(id) = part.part_id.0 {
            if let Some(def) = self.0.parts_vec.get(usize::from(id)) {
                return def;
            }
        }
        &self.0.parts[&part.part]
    }
}

/// The order of the parts on one mount, from BN `vpart_info` `list_order`.
pub(super) fn location_rank(location: &str) -> u8 {
    match location {
        "structure" => 1,
        "armor" => 2,
        "on_roof" => 3,
        "roof" => 4,
        "on_cargo" => 6,
        "center" => 7,
        "engine_block" => 8,
        "fuel_source" => 9,
        "under" | "on_battery_mount" => 10,
        _ => 5,
    }
}
