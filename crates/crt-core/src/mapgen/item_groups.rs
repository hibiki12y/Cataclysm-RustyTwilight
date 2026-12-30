//! Project BN item groups onto item ids and quantities before containers, charges and damage.
//! See Item_factory::load_item_group and Item_group::create in the BN checkout.

mod bind;
pub(crate) use bind::Outputs;
mod text;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use serde_json::Value;

use super::{
    check_cycles,
    firearms::Loot,
    item_state::{ItemModifier, Layer, Origin},
    known::Known,
};
use crate::{catalog::optional::Row, random::Random, Catalog};

const EMPTY: &str = "EMPTY_GROUP";

/// One entry: its group, whether that is a collection, the kind and id of the
/// target, the weight and the count.
pub(crate) type DrawRule<'a> = (&'a str, bool, &'static str, &'a str, u32, [i32; 2]);

#[derive(Debug, Default)]
pub(crate) struct ItemGroups(BTreeMap<String, Group>);

/// The `item` member of BN's `items` and `place_items`. Strings can also name individual items.
#[derive(Debug, Deserialize)]
#[serde(try_from = "Value")]
pub struct ItemSource(Source);

#[derive(Debug)]
enum Source {
    Named(String),
    Inline(Group),
}

#[derive(Debug)]
enum Target {
    Item(String),
    Group(String),
    Inline(Group),
}

#[derive(Debug)]
struct Entry {
    target: Target,
    modifiers: Box<[Target]>,
    firearm: Option<Box<super::GunModifier>>,
    /// The same modifier for other items. Without one the item is packaged.
    state: Option<Arc<ItemModifier>>,
    // Only the optional character loader retains packaging, ammo and charges.
    outfit: Option<Box<Value>>,
    probability: u32,
    count: [i32; 2],
}

#[derive(Debug, Default)]
struct Group {
    ammo: u8,
    magazine: u8,
    collection: bool,
    entries: Vec<Entry>,
    total: u64,
}

fn id(value: &Value) -> Result<&str> {
    value
        .as_str()
        .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
        .context("expected a non-empty item or group id")
}

fn number(value: &Value) -> Result<i32> {
    value
        .as_i64()
        .and_then(|n| n.try_into().ok())
        .context("expected an integer")
}

fn list<'a>(value: &'a Value, name: &str) -> Result<&'a [Value]> {
    match value.get(name) {
        None => Ok(&[]),
        Some(Value::Array(entries)) => Ok(entries),
        Some(_) => bail!("expected an array for {name}"),
    }
}

impl Entry {
    fn inherit(&mut self, ammo: u8, magazine: u8) {
        if ammo == 0 && magazine == 0 {
            return;
        }
        if let Target::Inline(group) = &mut self.target {
            for entry in &mut group.entries {
                entry.inherit(ammo, magazine);
            }
        } else {
            let rule = self.firearm.get_or_insert_with(Default::default);
            rule.ammo = ammo;
            rule.magazine = magazine;
            Arc::make_mut(self.state.get_or_insert_with(Default::default)).rule = (**rule).clone();
        }
    }

    /// These ids belong to the generated item, so validate them without dropping extra
    /// loose items on the map. Only contents can combine several item and group ids.
    fn modifiers(value: &Value) -> Result<Box<[Target]>> {
        let mut refs = Vec::new();
        for (item, group, many) in [
            ("ammo-item", "ammo-group", false),
            ("container-item", "container-group", false),
            ("contents-item", "contents-group", true),
        ] {
            ensure!(
                many || value.get(item).is_none() || value.get(group).is_none(),
                "cannot combine {item} and {group}"
            );
            for key in [item, group] {
                let Some(raw) = value.get(key) else { continue };
                let names = match raw {
                    Value::Array(names) if many => names.as_slice(),
                    _ => std::slice::from_ref(raw),
                };
                for name in names {
                    let name = id(name).context(key)?.to_owned();
                    refs.push(if key == item {
                        Target::Item(name)
                    } else {
                        Target::Group(name)
                    });
                }
            }
        }
        Ok(refs.into_boxed_slice())
    }

