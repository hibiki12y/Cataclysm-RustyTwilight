//! Vehicles are long lists of small objects. Read the usual form of a list
//! straight from the text. Everything else, and every error, is left to the
//! general decoder.
use super::{decks::Stack, Extra, Mount, VehiclePrototype, MODEL_FIELDS};
use crate::catalog::records::Record;
use serde::{
    de::{Error, IgnoredAny, MapAccess, Visitor},
    Deserialize, Deserializer,
};
use serde_json::Value;
use std::{borrow::Cow, fmt};

/// An object of the list: a square with its parts, or one part of it.
#[derive(Default)]
struct Entry {
    x: Option<i16>,
    y: Option<i16>,
    z: Option<i8>,
    part: Option<String>,
    fuel: Option<String>,
    parts: Option<Vec<Part>>,
    extra: Extra,
}

/// The id of a part, or an object with its id and its fuel.
struct Part(Entry);

pub(super) fn read(row: Record<'_>) -> Option<(String, VehiclePrototype)> {
    if row.get("palette").is_some() {
        return None;
    }
    let id: String = serde_json::from_str(row.get("id")?).ok()?;
    let name: Value = serde_json::from_str(row.get("name")?).ok()?;
    let tiles: Vec<Entry> = serde_json::from_str(row.get("parts")?).ok()?;
    let mut parts = Stack::with_capacity(tiles.len());
    for mut tile in tiles {
        let offset = [tile.x?, tile.y?];
        let z = tile.z.unwrap_or(0);
        let list = tile.parts.take();
        for Part(entry) in list.unwrap_or_else(|| vec![Part(tile)]) {
            parts.add(
                z,
                Mount {
                    part: entry.part?,
                    offset,
                    fuel: entry.fuel,
                    extra: entry.extra,
                },
            );
        }
    }
    let name = super::text(&name).to_owned();
    let rest = row.pick(|key| !MODEL_FIELDS.contains(&key)).ok()?;
    let extra = Extra::of(&rest, MODEL_FIELDS);
    let vehicle = parts.prototype(name, extra).ok()?;
    (!id.is_empty()).then_some((id, vehicle))
}

impl<'de> Deserialize<'de> for Entry {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct Members;
        impl<'de> Visitor<'de> for Members {
            type Value = Entry;

            fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                out.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Entry, A::Error> {
                members(map)
            }
        }
        input.deserialize_map(Members)
    }
}

impl<'de> Deserialize<'de> for Part {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct Either;
        impl<'de> Visitor<'de> for Either {
            type Value = Part;

            fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                out.write_str("a vehicle part")
            }

            fn visit_str<E: Error>(self, id: &str) -> Result<Part, E> {
                Ok(Part(Entry {
                    part: Some(id.to_owned()),
                    ..Entry::default()
                }))
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Part, A::Error> {
                members(map).map(Part)
            }
        }
        input.deserialize_any(Either)
    }
}

/// `extra` gets the same members as from [`Extra::of`].
fn members<'de, A: MapAccess<'de>>(mut map: A) -> Result<Entry, A::Error> {
    let mut entry = Entry::default();
    while let Some(key) = map.next_key::<Cow<'de, str>>()? {
        match &*key {
            "x" => entry.x = map.next_value()?,
            "y" => entry.y = map.next_value()?,
            "z" => entry.z = map.next_value()?,
            "part" => entry.part = map.next_value()?,
            "fuel" => entry.fuel = map.next_value()?,
            "parts" => entry.parts = map.next_value()?,
            comment if comment.starts_with("//") => {
                map.next_value::<IgnoredAny>()?;
            }
            _ => {
                entry.extra.0.insert(key.into_owned(), map.next_value()?);
            }
        }
    }
    Ok(entry)
}
