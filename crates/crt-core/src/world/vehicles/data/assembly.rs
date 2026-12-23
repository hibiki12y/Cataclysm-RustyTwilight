//! Vehicles are long lists of small objects. Read the usual form of a list
//! straight from the text. Everything else, and every error, is left to the
//! general decoder.
use super::{Mount, VehiclePrototype};
use crate::catalog::records::{Object, Record};
use serde::{
    de::{Error, IgnoredAny, MapAccess, Visitor},
    Deserialize, Deserializer,
};
use serde_json::Value;
use std::{borrow::Cow, fmt};

#[derive(Deserialize)]
struct Tile {
    x: i16,
    y: i16,
    part: Option<String>,
    fuel: Option<String>,
    parts: Option<Vec<Part>>,
}

/// The id of a part, or an object with its id and its fuel.
struct Part {
    id: String,
    fuel: Option<String>,
}

pub(super) fn read(row: Record<'_>) -> Option<(String, VehiclePrototype)> {
    if row.get("palette").is_some() {
        return None;
    }
    let id: String = serde_json::from_str(row.get("id")?).ok()?;
    let name: Value = serde_json::from_str(row.get("name")?).ok()?;
    let tiles: Vec<Object<Tile>> = serde_json::from_str(row.get("parts")?).ok()?;
    let mut parts = Vec::with_capacity(tiles.len());
    for Object(tile) in tiles {
        let offset = [tile.x, tile.y];
        let mut add = |part, fuel| parts.push(Mount { part, offset, fuel });
        match tile.parts {
            Some(list) => list.into_iter().for_each(|part| add(part.id, part.fuel)),
            None => add(tile.part?, tile.fuel),
        }
    }
    let name = super::text(&name).to_owned();
    (!id.is_empty()).then_some((id, VehiclePrototype { name, parts }))
}

impl<'de> Deserialize<'de> for Part {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct Entry;
        impl<'de> Visitor<'de> for Entry {
            type Value = Part;

            fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                out.write_str("a vehicle part")
            }

            fn visit_str<E: Error>(self, id: &str) -> Result<Part, E> {
                let id = id.to_owned();
                Ok(Part { id, fuel: None })
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Part, A::Error> {
                let (mut id, mut fuel) = (None, None);
                while let Some(key) = map.next_key::<Cow<'de, str>>()? {
                    match &*key {
                        "part" => id = Some(map.next_value()?),
                        "fuel" => fuel = Some(map.next_value()?),
                        _ => {
                            map.next_value::<IgnoredAny>()?;
                        }
                    }
                }
                let id = id.ok_or_else(|| Error::missing_field("part"))?;
                Ok(Part { id, fuel })
            }
        }
        input.deserialize_any(Entry)
    }
}
