//! Map bodies stay text until a caller asks for one of their ids. A start of
//! the game generates few of the thousands of maps in the data.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use serde::de::{SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use unicode_segmentation::UnicodeSegmentation;

use crate::catalog::optional::{DataFile, Row};
use crate::catalog::records::Record;
use crate::{Catalog, MapSpec};

/// The width of the first row and the number of rows.
#[derive(Default)]
struct Extent {
    width: usize,
    height: usize,
}

impl<'de> Deserialize<'de> for Extent {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct Rows;
        impl<'de> Visitor<'de> for Rows {
            type Value = Extent;

            fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                out.write_str("the rows of a map")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut rows: A) -> Result<Extent, A::Error> {
                let Some(first) = rows.next_element::<Cow<'de, str>>()? else {
                    return Ok(Extent::default());
                };
                let plain = first.bytes().all(|b| (0x20..0x7f).contains(&b));
                let mut size = Extent {
                    width: if plain {
                        first.len()
                    } else {
                        first.graphemes(true).count()
                    },
                    height: 1,
                };
                while rows.next_element::<Text>()?.is_some() {
                    size.height += 1;
                }
                Ok(size)
            }
        }
        input.deserialize_seq(Rows)
    }
}

/// Any string, without a copy of it.
struct Text;

impl<'de> Deserialize<'de> for Text {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct Any;
        impl Visitor<'_> for Any {
            type Value = Text;

            fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                out.write_str("a string")
            }

            fn visit_str<E>(self, _: &str) -> Result<Text, E> {
                Ok(Text)
            }
        }
        input.deserialize_str(Any)
    }
}

/// The map in "object" of one mapgen record, or a complete palette record.
#[derive(Debug)]
pub(in crate::mapgen) enum Body {
    /// One record of a file that the scanner has checked. Its JSON is valid.
    Text(Arc<DataFile>, usize),
    Value(Value),
}

impl Body {
    fn text(&self) -> Option<&str> {
        let record = self.record()?;
        if record.kind() == "mapgen" {
            record.get("object")
        } else {
            Some(record.text())
        }
    }

    pub(super) fn share(&self) -> Self {
        match self {
            Self::Text(file, row) => Self::Text(Arc::clone(file), *row),
            Self::Value(value) => Self::Value(value.clone()),
        }
    }

    pub(super) fn is_object(&self) -> bool {
        match self {
            Self::Text(..) => self.text().is_some_and(|text| text.starts_with('{')),
            Self::Value(value) => value.is_object(),
        }
    }

    fn record(&self) -> Option<Record<'_>> {
        match self {
            Self::Text(file, row) => file.record(*row),
            Self::Value(_) => None,
        }
    }

    /// Whether the original index holds this map: rows, palettes and direct
    /// placements, but no nested maps or other operations.
    pub(super) fn is_strict(&self) -> bool {
        let allowed = |key: &str| {
            matches!(
                key,
                "rows"
                    | "fill_ter"
                    | "palettes"
                    | "parameters"
                    | "terrain"
                    | "furniture"
                    | "mapping"
                    | "item"
                    | "monster"
                    | "place_item"
                    | "place_monster"
                    | "items"
                    | "monsters"
                    | "place_items"
                    | "place_loot"
                    | "place_monsters"
            )
        };
        let nested = |mapping: &Value| {
            mapping
                .as_object()
                .is_some_and(|keys| keys.values().any(|pieces| pieces.get("nested").is_some()))
        };
        match self {
            Self::Text(..) => self.record().is_some_and(|record| {
                record.inner("rows").is_some()
                    && record.inner_keys().all(allowed)
                    && !record.inner("mapping").is_some_and(|text| {
                        // Decode only if the key can be in the text.
                        (text.contains("\"nested\"") || text.contains('\\'))
                            && serde_json::from_str(text).is_ok_and(|mapping| nested(&mapping))
                    })
            }),
            Self::Value(value) => value.as_object().is_some_and(|object| {
                object.contains_key("rows")
                    && object.keys().all(|key| allowed(key))
                    && !object.get("mapping").is_some_and(nested)
            }),
        }
    }

    /// Whether the map surely has this size if it can be read at all. A map
    /// without rows takes the size of its targets.
    pub(super) fn has_size(&self, (width, height): (u16, u16)) -> bool {
        let Some(record) = self.record() else {
            return false;
        };
        let Some(rows) = record.inner("rows") else {
            return true;
        };
        serde_json::from_str::<Extent>(rows).is_ok_and(|size| {
            size.width == usize::from(width) && size.height == usize::from(height)
        })
    }

    /// Decode a strict map. The error is the one of the ordinary decoder, which
    /// also accepts repeated keys.
    pub(super) fn spec(self) -> anyhow::Result<MapSpec> {
        if let Some(Ok(spec)) = self.text().map(serde_json::from_str) {
            return Ok(spec);
        }
        Ok(serde_json::from_value(match self {
            Self::Value(value) => value,
            Self::Text(..) => self.value(),
        })?)
    }

    pub(in crate::mapgen) fn value(&self) -> Value {
        match self {
            Self::Text(..) => self
                .text()
                .and_then(|text| serde_json::from_str(text).ok())
                .unwrap_or_default(),
            Self::Value(value) => value.clone(),
        }
    }

    /// Magic can add items and monsters to a catalog after its maps were read.
    /// Such an id must not make a map available that the original data lacks.
    pub(in crate::mapgen) fn uses_only_loaded(&self, catalog: &Catalog) -> bool {
        catalog.late.is_empty() || !self.mentions(&catalog.late)
    }

    fn mentions(&self, ids: &BTreeSet<String>) -> bool {
        fn walk(value: &Value, ids: &BTreeSet<String>) -> bool {
            match value {
                Value::String(id) => ids.contains(id),
                Value::Array(list) => list.iter().any(|v| walk(v, ids)),
                Value::Object(map) => map.values().any(|v| walk(v, ids)),
                _ => false,
            }
        }
        match (self, self.text()) {
            (Self::Value(value), _) => walk(value, ids),
            // Without escapes every string is one piece between two quotes.
            (_, Some(text)) if !text.contains('\\') => text.split('"').any(|s| ids.contains(s)),
            _ => walk(&self.value(), ids),
        }
    }
}

impl Body {
    /// Take the map out of a mapgen record. The other members are decoded, as
    /// they decide whether and where to index the map.
    pub(super) fn split(row: &Row) -> anyhow::Result<(Value, Self)> {
        let mut entry = row.value_without(|key| key == "object")?;
        let body = match row {
            Row::Split(file, index) => Self::Text(Arc::clone(file), *index),
            Row::Whole(_) => Self::Value(
                entry
                    .as_object_mut()
                    .and_then(|members| members.remove("object"))
                    .unwrap_or_default(),
            ),
        };
        Ok((entry, body))
    }

    pub(super) fn palette(row: &Row) -> anyhow::Result<Self> {
        Ok(match row {
            Row::Split(file, index) => Self::Text(Arc::clone(file), *index),
            Row::Whole(text) => Self::Value(serde_json::from_str(text)?),
        })
    }
}
