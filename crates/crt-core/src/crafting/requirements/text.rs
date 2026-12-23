//! Recipes consist mostly of nested lists of components and tools. Read their
//! usual form straight from the text of a record. Every other form stays a
//! JSON value, and `Requirements::read` reports what is wrong with it.

use std::borrow::Cow;
use std::fmt;

use anyhow::ensure;
use serde::de::{value::MapAccessDeserializer, Error, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

use super::{Choice, Expansion, Quality, Requirements};
use crate::catalog::records::Record;

/// The members of a record that are requirements of its own.
const MEMBERS: [&str; 3] = ["components", "tools", "qualities"];

#[derive(Debug, Default)]
pub(in crate::crafting) struct Needs {
    components: Vec<Vec<Choice<'static>>>,
    tools: Vec<Vec<Choice<'static>>>,
    qualities: Vec<Vec<Quality>>,
}

impl Needs {
    pub(in crate::crafting) fn holds(member: &str) -> bool {
        MEMBERS.contains(&member)
    }

    /// None if one of the members needs the general decoder.
    pub(in crate::crafting) fn read(record: Record<'_>) -> Option<Self> {
        fn member<'a, T: Deserialize<'a>>(text: Option<&'a str>) -> Option<Vec<T>> {
            text.map_or_else(|| Some(Vec::new()), |text| serde_json::from_str(text).ok())
        }
        let [components, tools, qualities] = MEMBERS.map(|key| record.get(key));
        let needs = Self {
            components: member(components)?,
            tools: member(tools)?,
            qualities: member(qualities)?.into_iter().map(|Listed(q)| q).collect(),
        };
        // This also finds a component without a count.
        let mut counts = needs.components.iter().flatten().map(|c| c.count);
        counts.all(|n| n > 0).then_some(needs)
    }

    pub(super) fn expand(self, mut exp: Expansion<'_>) -> anyhow::Result<Requirements> {
        let mut qualities = self.qualities;
        for q in qualities.iter().flatten() {
            ensure!(q.amount > 0 && !q.id.is_empty(), "invalid quality");
        }
        qualities.retain(|choices| !choices.is_empty());
        let mut read = |key, lists: Vec<Vec<_>>| {
            exp.alternatives(key, lists.into_iter().map(|list| list.into_iter().map(Ok)))
        };
        Ok(Requirements {
            components: read("components", self.components)?,
            tools: read("tools", self.tools)?,
            qualities,
        })
    }
}

impl<'de> Deserialize<'de> for Choice<'static> {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct Form;
        impl<'de> Visitor<'de> for Form {
            type Value = Choice<'static>;

            fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                out.write_str("an id and a count")
            }

            /// A tool that is present but not used up.
            fn visit_str<E: Error>(self, id: &str) -> Result<Self::Value, E> {
                Ok(Choice {
                    id: id.to_owned().into(),
                    count: -1,
                    list: false,
                    recoverable: true,
                })
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut row: A) -> Result<Self::Value, A::Error> {
                let (Some(id), Some(count)) = (row.next_element::<String>()?, row.next_element()?)
                else {
                    return Err(A::Error::invalid_length(2, &self));
                };
                let mut choice = Choice {
                    id: id.into(),
                    count,
                    list: false,
                    recoverable: true,
                };
                while let Some(flag) = row.next_element::<Cow<'de, str>>()? {
                    match &*flag {
                        "LIST" => choice.list = true,
                        "NO_RECOVER" => choice.recoverable = false,
                        _ => {}
                    }
                }
                Ok(choice)
            }
        }
        input.deserialize_any(Form)
    }
}

/// The alternatives of one quality. A single one has no list around it.
struct Listed(Vec<Quality>);

impl<'de> Deserialize<'de> for Listed {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct Form;
        impl<'de> Visitor<'de> for Form {
            type Value = Listed;

            fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                out.write_str("one or more tool qualities")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Listed, A::Error> {
                let quality = Quality::deserialize(MapAccessDeserializer::new(map))?;
                Ok(Listed(vec![quality]))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> Result<Listed, A::Error> {
                let mut choices = Vec::new();
                while let Some(quality) = list.next_element()? {
                    choices.push(quality);
                }
                Ok(Listed(choices))
            }
        }
        input.deserialize_any(Form)
    }
}