    fn parse(value: &Value, field: &str, outfit: bool) -> Result<Option<Self>> {
        // Only items/groups accept shorthand strings and [id, weight] pairs.
        let (target, probability) = if let Value::Object(obj) = value {
            if !obj.is_empty() && obj.keys().all(|key| key.starts_with("//")) {
                return Ok(None);
            }
            let probability = value.get("prob").map(number).transpose()?.unwrap_or(100);
            // BN discards nonpositive weights before checking references. The checkout
            // deliberately includes missing item ids with prob=0 in player_crafted.
            if probability <= 0 {
                return Ok(None);
            }
            let target = match (
                value.get("item"),
                value.get("group"),
                value.get("collection"),
                value.get("distribution"),
            ) {
                (Some(item), None, None, None) => Target::Item(id(item)?.into()),
                (None, Some(group), None, None) => Target::Group(id(group)?.into()),
                (None, None, Some(_), None) => {
                    Target::Inline(Group::nested(list(value, "collection")?, true, outfit)?)
                }
                (None, None, None, Some(_)) => {
                    Target::Inline(Group::nested(list(value, "distribution")?, false, outfit)?)
                }
                _ => bail!("expected exactly one item, group, collection or distribution"),
            };
            (target, probability)
        } else {
            ensure!(field != "entries", "expected item group entry object");
            let (name, probability) = match value {
                Value::Array(pair) if pair.len() == 2 => (id(&pair[0])?, number(&pair[1])?),
                Value::String(_) if field != "old" => (id(value)?, 100),
                _ => bail!("invalid {field} shorthand in item group"),
            };
            if probability <= 0 {
                return Ok(None);
            }
            let target = if field == "groups" {
                Target::Group(name.into())
            } else {
                Target::Item(name.into())
            };
            (target, probability)
        };
        let mut count = [1, 1];
        if !matches!(target, Target::Inline(_)) {
            count = match value.get("count") {
                None => count,
                Some(Value::Array(pair)) if pair.len() == 2 => {
                    [number(&pair[0])?, number(&pair[1])?]
                }
                Some(n) => [number(n).context("invalid item count")?; 2],
            };
            for (i, key) in ["count-min", "count-max"].iter().enumerate() {
                if let Some(value) = value.get(*key) {
                    count[i] = number(value)?;
                }
            }
            count.sort_unstable();
            // A loose item's quantity occupies one preview entry at any size.
            // A group count runs the draw repeatedly, so keep that work bounded.
            if matches!(target, Target::Group(_)) {
                ensure!(
                    count[1] <= i32::from(u16::MAX),
                    "item group count too large"
                );
            }
        }
        let details = (outfit
            && value.is_object()
            && (matches!(target, Target::Item(_)) || value.get("custom-flags").is_some()))
        .then(|| Box::new(value.clone()));
        let firearm = super::GunModifier::read(value).map(Box::new);
        Ok(Some(Self {
            target,
            modifiers: Self::modifiers(value)?,
            state: firearm
                .as_deref()
                .map(|rule| Arc::new(ItemModifier::read(value, rule))),
            firearm,
            outfit: details,
            probability: probability as u32,
            count,
        }))
    }

    fn count(&self, rng: &mut Random) -> u32 {
        let [lo, hi] = self.count;
        let n = if lo == hi {
            i64::from(lo)
        } else {
            i64::from(lo) + rng.below(u64::from(hi.abs_diff(lo)) + 1) as i64
        };
        // Single_item_creator::create only spawns while cnt > 0.
        n.max(0) as u32
    }
}

impl Group {
    fn nested(values: &[Value], collection: bool, outfit: bool) -> Result<Self> {
        let mut group = Self {
            collection,
            ..Self::default()
        };
        group.extend(values, "entries", outfit)?;
        Ok(group)
    }

    fn extend(&mut self, values: &[Value], field: &str, outfit: bool) -> Result<()> {
        for (i, value) in values.iter().enumerate() {
            if let Some(entry) = Entry::parse(value, field, outfit)
                .with_context(|| format!("{field} entry {}", i + 1))?
            {
                self.push(entry);
            }
        }
        Ok(())
    }

    fn push(&mut self, mut entry: Entry) {
        if self.collection {
            entry.probability = entry.probability.min(100);
        }
        entry.inherit(self.ammo, self.magazine);
        self.total += u64::from(entry.probability);
        self.entries.push(entry);
    }

    fn load(value: &Value, default: &str, previous: Option<Self>, outfit: bool) -> Result<Self> {
        let object = value.as_object().context("expected an item group object")?;
        for key in object.keys() {
            ensure!(
                key.starts_with("//")
                    || matches!(
                        key.as_str(),
                        "id" | "type"
                            | "subtype"
                            | "items"
                            | "groups"
                            | "entries"
                            | "delete"
                            | "ammo"
                            | "magazine"
                            | "purge"
                    ),
                "unknown item group field {key:?}"
            );
        }
        let subtype = value.get("subtype").map(id).transpose()?.unwrap_or(default);
        let collection = match subtype {
            "old" | "distribution" => false,
            "collection" => true,
            _ => bail!("unknown item group subtype {subtype:?}"),
        };
        for key in ["ammo", "magazine"] {
            if let Some(p) = value.get(key) {
                ensure!((0..=100).contains(&number(p)?), "invalid {key} percentage");
            }
        }
        let purge = value
            .get("purge")
            .map(|p| p.as_bool().context("invalid purge"))
            .transpose()?
            .unwrap_or(false);
        let mut group = previous.filter(|_| !purge).unwrap_or_else(|| Self {
            collection,
            ammo: value["ammo"].as_u64().unwrap_or(0) as u8,
            magazine: value["magazine"].as_u64().unwrap_or(0) as u8,
            ..Self::default()
        });
        ensure!(
            group.collection == collection,
            "item group type changed without purge"
        );
        if subtype == "old" {
            group.extend(list(value, "items")?, "old", outfit)?;
            return Ok(group);
        }
        for key in ["entries", "items", "groups"] {
            group.extend(list(value, key)?, key, outfit)?;
        }
        // BN's remove_specific_* methods delete just the first direct match.
        for deletion in list(value, "delete")? {
            let target = match (deletion.get("item"), deletion.get("group")) {
                (Some(item), None) => Target::Item(id(item)?.into()),
                (None, Some(group)) => Target::Group(id(group)?.into()),
                _ => bail!("invalid item group deletion"),
            };
            if let Some(index) = group
                .entries
                .iter()
                .position(|e| match (&e.target, &target) {
                    (Target::Item(a), Target::Item(b)) | (Target::Group(a), Target::Group(b)) => {
                        a == b
                    }
                    _ => false,
                })
            {
                group.total -= u64::from(group.entries.remove(index).probability);
            }
        }
        Ok(group)
    }

