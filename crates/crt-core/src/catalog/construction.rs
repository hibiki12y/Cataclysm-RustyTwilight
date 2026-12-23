//! What newer games read of a construction record: the condition flags and
//! the by-products of `construction::load` in BN. Older games never see it,
//! so none of it is part of the older site fingerprint.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result};
use serde_json::Value;

use super::{settlement::Construction, Catalog};
use crate::{fingerprint::Fingerprint, mapgen::ItemSource};

/// The part of a construction that games of the gate read. Bound by
/// [`Catalog::construction_hash`].
#[derive(Clone, Debug, Default)]
pub struct BuildRules {
    pub group: String,
    pub needs_diggable: bool,
    pub dark_craftable: bool,
    /// Some construction of the same group can be started in the dark.
    pub dark_group: bool,
    pub deny_flags: BTreeSet<String>,
    pub keep_items: bool,
    /// As written. A mod can name a group that this catalog did not load.
    pub byproducts: Option<Value>,
}

impl BuildRules {
    pub fn read(raw: &Value) -> Result<Self> {
        let flags = |key: &str| {
            raw.get(key)
                .map(super::string_set)
                .transpose()
                .with_context(|| format!("invalid {key}"))
                .map(Option::unwrap_or_default)
        };
        Ok(Self {
            group: raw["group"].as_str().unwrap_or_default().to_owned(),
            needs_diggable: raw["needs_diggable"].as_bool().unwrap_or(false),
            dark_craftable: raw["dark_craftable"].as_bool().unwrap_or(false),
            dark_group: false,
            deny_flags: flags("deny_flags")?,
            keep_items: flags("post_flags")?.contains("keep_items"),
            byproducts: raw.get("byproducts").cloned(),
        })
    }
}

/// Read every construction. BN asks `player_can_see_to_build` of the whole
/// group, so also a record that CRT does not accept can let its group start
/// in the dark.
pub(super) fn resolve_builds(
    rows: impl IntoIterator<Item = (String, Value)>,
) -> Result<BTreeMap<String, Construction>> {
    let mut builds = BTreeMap::new();
    let mut dark = BTreeSet::new();
    for (id, row) in rows {
        if row["dark_craftable"].as_bool() == Some(true) {
            dark.extend(row["group"].as_str().map(str::to_owned));
        }
        if let Some(build) = Construction::read(row)? {
            builds.insert(id, build);
        }
    }
    for build in builds.values_mut() {
        build.rules.dark_group = dark.contains(&build.rules.group);
    }
    Ok(builds)
}

/// Item migrations also rename the items that a by-product names directly.
/// Named groups are migrated with the other groups.
pub(super) fn migrate_byproducts(
    builds: &mut BTreeMap<String, Construction>,
    edits: &[(String, String)],
) {
    fn apply(value: &mut Value, ids: &BTreeMap<&str, &str>) {
        match value {
            Value::Array(list) => list.iter_mut().for_each(|v| apply(v, ids)),
            Value::Object(map) => {
                for (key, child) in map {
                    match child {
                        Value::String(name) if key == "item" => {
                            if let Some(&new) = ids.get(name.as_str()) {
                                *name = new.to_owned();
                            }
                        }
                        _ => apply(child, ids),
                    }
                }
            }
            _ => {}
        }
    }
    let mut ids = BTreeMap::new();
    for (before, after) in edits.iter().rev() {
        let end = ids.get(after.as_str()).copied().unwrap_or(after.as_str());
        ids.insert(before.as_str(), end);
    }
    for build in builds.values_mut() {
        if let Some(raw) = &mut build.rules.byproducts {
            apply(raw, &ids);
        }
    }
}

impl Catalog {
    /// The group of by-products, or an error if CRT cannot make them. None:
    /// nothing drops.
    pub(crate) fn byproducts(&self, plan: &Construction) -> Result<Option<ItemSource>> {
        match &plan.rules.byproducts {
            Some(raw) => ItemSource::of_byproducts(self, raw).context("unsupported construction"),
            None => Ok(None),
        }
    }

    /// Item id, least and most pieces or charges, for the menu.
    pub fn byproduct_ranges(&self, plan: &Construction) -> Vec<(String, u32, u32)> {
        match self.byproducts(plan) {
            Ok(Some(source)) => source.ranges(self),
            _ => Vec::new(),
        }
    }

    /// Extend the site rules by the conditions and by-products of
    /// construction. Older games neither use nor record it.
    pub(crate) fn construction_hash(&self, site: u64) -> Result<u64> {
        let mut hash = Fingerprint::new();
        hash.record(&("construction", site))?;
        let mut seen = crate::mapgen::Outputs::default();
        for plan in self.constructions() {
            let r = &plan.rules;
            hash.record(&(
                &plan.id,
                &r.group,
                r.needs_diggable,
                r.dark_craftable,
                r.dark_group,
                &r.deny_flags,
                r.keep_items,
                &r.byproducts,
            ))?;
            // A group that cannot be made is refused when it is used.
            if let Ok(Some(source)) = self.byproducts(plan) {
                source.bind(self, &mut hash, &mut seen)?;
            }
        }
        for terrain in self.terrains() {
            if terrain.diggable {
                hash.record(&("diggable", &terrain.id))?;
            }
        }
        // Creation, stacking, placing and loading read these of each item
        // that can come out.
        for id in seen.items() {
            let Some(def) = self.item_definition(id) else {
                continue;
            };
            let vessel = def.default_container.as_deref();
            hash.record(&(
                (
                    &def.id,
                    def.count_by_charges,
                    def.default_charges,
                    def.volume_ml,
                    def.stack_size,
                    def.liquid,
                    self.spawn_enabled(crate::SpawnKind::Item, id),
                ),
                (
                    def.flags.contains("NO_DROP"),
                    def.flags.contains("DESTROY_ON_DROP"),
                    def.spills_milk,
                    self.item_kind(id)
                        .and_then(|k| self.ammo_stats(k))
                        .is_some(),
                    def.tool_capacity,
                    def.tool_initial,
                    def.battery.map(|b| (b.capacity, b.initial)),
                ),
                (
                    vessel,
                    vessel
                        .and_then(|v| self.item_definition(v))
                        .and_then(|v| v.container)
                        .map(|c| c.capacity_ml),
                ),
            ))?;
        }
        self.bind_drop_sites(&mut hash)?;
        Ok(hash.finish())
    }
}
