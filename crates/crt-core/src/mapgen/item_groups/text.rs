//! Item groups hold tens of thousands of small entries. Read the usual ones
//! straight from the text. Everything else, and every error, is left to
//! `Group::load`, which defines the format.

use std::borrow::Cow;
use std::fmt;

use serde::de::{Error, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};

use super::{Entry, Group, Target};

/// A list entry. The meaning of the short forms depends on the list.
enum Link {
    Name(String),
    Weighted(String, i32),
    Object(Option<Entry>),
}

/// The id and the content of a group that does not change an older one.
pub(super) struct Named {
    pub(super) id: String,
    pub(super) group: Group,
}

fn valid(id: &str) -> bool {
    !id.is_empty() && !id.chars().any(char::is_control)
}

impl Entry {
    fn plain(target: Target, probability: i32) -> Option<Self> {
        (probability > 0).then(|| Self {
            target,
            modifiers: Box::default(),
            firearm: None,
            state: None,
            outfit: None,
            probability: probability as u32,
            count: [1, 1],
        })
    }
}

impl Group {
    /// None if this list has an entry that needs the general decoder.
    fn fill(&mut self, links: Vec<Link>, field: &str) -> Option<()> {
        for link in links {
            let entry = match link {
                Link::Object(entry) => entry,
                Link::Name(_) if field == "old" => return None,
                Link::Name(_) | Link::Weighted(..) if field == "entries" => return None,
                Link::Name(id) => Entry::plain(short(id, field)?, 100),
                Link::Weighted(id, weight) => Entry::plain(short(id, field)?, weight),
            };
            if let Some(entry) = entry {
                self.push(entry);
            }
        }
        Some(())
    }
}

fn short(id: String, field: &str) -> Option<Target> {
    let target = if field == "groups" {
        Target::Group
    } else {
        Target::Item
    };
    valid(&id).then(|| target(id))
}

fn nested(links: Vec<Link>, collection: bool) -> Option<Target> {
    let mut group = Group {
        collection,
        ..Group::default()
    };
    group.fill(links, "entries")?;
    Some(Target::Inline(group))
}

impl<'de> Deserialize<'de> for Link {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct Form;
        impl<'de> Visitor<'de> for Form {
            type Value = Link;

            fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                out.write_str("an item group entry")
            }

            fn visit_str<E: Error>(self, id: &str) -> Result<Link, E> {
                Ok(Link::Name(id.to_owned()))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut pair: A) -> Result<Link, A::Error> {
                let (Some(id), Some(weight), None) = (
                    pair.next_element()?,
                    pair.next_element()?,
                    pair.next_element::<IgnoredAny>()?,
                ) else {
                    return Err(A::Error::custom("expected an id and a weight"));
                };
                Ok(Link::Weighted(id, weight))
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Link, A::Error> {
                object(map).map(Link::Object)
            }
        }
        input.deserialize_any(Form)
    }
}

fn object<'de, A: MapAccess<'de>>(mut map: A) -> Result<Option<Entry>, A::Error> {
    let general = || A::Error::custom("needs the general decoder");
    let mut target = None;
    let mut weight = None;
    let mut rest = Map::new();
    let mut comments = false;
    while let Some(key) = map.next_key::<Cow<'de, str>>()? {
        let repeated = match &*key {
            "item" => target.replace(Target::Item(map.next_value()?)).is_some(),
            "group" => target.replace(Target::Group(map.next_value()?)).is_some(),
            "collection" | "distribution" => {
                let group = nested(map.next_value()?, key == "collection").ok_or_else(general)?;
                target.replace(group).is_some()
            }
            "prob" => weight.replace(map.next_value::<i32>()?).is_some(),
            _ if key.starts_with("//") => {
                map.next_value::<IgnoredAny>()?;
                comments = true;
                false
            }
            _ => {
                let value: Value = map.next_value()?;
                rest.insert(key.into_owned(), value).is_some()
            }
        };
        if repeated {
            return Err(general());
        }
    }
    let Some(target) = target else {
        return if comments && weight.is_none() && rest.is_empty() {
            Ok(None)
        } else {
            Err(general())
        };
    };
    if let Target::Item(id) | Target::Group(id) = &target {
        if !valid(id) {
            return Err(general());
        }
    }
    if rest.is_empty() {
        return Ok(Entry::plain(target, weight.unwrap_or(100)));
    }
    let (key, id) = match target {
        Target::Item(id) => ("item", id),
        Target::Group(id) => ("group", id),
        Target::Inline(_) => return Err(general()),
    };
    rest.insert(key.to_owned(), id.into());
    if let Some(weight) = weight {
        rest.insert("prob".to_owned(), weight.into());
    }
    Entry::parse(&Value::Object(rest), "entries", false).map_err(|_| general())
}

impl<'de> Deserialize<'de> for Named {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct Record;
        impl<'de> Visitor<'de> for Record {
            type Value = Named;

            fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                out.write_str("an item group")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Named, A::Error> {
                let general = || A::Error::custom("needs the general decoder");
                let mut id = None;
                let mut subtype = None;
                let mut percent = [None; 2];
                // BN reads the lists in this order.
                let fields = ["entries", "items", "groups"];
                let mut lists = [None, None, None];
                while let Some(key) = map.next_key::<Cow<'de, str>>()? {
                    let list = fields.iter().position(|field| *field == key);
                    let repeated = match &*key {
                        "type" => {
                            map.next_value::<IgnoredAny>()?;
                            false
                        }
                        "id" => id.replace(map.next_value::<String>()?).is_some(),
                        "subtype" => subtype
                            .replace(map.next_value::<Cow<'de, str>>()?)
                            .is_some(),
                        "ammo" => percent[0].replace(map.next_value::<u8>()?).is_some(),
                        "magazine" => percent[1].replace(map.next_value::<u8>()?).is_some(),
                        _ if key.starts_with("//") => {
                            map.next_value::<IgnoredAny>()?;
                            false
                        }
                        _ => {
                            let list = list.ok_or_else(general)?;
                            lists[list].replace(map.next_value()?).is_some()
                        }
                    };
                    if repeated {
                        return Err(general());
                    }
                }
                let id = id.filter(|id| valid(id)).ok_or_else(general)?;
                let old = matches!(subtype.as_deref(), None | Some("old"));
                let collection = match subtype.as_deref() {
                    None | Some("old" | "distribution") => false,
                    Some("collection") => true,
                    _ => return Err(general()),
                };
                if percent.iter().flatten().any(|&n| n > 100)
                    || old && (lists[0].is_some() || lists[2].is_some())
                {
                    return Err(general());
                }
                let mut group = Group {
                    collection,
                    ammo: percent[0].unwrap_or(0),
                    magazine: percent[1].unwrap_or(0),
                    ..Group::default()
                };
                for (links, field) in lists.into_iter().zip(fields) {
                    let field = if old { "old" } else { field };
                    group
                        .fill(links.unwrap_or_default(), field)
                        .ok_or_else(general)?;
                }
                Ok(Named { id, group })
            }
        }
        input.deserialize_map(Record)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::{json, Value};

    use super::super::{Group, ItemGroups};
    use super::Named;
    use crate::catalog::optional::{DataFile, Row};

    /// Both decoders must agree on every form that this one accepts. Compare
    /// the complete result, as a wrong weight only shows in rare draws.
    #[test]
    fn usual_groups_equal_the_general_decoder() {
        let groups = [
            json!({"id":"a","type":"item_group","items":[["wood",3],{"item":"stone","prob":2}]}),
            json!({"id":"b","subtype":"old","items":[["wood",0],{"group":"a"}],"//":"note"}),
            json!({"id":"c","subtype":"collection","ammo":40,"magazine":7,
                   "groups":["a",["b",250]],"items":["wood",["stone",-4]],
                   "entries":[{"item":"wood"},{"//":"only a comment"},
                              {"distribution":[{"item":"wood","prob":0},{"group":"a"}],"prob":9}]}),
            json!({"id":"d","subtype":"distribution","entries":[
                {"item":"gun","prob":5,"charges":[1,6],"damage-min":2},
                {"group":"a","count":[4,2]},
                {"item":"jar","container-item":"box","contents-item":["wood","stone"]}]}),
        ];
        for value in groups {
            let named: Named = serde_json::from_str(&value.to_string()).expect("usual group");
            let general = Group::load(&value, "old", None, false).unwrap();
            assert_eq!(format!("{:?}", named.group), format!("{general:?}"));
        }
    }

    /// Invalid and unusual groups have to reach the general decoder, which
    /// reports the error or applies the edit.
    #[test]
    fn other_groups_are_left_to_the_general_decoder() {
        for value in [
            json!({"id":"a","items":["wood"]}),
            json!({"id":"a","items":[["wood",1.5]]}),
            json!({"id":"a","items":[["wood",1,2]]}),
            json!({"id":"a","items":[],"entries":[]}),
            json!({"id":"a","subtype":"collection","entries":["wood"]}),
            json!({"id":"a","subtype":"collection","entries":[{}]}),
            json!({"id":"a","subtype":"collection","entries":[{"item":"wood","group":"b"}]}),
            json!({"id":"a","subtype":"collection","entries":[{"item":""}]}),
            json!({"id":"a","subtype":"collection","delete":[{"item":"wood"}]}),
            json!({"id":"a","subtype":"heap"}),
            json!({"id":"a","ammo":101}),
            json!({"id":"a","unknown":1}),
            json!({"id":"","items":[]}),
            json!({"items":[]}),
        ] {
            assert!(
                serde_json::from_str::<Named>(&value.to_string()).is_err(),
                "{value}"
            );
        }
    }

    /// A second record with the same id extends the group, so it may not
    /// replace what the first one has defined.
    #[test]
    fn a_repeated_id_extends_the_group() {
        let mut groups = ItemGroups::default();
        let add = |groups: &mut ItemGroups, mut value: Value| {
            value["type"] = "item_group".into();
            let file = Arc::new(DataFile::new(value.to_string()));
            assert!(matches!(*file, DataFile::Split(_)), "{value}");
            groups.add(&Row::Split(&file, 0))
        };
        add(&mut groups, json!({"id":"a","items":[["wood",3]]})).unwrap();
        add(&mut groups, json!({"id":"a","items":[["stone",2]]})).unwrap();
        assert_eq!(groups.members("a").unwrap(), ["stone", "wood"]);
        let error = add(&mut groups, json!({"id":"a","subtype":"collection"})).unwrap_err();
        assert!(format!("{error:#}").contains("type changed"), "{error:#}");
    }
}