    fn validate<'a>(
        &'a self,
        has_item: &dyn Fn(&str) -> bool,
        groups: &ItemGroups,
        edges: &mut Vec<&'a String>,
    ) -> Result<()> {
        for target in self
            .entries
            .iter()
            .flat_map(|entry| std::iter::once(&entry.target).chain(entry.modifiers.iter()))
        {
            match target {
                Target::Item(name) => {
                    ensure!(name == "null" || has_item(name), "unknown item {name}")
                }
                Target::Group(name) => {
                    ensure!(groups.contains(name), "unknown item group {name}");
                    edges.push(name);
                }
                Target::Inline(group) => group.validate(has_item, groups, edges)?,
            }
        }
        Ok(())
    }
}

impl ItemGroups {
    /// Item_factory applies replacements in declaration order, including
    /// references inside nested collections and distributions.
    pub(crate) fn migrate(&mut self, edits: &[(String, String)]) {
        fn apply(group: &mut Group, ids: &BTreeMap<&str, &str>) {
            for entry in &mut group.entries {
                if let Some(id) = entry.firearm.as_mut().and_then(|r| r.ammo_item.as_mut()) {
                    if let Some(&new) = ids.get(id.as_str()) {
                        *id = new.to_owned();
                    }
                }
                if let Some(state) = &mut entry.state {
                    Arc::make_mut(state).rename(|id| ids.get(id).map(|&new| new.to_owned()));
                }
                for target in std::iter::once(&mut entry.target).chain(entry.modifiers.iter_mut()) {
                    match target {
                        Target::Item(name) => {
                            if let Some(new) = ids.get(name.as_str()) {
                                *name = (*new).to_owned();
                            }
                        }
                        Target::Inline(child) => apply(child, ids),
                        Target::Group(_) => {}
                    }
                }
            }
        }
        if edits.is_empty() {
            return;
        }
        let mut ids = BTreeMap::new();
        for (before, after) in edits.iter().rev() {
            let end = ids.get(after.as_str()).copied().unwrap_or(after.as_str());
            ids.insert(before.as_str(), end);
        }
        for group in self.0.values_mut() {
            apply(group, &ids);
        }
    }

    pub(crate) fn add(&mut self, row: &Row) -> Result<()> {
        let usual = row
            .checked()
            .and_then(|record| serde_json::from_str(record.text()).ok());
        if let Some(text::Named { id, group }) = usual {
            // A repeated id edits the older group.
            if let std::collections::btree_map::Entry::Vacant(slot) = self.0.entry(id) {
                slot.insert(group);
                return Ok(());
            }
        }
        self.insert(&row.value_without(|_| false)?, false)
    }

    pub(crate) fn insert(&mut self, value: &Value, outfit: bool) -> Result<()> {
        let name = id(&value["id"])?;
        let group = Group::load(value, "old", self.0.remove(name), outfit)
            .with_context(|| format!("item group {name}"))?;
        self.0.insert(name.into(), group);
        Ok(())
    }

    /// Use mapgen's distribution and collection rules while retaining the
    /// selected item's original metadata for character creation.
    pub(crate) fn outfit(
        &self,
        source: &Value,
        rng: &mut Random,
        remaining: &mut usize,
        group_flags: bool,
    ) -> Result<Vec<(String, u32, Value)>> {
        let mut draw = Draw::new(self, rng, remaining);
        let mut selected = Vec::new();
        draw.outfit = Some(&mut selected);
        draw.group_flags = group_flags;
        if let Some(name) = source.as_str() {
            draw.named(name, 0)?;
        } else {
            let group = Group::load(source, "collection", None, true)?;
            draw.group(&group, 0)?;
        }
        Ok(selected)
    }

    /// The items of a profession as BN creates them, each with its package
    /// and with everything that BN puts inside.
    pub(crate) fn outfit_pieces(
        &self,
        data: &Catalog,
        source: &Value,
        rng: &mut Random,
    ) -> Result<Vec<super::FoundPiece>> {
        let mut remaining = usize::from(u16::MAX);
        let mut draw = Draw::new(self, rng, &mut remaining);
        draw.states = Some(Vec::new());
        if let Some(name) = source.as_str() {
            draw.named(name, 0)?;
        } else {
            draw.group(&Group::load(source, "collection", None, true)?, 0)?;
        }
        let from = Origin {
            groups: self,
            profession: true,
        };
        let mut pieces = Vec::new();
        for row in draw.into_loot() {
            for _ in 0..row.count {
                pieces.push(row.resolve_from(data, from, rng)?);
            }
        }
        Ok(pieces)
    }

    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    /// Quest membership is independent of a loot draw. Traverse only the
    /// actual items, excluding packaging and zero-probability entries.
    /// The names that start with `prefix`, in order.
    pub(crate) fn names_starting(&self, prefix: &str) -> Vec<&str> {
        let names = self.0.keys().map(String::as_str);
        names.filter(|name| name.starts_with(prefix)).collect()
    }

