//! The by-product list of a construction: how it is read, what it can give and
//! what a save must find unchanged.

use std::collections::BTreeSet;

use anyhow::{ensure, Result};
use serde_json::Value;

use super::{Group, ItemSource, Source, Target, EMPTY};
use crate::{fingerprint::Fingerprint, Catalog};

/// More pieces or charges of one id than this make a list unsupported.
const MOST: u32 = 100_000;

/// The items that the bound sources can create, and the named groups that are
/// already in the fingerprint.
#[derive(Default)]
pub(crate) struct Outputs {
    items: BTreeSet<String>,
    groups: BTreeSet<String>,
}

impl Outputs {
    pub(crate) fn items(&self) -> impl Iterator<Item = &str> {
        self.items.iter().map(String::as_str)
    }
}

impl ItemSource {
    /// BN reads a string as a group id and nothing else: a missing group
    /// drops nothing. A catalog without any group cannot tell the two apart.
    pub(crate) fn of_byproducts(data: &Catalog, raw: &Value) -> Result<Option<Self>> {
        let source = match raw {
            Value::Array(list) if list.is_empty() => return Ok(None),
            Value::String(name) => {
                ensure!(data.item_group_count() > 0, "no item groups are loaded");
                if !data.item_groups.contains(name) {
                    return Ok(None);
                }
                Self::named_group(name.clone())
            }
            _ => {
                let source = Self::try_from(raw.clone())?;
                source.validate(data.into())?;
                source
            }
        };
        ensure!(
            !source.packaged(data, &mut BTreeSet::new()),
            "a by-product with a container or contents"
        );
        // BN has no limit, but one piece is made in memory for each item.
        ensure!(
            source.ranges(data).iter().all(|row| row.2 <= MOST),
            "too many by-products"
        );
        Ok(Some(source))
    }

    fn packaged(&self, data: &Catalog, seen: &mut BTreeSet<String>) -> bool {
        match &self.0 {
            Source::Named(name) => packaged_group(data, name, seen),
            Source::Inline(group) => group.packaged(data, seen),
        }
    }

    /// Item id, least and most pieces or charges.
    pub(crate) fn ranges(&self, data: &Catalog) -> Vec<(String, u32, u32)> {
        let mut out = Vec::new();
        match &self.0 {
            Source::Named(name) => {
                if let Some(group) = data.item_groups.0.get(name) {
                    group.ranges(data, [1, 1], &mut out, 0);
                }
            }
            Source::Inline(group) => group.ranges(data, [1, 1], &mut out, 0),
        }
        out
    }

    /// Record the whole tree. Named groups are recorded once.
    pub(crate) fn bind(
        &self,
        data: &Catalog,
        hash: &mut Fingerprint,
        seen: &mut Outputs,
    ) -> Result<()> {
        match &self.0 {
            Source::Named(name) => bind_named(data, name, hash, seen),
            Source::Inline(group) => group.bind(data, hash, seen),
        }
    }
}

fn packaged_item(data: &Catalog, id: &str) -> bool {
    data.item_definition(id)
        .is_some_and(|d| d.default_container.is_some())
}

fn packaged_group(data: &Catalog, name: &str, seen: &mut BTreeSet<String>) -> bool {
    seen.insert(name.to_owned())
        && data
            .item_groups
            .0
            .get(name)
            .is_some_and(|g| g.packaged(data, seen))
}

fn bind_named(
    data: &Catalog,
    name: &str,
    hash: &mut Fingerprint,
    seen: &mut Outputs,
) -> Result<()> {
    hash.record(&("group", name))?;
    if seen.groups.insert(name.to_owned()) {
        if let Some(group) = data.item_groups.0.get(name) {
            group.bind(data, hash, seen)?;
        }
    }
    Ok(())
}

impl Group {
    fn targets(&self) -> impl Iterator<Item = &Target> {
        self.entries
            .iter()
            .flat_map(|e| std::iter::once(&e.target).chain(e.modifiers.iter()))
    }

    fn packaged(&self, data: &Catalog, seen: &mut BTreeSet<String>) -> bool {
        self.entries
            .iter()
            .any(|e| e.state.as_ref().is_some_and(|s| !s.parts().1.is_empty()))
            || self.targets().any(|target| match target {
                Target::Item(id) => packaged_item(data, id),
                Target::Group(name) => name != EMPTY && packaged_group(data, name, seen),
                Target::Inline(child) => child.packaged(data, seen),
            })
    }

    fn ranges(
        &self,
        data: &Catalog,
        times: [u32; 2],
        out: &mut Vec<(String, u32, u32)>,
        depth: u32,
    ) {
        if depth >= 64 {
            return;
        }
        let certain = self.collection;
        for entry in &self.entries {
            let count = entry.count.map(|n| n.max(0) as u32);
            let least = if certain && entry.probability >= 100 {
                times[0].saturating_mul(count[0])
            } else {
                0
            };
            let many = [least, times[1].saturating_mul(count[1])];
            match &entry.target {
                Target::Item(id) if id != "null" => {
                    let [low, high] = stack(data, id, entry.state.as_deref());
                    let (low, high) = (many[0].saturating_mul(low), many[1].saturating_mul(high));
                    match out.iter_mut().find(|row| row.0 == *id) {
                        Some(row) => {
                            row.1 = row.1.saturating_add(low);
                            row.2 = row.2.saturating_add(high);
                        }
                        None => out.push((id.clone(), low, high)),
                    }
                }
                Target::Item(_) => {}
                Target::Group(name) => {
                    if let Some(group) = data.item_groups.0.get(name) {
                        group.ranges(data, many, out, depth + 1);
                    }
                }
                Target::Inline(child) => child.ranges(data, many, out, depth + 1),
            }
        }
    }

    fn bind(&self, data: &Catalog, hash: &mut Fingerprint, seen: &mut Outputs) -> Result<()> {
        hash.record(&(
            self.ammo,
            self.magazine,
            self.collection,
            self.entries.len(),
        ))?;
        for entry in &self.entries {
            hash.record(&(
                entry.probability,
                entry.count,
                &entry.firearm,
                entry.modifiers.len(),
            ))?;
            if let Some(state) = &entry.state {
                let (rule, parts) = state.parts();
                hash.record(&(rule, &parts))?;
                for (group, id) in parts {
                    if group {
                        bind_named(data, id, hash, seen)?;
                    } else {
                        seen.items.insert(id.to_owned());
                    }
                }
            }
            for target in std::iter::once(&entry.target).chain(entry.modifiers.iter()) {
                match target {
                    Target::Item(id) => {
                        hash.record(&("item", id))?;
                        seen.items.insert(id.clone());
                    }
                    Target::Group(name) => bind_named(data, name, hash, seen)?,
                    Target::Inline(child) => child.bind(data, hash, seen)?,
                }
            }
        }
        Ok(())
    }
}

/// The pieces or charges of one copy of an item.
fn stack(
    data: &Catalog,
    id: &str,
    state: Option<&crate::mapgen::item_state::ItemModifier>,
) -> [u32; 2] {
    let Some(def) = data.item_definition(id).filter(|d| d.count_by_charges) else {
        return [1, 1];
    };
    let default = u32::from(def.default_charges.max(1));
    let [first, second] = state.map_or([-1, -1], |s| s.parts().0.charges);
    if [first, second] == [-1, -1] {
        return [default, default];
    }
    let low = first.max(0) as u32;
    let high = if second < 0 {
        default.max(low)
    } else {
        second as u32
    };
    [low.min(high).max(1), low.max(high).max(1)]
}
