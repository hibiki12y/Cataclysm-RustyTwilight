//! BN legacy artifacts. A BN world keeps the whole definition of each one in
//! `artifacts.gsav`, so a save brings its own item types. CRT uses the
//! artifacts of an imported world only and never makes a new one.
use std::{collections::BTreeMap, path::Path};

use anyhow::{ensure, Context, Result};
use serde_json::{json, Map, Value};

use super::{items::Sources, Catalog};
use crate::Item;

/// More than any BN world holds. It bounds the work of a damaged file.
pub(crate) const LIMIT: usize = 4096;

macro_rules! numbered {
    ($(#[$doc:meta])* $name:ident { $($variant:ident),* $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
        pub(crate) enum $name {
            $($variant),*
        }

        impl $name {
            /// The order of the BN enum, which is the number in the file.
            const ALL: &'static [Self] = &[$(Self::$variant),*];

            fn read(value: &Value) -> Result<Self> {
                value
                    .as_u64()
                    .and_then(|n| Self::ALL.get(usize::try_from(n).ok()?))
                    .copied()
                    .with_context(|| format!("unknown {} {value}", stringify!($name)))
            }
        }
    };
}

numbered!(
    /// `art_effect_passive`.
    ArtifactPassive {
        Null,
        StrUp,
        DexUp,
        PerUp,
        IntUp,
        AllUp,
        SpeedUp,
        Pblue,
        Snakes,
        Invisible,
        Clairvoyance,
        ClairvoyancePlus,
        SuperClairvoyance,
        Stealth,
        Extinguish,
        Glow,
        Psyshield,
        ResistElectricity,
        CarryMore,
        SapLife,
        Fun,
        Split,
        Hunger,
        Thirst,
        Smoke,
        Evil,
        Schizo,
        Radioactive,
        Mutagenic,
        Attention,
        StrDown,
        DexDown,
        PerDown,
        IntDown,
        AllDown,
        SpeedDown,
        ForceTeleport,
        MovementNoise,
        BadWeather,
        Sick,
    }
);

numbered!(
    /// `art_effect_active`.
    ArtifactActive {
        Null,
        Storm,
        Fireball,
        Adrenaline,
        Map,
        Blood,
        Fatigue,
        Acidball,
        Pulse,
        Heal,
        Confused,
        Entrance,
        Bugs,
        Teleport,
        Light,
        Growth,
        Hurtall,
        Fun,
        Split,
        Radiation,
        Pain,
        Mutate,
        Paralyze,
        Firestorm,
        Attention,
        Teleglow,
        Noise,
        Scream,
        Dim,
        Flash,
        Vomit,
        Shadows,
        StaminaEmpty,
    }
);

numbered!(
    /// `art_charge`.
    ChargeType {
        Null,
        Time,
        Solar,
        Pain,
        Hp,
        Fatigue,
        Portal,
    }
);

numbered!(
    /// `art_charge_req`.
    ChargeReq {
        Null,
        Equip,
        Skin,
        Sleep,
        Rad,
        Wet,
        Sky,
    }
);

/// What `islot_artifact` adds to an item type.
#[derive(Clone, Debug)]
pub(crate) struct Artifact {
    pub(crate) armor: bool,
    pub(crate) charge_type: ChargeType,
    pub(crate) charge_req: ChargeReq,
    pub(crate) carried: Vec<ArtifactPassive>,
    pub(crate) wielded: Vec<ArtifactPassive>,
    pub(crate) worn: Vec<ArtifactPassive>,
    pub(crate) activated: Vec<ArtifactActive>,
}

#[derive(Debug, Default)]
pub(super) struct Artifacts {
    by_item: BTreeMap<Item, Artifact>,
    /// The records as BN wrote them, to save them with an import.
    records: Vec<Value>,
}

fn list<T>(record: &Value, key: &str, read: fn(&Value) -> Result<T>) -> Result<Vec<T>> {
    match &record[key] {
        Value::Null => Ok(Vec::new()),
        value => value
            .as_array()
            .with_context(|| format!("artifact {key} is not a list"))?
            .iter()
            .map(read)
            .collect(),
    }
}

/// The item record with the fields of `it_artifact_tool::deserialize` or
/// `it_artifact_armor::deserialize` under their names in data/json.
fn item_record(record: &Value) -> Result<(Value, Artifact)> {
    let armor = match record["type"].as_str() {
        Some("artifact_tool") => false,
        Some("artifact_armor") => true,
        other => anyhow::bail!("unrecognized artifact type {other:?}"),
    };
    let mut item = Map::new();
    let mut copy = |from: &str, to: &str| {
        if let Some(value) = record.get(from).filter(|v| !v.is_null()) {
            item.insert(to.to_owned(), value.clone());
        }
    };
    for (from, to) in [
        ("id", "id"),
        ("name", "name"),
        ("description", "description"),
        ("volume", "volume"),
        ("weight", "weight"),
        ("materials", "material"),
        ("melee_dam", "bashing"),
        ("melee_cut", "cutting"),
        ("m_to_hit", "to_hit"),
        ("item_flags", "flags"),
        ("techniques", "techniques"),
    ] {
        copy(from, to);
    }
    if armor {
        for (from, to) in [
            ("covers", "covers"),
            ("encumber", "encumbrance"),
            ("max_encumber", "max_encumbrance"),
            ("coverage", "coverage"),
            ("material_thickness", "material_thickness"),
            ("env_resist", "environmental_protection"),
            ("warmth", "warmth"),
            ("storage", "storage"),
        ] {
            copy(from, to);
        }
    } else {
        copy("max_charges", "max_charges");
        copy("def_charges", "initial_charges");
        copy("charges_per_use", "charges_per_use");
        item.insert("use_action".into(), json!(["ARTIFACT"]));
    }
    // Older files have the symbol as a number.
    let symbol = match &record["sym"] {
        Value::Number(n) => n
            .as_u64()
            .and_then(|n| char::from_u32(u32::try_from(n).ok()?))
            .map(String::from),
        value => value.as_str().map(str::to_owned),
    };
    item.insert("symbol".into(), json!(symbol.context("artifact symbol")?));
    item.insert("type".into(), json!(if armor { "ARMOR" } else { "TOOL" }));
    let one = |key: &str| record.get(key).cloned().unwrap_or_else(|| json!(0));
    let artifact = Artifact {
        armor,
        charge_type: ChargeType::read(&one("charge_type"))?,
        charge_req: ChargeReq::read(&one("charge_req"))?,
        carried: list(record, "effects_carried", ArtifactPassive::read)?,
        wielded: list(record, "effects_wielded", ArtifactPassive::read)?,
        worn: list(record, "effects_worn", ArtifactPassive::read)?,
        activated: list(record, "effects_activated", ArtifactActive::read)?,
    };
    Ok((Value::Object(item), artifact))
}

impl Catalog {
    /// Read the artifacts of the BN world that holds `save`. A world without
    /// the file has none.
    pub fn read_artifact_file(save: &Path) -> Result<Vec<Value>> {
        let folder = save.parent().context("missing BN directory")?;
        let path = folder.join("artifacts.gsav");
        if !path.try_exists()? {
            return Ok(Vec::new());
        }
        ensure!(
            path.symlink_metadata()?.is_file(),
            "expected a regular artifacts.gsav"
        );
        let text = super::read_data_file(&path)?;
        // BN can start a file with a version line.
        let body = match text.trim_start().strip_prefix('#') {
            Some(rest) => rest.split_once('\n').map_or("", |(_, body)| body),
            None => &text,
        };
        serde_json::from_str(body).context("invalid BN artifacts.gsav")
    }

    /// Register the item types of these records. A type that is already there
    /// from the same record stays.
    pub fn add_artifacts(&mut self, records: &[Value]) -> Result<()> {
        ensure!(records.len() <= LIMIT, "too many artifacts");
        let mut sources = Sources::knowing(self.items.materials.clone());
        let mut added: Vec<(String, Artifact, &Value)> = Vec::new();
        for (index, record) in records.iter().enumerate() {
            let (item, artifact) =
                item_record(record).with_context(|| format!("artifact {}", index + 1))?;
            let id = item["id"].as_str().context("artifact id")?.to_owned();
            if self.artifacts.records.contains(record) {
                continue;
            }
            ensure!(
                self.item_kind(&id).is_none() && added.iter().all(|(other, ..)| *other != id),
                "duplicate artifact {id}"
            );
            sources.add(item, Path::new("artifacts.gsav"), index)?;
            added.push((id, artifact, record));
        }
        if added.is_empty() {
            return Ok(());
        }
        self.append_magic_items(sources, true)?;
        for (id, artifact, record) in added {
            let kind = self.item_kind(&id).context("artifact was not loaded")?;
            self.artifacts.by_item.insert(kind, artifact);
            self.artifacts.records.push(record.clone());
        }
        Ok(())
    }

    pub(crate) fn artifact(&self, item: Item) -> Option<&Artifact> {
        self.artifacts.by_item.get(&item)
    }

    pub(crate) fn has_artifacts(&self) -> bool {
        !self.artifacts.by_item.is_empty()
    }

    pub(crate) fn artifact_records(&self) -> &[Value] {
        &self.artifacts.records
    }
}