    pub(crate) fn members(&self, name: &str) -> Option<Vec<String>> {
        let mut seen = BTreeSet::from([name]);
        let mut todo = vec![self.0.get(name)?];
        let mut members = BTreeSet::new();
        while let Some(group) = todo.pop() {
            for entry in &group.entries {
                if entry.probability == 0 || entry.count[1] <= 0 {
                    continue;
                }
                match &entry.target {
                    Target::Item(id) if id != "null" => {
                        members.insert(id.clone());
                    }
                    Target::Group(id) if id != EMPTY && seen.insert(id) => {
                        todo.push(self.0.get(id)?)
                    }
                    Target::Inline(child) => todo.push(child),
                    _ => {}
                }
            }
        }
        (!members.is_empty()).then(|| members.into_iter().collect())
    }

    /// Everything that decides what [`Self::roll`] can give: every group
    /// reached from this one with its kind, weights and counts.
    pub(crate) fn draw_rules<'a>(&'a self, name: &'a str) -> Vec<DrawRule<'a>> {
        let mut seen = std::collections::BTreeSet::from([name]);
        let mut todo: Vec<_> = self.0.get(name).map(|g| (name, g)).into_iter().collect();
        let mut rules = Vec::new();
        while let Some((name, group)) = todo.pop() {
            for entry in &group.entries {
                let (target, id) = match &entry.target {
                    Target::Item(id) => ("item", id.as_str()),
                    Target::Group(id) => {
                        if let Some(next) = self.0.get(id).filter(|_| seen.insert(id)) {
                            todo.push((id, next));
                        }
                        ("group", id.as_str())
                    }
                    Target::Inline(child) => {
                        todo.push(("", child));
                        ("inline", "")
                    }
                };
                rules.push((
                    name,
                    group.collection,
                    target,
                    id,
                    entry.probability,
                    entry.count,
                ));
            }
        }
        rules
    }

    pub(crate) fn contains(&self, name: &str) -> bool {
        name == EMPTY || self.0.contains_key(name)
    }

    /// A fixed item in a class outfit can be supplied in a wearable holder.
    /// Only an unambiguous, single-copy declaration proves that association.
    pub(crate) fn outfit_container(&self, group: &str, item: &str) -> Option<&str> {
        let group = self.0.get(group).filter(|group| group.collection)?;
        let mut entries = group
            .entries
            .iter()
            .filter(|entry| matches!(&entry.target, Target::Item(id) if id == item));
        let entry = entries.next()?;
        if entries.next().is_some() || entry.count != [1, 1] || entry.probability < 100 {
            return None;
        }
        entry.state.as_deref()?.fixed_container()
    }

    pub(crate) fn validate(&self, catalog: &Catalog) -> Result<()> {
        // The groups name each item several times.
        let items: BTreeSet<_> = catalog.item_ids().collect();
        let has_item = |id: &str| items.contains(id);
        let mut edges = BTreeMap::new();
        for (name, group) in &self.0 {
            let links = edges.entry(name.clone()).or_insert_with(Vec::new);
            group
                .validate(&has_item, self, links)
                .with_context(|| format!("item group {name}"))?;
        }
        check_cycles("item group", &edges, |links| links.iter().copied())
    }

    pub(crate) fn roll(
        &self,
        name: &str,
        rng: &mut Random,
        remaining: &mut usize,
    ) -> Result<Vec<(String, u32)>> {
        let mut draw = Draw::new(self, rng, remaining);
        draw.named(name, 0)?;
        Ok(draw.items)
    }

    /// The same draw as [`Self::roll`], with the state that BN would give
    /// each item.
    pub(super) fn loot(
        &self,
        name: &str,
        rng: &mut Random,
        remaining: &mut usize,
    ) -> Result<Vec<Loot>> {
        let mut draw = Draw::new(self, rng, remaining);
        draw.states = Some(Vec::new());
        draw.named(name, 0)?;
        Ok(draw.into_loot())
    }
}

impl Catalog {
    /// One draw of a group outside map generation, like BN
    /// `map::put_items_from_loc`: no spawn rate applies. Empty for a group that
    /// this catalog does not have.
    pub(crate) fn forage_loot(
        &self,
        group: &str,
        at: crate::Point,
        rng: &mut Random,
    ) -> Result<Vec<super::Spawn>> {
        if !self.item_groups.contains(group) {
            return Ok(Vec::new());
        }
        let mut out = super::spawn::SpawnRolls::default();
        let items = self.item_groups.loot(group, rng, &mut out.group_budget)?;
        // `place` counts every item but the first.
        out.reserve(u16::from(!items.is_empty()))?;
        let rule = super::spawn_rates::RateRule::Loot(Some(100));
        super::loot::place(&mut out, at, items, self, rng, 0, rule)?;
        Ok(out.spawns)
    }

