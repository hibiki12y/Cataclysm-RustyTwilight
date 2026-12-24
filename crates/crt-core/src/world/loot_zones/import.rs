//! BN writes the zones of a player beside the save, not inside it.
use super::{
    data::LootCatalog, plain, BlueprintLayout, LootZone, LootZones, ZoneOptions, YOUR_FOLLOWERS,
    ZONE_NAME_LIMIT,
};
use crate::Catalog;
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::BTreeSet,
    fs,
    io::{ErrorKind, Read},
    path::Path,
};

const LIMIT: u64 = 8 * 1024 * 1024;

impl LootZones {
    /// Read `<player>.zones.json` for the save at `path`. BN writes no file
    /// for a player without zones.
    pub(in crate::world) fn beside(
        path: &Path,
        data: &Catalog,
        warnings: &mut BTreeSet<String>,
    ) -> Result<Self> {
        let file = path.with_extension("zones.json");
        let name = file.display();
        match fs::symlink_metadata(&file) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            meta => ensure!(meta?.is_file(), "unexpected BN file type at {name}"),
        }
        let mut text = String::new();
        fs::File::open(&file)?
            .take(LIMIT + 1)
            .read_to_string(&mut text)
            .with_context(|| format!("reading {name}"))?;
        ensure!(text.len() as u64 <= LIMIT, "{name} exceeds 8 MiB");
        let rows: Vec<Value> =
            serde_json::from_str(&text).with_context(|| format!("reading {name}"))?;
        if rows.is_empty() {
            return Ok(Self::default());
        }
        let mut zones = Self::default();
        let known = data.loot_catalog()?;
        for (index, row) in rows.iter().enumerate() {
            let zone = read(row, known, warnings).with_context(|| format!("BN zone {index}"))?;
            if let Some(zone) = zone {
                zones
                    .push(zone)
                    .with_context(|| format!("BN zone {index}"))?;
            }
        }
        Ok(zones)
    }
}

/// One record. None means a zone that this game cannot have.
pub(super) fn read(
    row: &Value,
    known: &LootCatalog,
    warnings: &mut BTreeSet<String>,
) -> Result<Option<LootZone>> {
    ensure!(row.is_object(), "expected an object");
    let text = |key: &str| match row.get(key) {
        None => Ok(None),
        Some(value) => value
            .as_str()
            .map(Some)
            .with_context(|| format!("invalid {key}")),
    };
    let flag = |key: &str| match row.get(key) {
        None => Ok(false),
        Some(value) => value.as_bool().with_context(|| format!("invalid {key}")),
    };
    let kind = text("type")?.context("missing type")?;
    if known.zone_type(kind).is_none() {
        warnings.insert(format!("Zones of the unknown BN type {kind} were omitted."));
        return Ok(None);
    }
    if text("dimension")?.is_some_and(|id| !id.is_empty()) {
        warnings.insert("BN zones in another dimension were omitted.".into());
        return Ok(None);
    }
    // BN keeps the zones of a vehicle in the vehicle.
    if flag("is_vehicle")? {
        warnings.insert("A BN vehicle zone outside its vehicle was omitted.".into());
        return Ok(None);
    }
    let corner = |name: &str| -> Result<[i32; 3]> {
        let value = if row.get("start_x").is_some() {
            let part = |axis: &str| row[format!("{name}_{axis}")].clone();
            Value::Array(["x", "y", "z"].map(part).to_vec())
        } else {
            row[name].clone()
        };
        serde_json::from_value(value).with_context(|| format!("invalid {name}"))
    };
    let mut name = text("name")?.unwrap_or_default().to_owned();
    if !plain(&name, ZONE_NAME_LIMIT) {
        name.retain(|ch| !ch.is_control());
        while name.len() > ZONE_NAME_LIMIT {
            name.pop();
        }
        warnings.insert("The name of a BN zone was shortened.".into());
    }
    let own = |key: &str| Ok::<_, anyhow::Error>(text(key)?.unwrap_or_default().to_owned());
    let options = match ZoneOptions::new(kind) {
        ZoneOptions::None => ZoneOptions::None,
        ZoneOptions::Filter(_) => ZoneOptions::Filter(own("mark")?),
        ZoneOptions::Plot { .. } => ZoneOptions::Plot {
            seed: own("seed")?,
            mark: own("mark")?,
        },
        ZoneOptions::Blueprint { .. } => {
            let group = own("group")?;
            let index = match &row["index"] {
                // Early builds of BN saved a number that only they knew.
                Value::Number(_) => known.blueprint(&group).map(|b| b.index.clone()),
                _ => Some(own("index")?),
            };
            ZoneOptions::Blueprint {
                index: index.unwrap_or_default(),
                mark: own("mark")?,
                layout: match text("layout")? {
                    Some("rectangle_border") => BlueprintLayout::RectangleBorder,
                    Some("circle_fill") => BlueprintLayout::CircleFill,
                    Some("circle_border") => BlueprintLayout::CircleBorder,
                    _ => BlueprintLayout::RectangleFill,
                },
                group,
            }
        }
        ZoneOptions::Categories(_) => {
            let mut kinds: Vec<String> = match row.get("categories") {
                None => Vec::new(),
                Some(kinds) => Vec::deserialize(kinds).context("invalid categories")?,
            };
            let all = kinds.len();
            let mut seen = BTreeSet::new();
            kinds.retain(|kind| known.zone_type(kind).is_some() && seen.insert(kind.clone()));
            if kinds.len() < all {
                warnings.insert("Unknown or repeated categories of a BN zone were omitted.".into());
            }
            ZoneOptions::Categories(kinds)
        }
    };
    let (start, end) = (corner("start")?, corner("end")?);
    Ok(Some(LootZone {
        id: 0,
        name,
        kind: kind.to_owned(),
        faction: text("faction")?.unwrap_or(YOUR_FOLLOWERS).to_owned(),
        invert: flag("invert")?,
        enabled: flag("enabled")?,
        map: None,
        start,
        end,
        options,
    }))
}