    /// BN loads death drops as distributions by default. Unlike mapgen's
    /// `items`, a string can only name a group, even if an item has that id.
    pub(crate) fn roll_death_drops(
        &self,
        named: Option<&str>,
        extra: &[Value],
        rng: &mut Random,
    ) -> Result<Vec<(String, u32)>> {
        let mut budget = usize::from(u16::MAX);
        let mut draw = Draw::new(&self.item_groups, rng, &mut budget);
        self.draw_death_drops(&mut draw, named, extra)?;
        Ok(draw.items)
    }

    /// As [`Self::roll_death_drops`], retaining per-item BN modifier layers
    /// (damage, charges, containers and contents).
    pub(super) fn roll_death_drops_loot(
        &self,
        named: Option<&str>,
        extra: &[Value],
        rng: &mut Random,
    ) -> Result<Vec<Loot>> {
        let mut budget = usize::from(u16::MAX);
        let mut draw = Draw::new(&self.item_groups, rng, &mut budget);
        draw.states = Some(Vec::new());
        self.draw_death_drops(&mut draw, named, extra)?;
        Ok(draw.into_loot())
    }

    fn draw_death_drops(
        &self,
        draw: &mut Draw<'_>,
        named: Option<&str>,
        extra: &[Value],
    ) -> Result<()> {
        if let Some(name) = named {
            draw.named(name, 0)?;
        }
        for value in extra {
            let group = match value {
                Value::String(name) => {
                    draw.named(name, 0)?;
                    continue;
                }
                Value::Array(entries) => Group::nested(entries, false, false)?,
                _ => Group::load(value, "distribution", None, false)?,
            };
            group.validate(&|id| self.has_item(id), &self.item_groups, &mut Vec::new())?;
            draw.group(&group, 0)?;
        }
        Ok(())
    }
}

impl Catalog {
    /// BN's `Item_group::create_single`, which fills shops: one item or none,
    /// whatever `count` says. A collection ends at its first hit. Items that a
    /// mod has blacklisted are not in the group, as in BN.
    pub(crate) fn draw_one(&self, group: &str, rng: &mut Random) -> Option<String> {
        self.one(self.item_groups.0.get(group)?, rng, 0)
    }

    /// Whether BN takes this entry out of its group: a blacklisted item, or a
    /// group written in place that has nothing else.
    fn removed(&self, entry: &Entry) -> bool {
        match &entry.target {
            Target::Item(name) => !self.spawn_enabled(crate::SpawnKind::Item, name),
            Target::Inline(inner) => {
                !inner.entries.is_empty() && inner.entries.iter().all(|e| self.removed(e))
            }
            Target::Group(_) => false,
        }
    }

    fn one(&self, group: &Group, rng: &mut Random, depth: u32) -> Option<String> {
        if depth >= 64 {
            return None;
        }
        let mut entries = group.entries.iter().filter(|entry| !self.removed(entry));
        let entry = if group.collection {
            entries.find(|entry| {
                entry.probability >= 100 || rng.below(100) < u64::from(entry.probability)
            })?
        } else {
            let total = entries.clone().map(|e| u64::from(e.probability)).sum();
            if total == 0 {
                return None;
            }
            let mut ticket = rng.below(total);
            entries.find(|entry| {
                let weight = u64::from(entry.probability);
                let hit = ticket < weight;
                ticket = ticket.saturating_sub(weight);
                hit
            })?
        };
        match &entry.target {
            Target::Item(name) => (name != "null").then(|| name.clone()),
            Target::Group(name) => self.one(self.item_groups.0.get(name)?, rng, depth + 1),
            Target::Inline(inner) => self.one(inner, rng, depth + 1),
        }
    }
}

impl TryFrom<Value> for ItemSource {
    type Error = anyhow::Error;

    fn try_from(value: Value) -> Result<Self> {
        Ok(Self(match &value {
            Value::String(_) => Source::Named(id(&value)?.into()),
            Value::Array(entries) => Source::Inline(Group::nested(entries, true, false)?),
            _ => Source::Inline(Group::load(&value, "collection", None, false)?),
        }))
    }
}

impl ItemSource {
    pub(super) fn validate(&self, catalog: Known) -> Result<()> {
        match &self.0 {
            Source::Named(name) => ensure!(
                catalog.item_groups.contains(name) || catalog.has_item(name),
                "unknown item group or item {name}"
            ),
            Source::Inline(group) => group.validate(
                &|id| catalog.has_item(id),
                &catalog.item_groups,
                &mut Vec::new(),
            )?,
        }
        Ok(())
    }

    pub(super) fn roll(
        &self,
        catalog: &Catalog,
        rng: &mut Random,
        remaining: &mut usize,
    ) -> Result<Vec<(String, u32)>> {
        let groups = &catalog.item_groups;
        match &self.0 {
            Source::Named(name) if !groups.contains(name) && catalog.has_item(name) => {
                Ok(vec![(name.clone(), 1)])
            }
            Source::Named(name) => groups.roll(name, rng, remaining),
            Source::Inline(group) => {
                let mut draw = Draw::new(groups, rng, remaining);
                draw.group(group, 0)?;
                Ok(draw.items)
            }
        }
    }

    pub(super) fn loot(
        &self,
        catalog: &Catalog,
        rng: &mut Random,
        remaining: &mut usize,
    ) -> Result<Vec<Loot>> {
        let mut draw = Draw::new(&catalog.item_groups, rng, remaining);
        draw.states = Some(Vec::new());
        match &self.0 {
            Source::Named(name) if !draw.groups.contains(name) && catalog.has_item(name) => {
                draw.items.push((name.clone(), 1));
            }
            Source::Named(name) => draw.named(name, 0)?,
            Source::Inline(group) => draw.group(group, 0)?,
        }
        Ok(draw.into_loot())
    }

    /// The items of one draw as BN creates them, at most `most` of them.
    pub(crate) fn pieces(
        &self,
        catalog: &Catalog,
        rng: &mut Random,
        most: usize,
    ) -> Result<Vec<super::FoundPiece>> {
        self.validate(catalog.into())?;
        let mut out = vec![];
        for row in self.loot(catalog, rng, &mut usize::from(u16::MAX))? {
            for _ in 0..(row.count as usize).min(most - out.len()) {
                out.push(row.resolve(catalog, rng)?);
            }
        }
        Ok(out)
    }

    /// Whether the source names an item. BN adds that item without a group.
    pub(super) fn is_item(&self, catalog: &Catalog) -> bool {
        matches!(&self.0, Source::Named(name) if !catalog.item_groups.contains(name))
    }

    pub(super) fn named_group(name: String) -> Self {
        Self(Source::Named(name))
    }

    /// Draw one complete supply from a fresh stream. Preserve separate entries on the same tile.
    pub fn generate(&self, catalog: &Catalog, seed: u64) -> Result<Vec<(String, u32)>> {
        self.validate(catalog.into())?;
        self.roll(catalog, &mut Random(seed), &mut usize::from(u16::MAX))
    }
}

/// Bound nested group expansion even when all reached groups are empty.
struct Draw<'a> {
    groups: &'a ItemGroups,
    rng: &'a mut Random,
    remaining: &'a mut usize,
    items: Vec<(String, u32)>,
    /// The modifiers of each item, inside out.
    states: Option<Vec<(Vec<super::GunModifier>, Vec<Layer>)>>,
    outfit: Option<&'a mut Vec<(String, u32, Value)>>,
    group_flags: bool,
}

impl<'a> Draw<'a> {
    fn new(groups: &'a ItemGroups, rng: &'a mut Random, remaining: &'a mut usize) -> Self {
        Self {
            groups,
            rng,
            remaining,
            items: Vec::new(),
            states: None,
            outfit: None,
            group_flags: false,
        }
    }

    fn into_loot(self) -> Vec<Loot> {
        let mut states = self.states.unwrap_or_default().into_iter();
        self.items
            .into_iter()
            .map(|(id, count)| {
                let (modifiers, layers) = states.next().unwrap_or_default();
                Loot {
                    id,
                    count,
                    modifiers,
                    layers,
                }
            })
            .collect()
    }

    fn named(&mut self, name: &str, depth: u32) -> Result<()> {
        if let Some(group) = self.groups.0.get(name) {
            self.group(group, depth)
        } else {
            ensure!(name == EMPTY, "unknown item group {name}");
            Ok(())
        }
    }

    fn group(&mut self, group: &Group, depth: u32) -> Result<()> {
        ensure!(depth < 64, "item group nesting too deep");
        if group.entries.is_empty() {
            return Ok(());
        }
        *self.remaining = self
            .remaining
            .checked_sub(group.entries.len())
            .context("item group expansion too large")?;
        let mut ticket = if group.collection {
            0
        } else {
            self.rng.below(group.total)
        };
        for entry in &group.entries {
            let weight = u64::from(entry.probability);
            if group.collection {
                if weight < 100 && self.rng.below(100) >= weight {
                    continue;
                }
            } else if ticket >= weight {
                ticket -= weight;
                continue;
            }
            let count = entry.count(self.rng);
            let start = self.items.len();
            let first = self.outfit.as_ref().map_or(0, |items| items.len());
            match &entry.target {
                Target::Item(name) if count > 0 && name != "null" => {
                    if let Some(outfit) = self.outfit.as_mut() {
                        outfit.push((
                            name.clone(),
                            count,
                            entry.outfit.as_deref().cloned().unwrap_or_default(),
                        ));
                    } else {
                        self.items.push((name.clone(), count));
                    }
                }
                Target::Item(_) => {}
                Target::Group(name) => {
                    *self.remaining = self
                        .remaining
                        .checked_sub(count as usize)
                        .context("item group expansion too large")?;
                    for _ in 0..count {
                        self.named(name, depth + 1)?;
                    }
                }
                Target::Inline(inner) => self.group(inner, depth + 1)?,
            }
            // A modifier on a group belongs to each item that draw returned,
            // including an already packaged item such as a charged headset.
            if self.group_flags && matches!(entry.target, Target::Group(_)) {
                if let Some(flags) = entry.outfit.as_deref().and_then(|v| v.get("custom-flags")) {
                    let flags = flags.as_array().context("expected outfit flags")?;
                    let outfit = self.outfit.as_mut().context("missing outfit")?;
                    for (_, _, item) in &mut outfit[first..] {
                        if item["custom-flags"].is_null() {
                            item["custom-flags"] = Value::Array(Vec::new());
                        }
                        item["custom-flags"]
                            .as_array_mut()
                            .context("expected item flags")?
                            .extend_from_slice(flags);
                    }
                }
            }
            if let Some(rows) = &mut self.states {
                rows.resize_with(self.items.len(), Default::default);
                for (guns, layers) in &mut rows[start..] {
                    guns.extend(entry.firearm.as_deref().cloned());
                    // BN keeps no modifier for a nested collection.
                    if !matches!(entry.target, Target::Inline(_)) {
                        layers.push(entry.state.clone().map_or(Layer::Package, Layer::Modify));
                    }
                }
            }
            if !group.collection {
                break;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn catalog(defs: Vec<Value>) -> Result<Catalog> {
        let mut records = vec![
            json!({"type":"terrain","id":"t","name":"t","symbol":".","move_cost":2}),
            json!({"type":"GENERIC","id":"wood"}),
            json!({"type":"GENERIC","id":"stone"}),
        ];
        for mut entry in defs {
            entry["type"] = json!("item_group");
            records.push(entry);
        }
        Catalog::from_json(&serde_json::to_string(&records)?)
    }

    fn draw(data: &Catalog, value: Value, seed: u64) -> Result<Vec<(String, u32)>> {
        let source: ItemSource = serde_json::from_value(value)?;
        source.generate(data, seed)
    }

    /// One distribution ticket selects one entry. Group ids win over coincident item ids.
    #[test]
    fn legacy_and_modern_weights_share_the_same_tickets() {
        let data = catalog(vec![
            json!({"id":"wood","items":[["stone",1],{"item":"wood","prob":2}]}),
            json!({"id":"modern","subtype":"distribution","entries":[{"item":"stone","prob":1}],
                   "items":[["wood",2]]}),
        ])
        .unwrap();
        for (seed, expected) in [(0, "wood"), (1, "wood"), (3, "stone")] {
            for id in ["wood", "modern"] {
                assert_eq!(
                    draw(&data, json!(id), seed).unwrap(),
                    [(expected.to_owned(), 1)]
                );
            }
        }
        assert_eq!(
            draw(&data, json!("stone"), 42).unwrap(),
            [("stone".into(), 1)]
        );
    }

    /// Seed zero yields 35 then 0. Each collection entry gets its own percentage check.
    #[test]
    fn collection_rolls_independently_and_preserves_order() {
        let data = catalog(vec![]).unwrap();
        let entries = json!([
            {"item":"stone","prob":35},
            {"item":"wood","prob":1,"count":[2,2]},
            {"item":"stone","prob":150},
            {"item":"wood","count":-1},
            {"item":"null"}
        ]);
        let expected = [("wood".to_owned(), 2), ("stone".to_owned(), 1)];
        assert_eq!(draw(&data, entries.clone(), 0).unwrap(), expected);
        assert_eq!(
            draw(&data, json!({"entries": entries}), 0).unwrap(),
            expected
        );
    }

    /// Repeated groups redraw their contents, while a repeated item keeps one combined count.
    #[test]
    fn nested_group_counts_are_independent_draws() {
        let data = catalog(vec![
            json!({"id":"pair","subtype":"distribution","items":[["wood",1],["stone",1]]}),
            json!({"id":"kit","subtype":"collection",
                   "entries":[{"collection":[{"group":"pair","count":2}]}],
                   "items":[{"item":"wood","count":1,"count-min":4,"count-max":4}],
                   "groups":["EMPTY_GROUP",["pair",100]]}),
        ])
        .unwrap();
        assert_eq!(
            draw(&data, json!("kit"), 0).unwrap(),
            [
                ("stone".into(), 1),
                ("wood".into(), 1),
                ("wood".into(), 4),
                ("stone".into(), 1)
            ]
        );
        for (seed, n) in [(0, 5), (6, 2)] {
            let entry = json!([{"distribution":[{"item":"stone","count":[2,5]}]}]);
            // The subgroup consumes one distribution ticket before the count roll.
            let direct = json!([{"item":"stone","count":[2,5]}]);
            assert_eq!(draw(&data, direct, seed).unwrap(), [("stone".into(), n)]);
            assert_eq!(
                draw(&data, entry, seed).unwrap(),
                [("stone".into(), if seed == 0 { 2 } else { 3 })]
            );
        }
    }

    /// Appending to an existing id keeps its type. Deletion removes the first match, purge resets it.
    #[test]
    fn extensions_deletion_and_purge() {
        let base = json!({"id":"g","subtype":"collection","items":["stone","wood","stone"]});
        let ext =
            json!({"id":"g","subtype":"collection","items":["wood"],"delete":[{"item":"stone"}]});
        let data = catalog(vec![base.clone(), ext.clone()]).unwrap();
        assert_eq!(
            draw(&data, json!("g"), 0).unwrap(),
            [("wood".into(), 1), ("stone".into(), 1), ("wood".into(), 1)]
        );
        let mut replace = json!({"id":"g","items":[["stone",1]]});
        assert!(catalog(vec![base.clone(), replace.clone()]).is_err());
        replace["purge"] = json!(true);
        let data = catalog(vec![base, ext, replace]).unwrap();
        assert_eq!(draw(&data, json!("g"), 0).unwrap(), [("stone".into(), 1)]);
    }

    /// Validate every positive-weight edge, including a nested cycle or a rare broken alternative.
    #[test]
    fn bad_references_fail_before_random_selection() {
        for (entry, reason) in [
            (json!({"item":"typo","prob":1}), "unknown item typo"),
            (json!({"group":"bad"}), "unknown item group bad"),
            (json!({"item":"wood","contents-group":"b"}), "cycle"),
            (
                json!({"collection":[{"distribution":[{"group":"b"}]}]}),
                "cycle",
            ),
        ] {
            let err = catalog(vec![
                json!({"id":"a","items":[["wood",1000],entry]}),
                json!({"id":"b","items":[{"group":"a"}]}),
            ])
            .unwrap_err();
            assert!(format!("{err:#}").contains(reason), "{err:#}");
        }
        let data = catalog(vec![
            json!({"id":"off","items":[["typo",-1],{"group":"off","prob":0}]}),
        ])
        .unwrap();
        assert!(draw(&data, json!("off"), 0).unwrap().is_empty());
        assert!(draw(&data, json!("EMPTY_GROUP"), 0).unwrap().is_empty());
        assert!(draw(&data, json!([{"group":"stone"}]), 0).is_err());
        assert!(draw(&data, json!("missing"), 0).is_err());
    }

    /// A container, contents and ammunition modify the same item. They are not loose drops.
    #[test]
    fn modifiers_validate_references_without_extra_drops() {
        let data = catalog(vec![json!({"id":"parts","items":[["stone",100]]})]).unwrap();
        let entry = json!({"item":"wood","container-item":"stone","ammo-group":"parts",
            "contents-item":["stone","wood"],"contents-group":"parts","charges":10});
        assert_eq!(
            draw(&data, json!([entry]), 0).unwrap(),
            [("wood".into(), 1)]
        );
        for key in [
            "container-item",
            "ammo-group",
            "contents-item",
            "contents-group",
        ] {
            let mut invalid = entry.clone();
            invalid[key] = json!("unknown");
            assert!(draw(&data, json!([invalid]), 0).is_err(), "{key}");
        }
    }

    /// Reject ambiguous ids, missing range endpoints and invalid weights in inline rules.
    #[test]
    fn malformed_item_groups_are_diagnosed() {
        let data = catalog(vec![]).unwrap();
        for value in [
            json!({"subtype":"invalid"}),
            json!({"ammo":101,"items":["wood"]}),
            json!([{"item":"wood","ammo-item":"wood","ammo-group":"EMPTY_GROUP"}]),
            json!({"item":"wood"}),
            json!({"items":[["wood"]]}),
            json!([{"item":"wood","group":"g"}]),
            json!([{"item":"wood","prob":0.5}]),
            json!([{"item":"wood","count":[1]}]),
            json!([{"item":"wood","count":2147483648_u32}]),
            json!([{"group":"EMPTY_GROUP","count":65536}]),
            json!([{"item":"wood","count":null}]),
            json!([{"collection":true}]),
            json!({"groups":[null]}),
            json!(null),
            json!(""),
        ] {
            assert!(draw(&data, value.clone(), 0).is_err(), "{value}");
        }
    }

    /// A large quantity is still one placement. Keep BN's signed integer range
    /// for a loose item without expanding a vector for each individual unit.
    #[test]
    fn large_item_counts_stay_in_one_placement() {
        let data = catalog(vec![]).unwrap();
        for count in [65_536, i32::MAX] {
            let items = json!([{"item":"wood","count":count}]);
            assert_eq!(
                draw(&data, items, 0).unwrap(),
                [("wood".into(), count as u32)]
            );
        }
    }

    /// The same work budget is shared across rolls, even when an empty group yields no markers.
    #[test]
    fn draw_budget_includes_empty_subgroups() {
        let data = catalog(vec![]).unwrap();
        let source: ItemSource =
            serde_json::from_value(json!([{"group":"EMPTY_GROUP","count":2}])).unwrap();
        let mut rng = Random(42);
        let mut remaining = 5;
        assert!(source
            .roll(&data, &mut rng, &mut remaining)
            .unwrap()
            .is_empty());
        assert!(source.roll(&data, &mut rng, &mut remaining).is_err());
        let many = json!([{"group":"EMPTY_GROUP","count":65535}]);
        assert!(draw(&data, many, 0).is_err());
    }

    /// Exercise all named BN groups, including sparse, empty and multiply defined ones.
    #[test]
    fn checkout_item_group_draws_reference_concrete_items() {
        let data = crate::catalog::checkout::data();
        let groups = &data.item_groups;
        assert_eq!(groups.len(), 2828);
        for id in groups.0.keys() {
            for seed in [0, 42] {
                let result = groups
                    .roll(id, &mut Random(seed), &mut usize::from(u16::MAX))
                    .unwrap_or_else(|e| panic!("{id}: {e:#}"));
                for (item, n) in result {
                    assert!(data.has_item(&item) && n > 0, "{id}: {item} x{n}");
                }
            }
        }
    }
}
