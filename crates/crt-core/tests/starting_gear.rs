//! The outfits of all professions against the rules of BN: Item_modifier::modify
//! and Single_item_creator in item_group.cpp and profession::items in
//! profession.cpp. The expectation is worked out here from the JSON of the
//! professions and item groups, and not from the code that issues the items.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::OnceLock;

use crt_core::{
    character::{
        CharacterCatalog, CharacterOptions, CharacterProfile, ScenarioOutfit, StartingItem,
    },
    Catalog, MapSpec, Point, World,
};
use serde_json::{json, Value};

struct Checkout {
    data: Catalog,
    characters: CharacterCatalog,
    groups: BTreeMap<String, Value>,
    /// The trait rules of item_substitutions.json: item to (present, absent, new).
    trades: BTreeMap<String, Vec<Trade>>,
    bonuses: Vec<Value>,
    jobs: BTreeMap<String, Value>,
}

struct Trade {
    present: Vec<String>,
    absent: Vec<String>,
    new: Vec<(String, f64)>,
}

fn list(value: &Value) -> &[Value] {
    match value {
        Value::Null => &[],
        Value::Array(all) => all,
        one => std::slice::from_ref(one),
    }
}

fn names(value: &Value) -> Vec<String> {
    let all = list(value).iter();
    all.map(|v| v.as_str().unwrap().to_owned()).collect()
}

fn records(dir: &Path, out: &mut Vec<Value>) {
    let mut paths: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            records(&path, out);
        } else if path.extension().is_some_and(|e| e == "json") {
            let text = std::fs::read_to_string(&path).unwrap();
            if !text.contains("item_group") && !text.contains("\"profession") {
                continue;
            }
            match serde_json::from_str(&text).unwrap() {
                Value::Array(rows) => out.extend(rows),
                row => out.push(row),
            }
        }
    }
}

fn checkout() -> &'static Checkout {
    static DATA: OnceLock<Checkout> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = Catalog::load_for_mission(&root).unwrap();
        let characters = data.character_catalog().unwrap();
        let mut rows = Vec::new();
        records(&root, &mut rows);
        let mut groups = BTreeMap::new();
        let mut trades: BTreeMap<String, Vec<Trade>> = BTreeMap::new();
        let mut bonuses = Vec::new();
        let mut jobs = BTreeMap::new();
        for row in rows {
            if row["type"] == "item_group" {
                groups.insert(row["id"].as_str().unwrap().to_owned(), row);
                continue;
            }
            if row["type"] == "profession" {
                let id = row["id"].as_str().or(row["ident"].as_str());
                jobs.insert(id.unwrap().to_owned(), row);
                continue;
            }
            if row["type"] != "profession_item_substitutions" {
                continue;
            }
            for sub in list(&row["sub"]) {
                let old = row["item"].as_str().or(sub["item"].as_str()).unwrap();
                let mut present = names(&sub["present"]);
                present.extend(names(&row["trait"]));
                let new = list(&sub["new"]).iter().map(|new| match new {
                    Value::String(id) => (id.clone(), 1.0),
                    new => (
                        new["item"].as_str().unwrap().to_owned(),
                        new["ratio"].as_f64().unwrap(),
                    ),
                });
                trades.entry(old.to_owned()).or_default().push(Trade {
                    present,
                    absent: names(&sub["absent"]),
                    new: new.collect(),
                });
            }
            if !row["bonus"].is_null() {
                bonuses.push(row);
            }
        }
        Checkout {
            data,
            characters,
            groups,
            trades,
            bonuses,
            jobs,
        }
    })
}

impl Checkout {
    /// The old lists of ids or the groups under `key`, own or inherited.
    fn pool(&self, job: &str, key: &str, legacy: bool) -> &Value {
        let row = &self.jobs[job];
        let own = &row["items"][key];
        if !own.is_null() && own.is_array() == legacy {
            return own;
        }
        match row["copy-from"].as_str() {
            Some(base) => self.pool(base, key, legacy),
            None => &Value::Null,
        }
    }
}

/// One object with all that lies inside it, one entry for each copy.
#[derive(Clone, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
struct Node {
    id: String,
    amount: Option<u32>,
    ammo: Option<String>,
    magazine: Option<String>,
    flags: BTreeSet<String>,
    inside: Vec<Node>,
}

impl std::fmt::Display for Node {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.id)?;
        if let Some(n) = self.amount {
            write!(f, " {n}")?;
        }
        for (key, id) in [("of", &self.ammo), ("in", &self.magazine)] {
            if let Some(id) = id {
                write!(f, " {key} {id}")?;
            }
        }
        for flag in &self.flags {
            write!(f, " {flag}")?;
        }
        if !self.inside.is_empty() {
            write!(f, " [{}]", show(&self.inside))?;
        }
        Ok(())
    }
}

fn show(all: &[Node]) -> String {
    let all: Vec<_> = all.iter().map(Node::to_string).collect();
    all.join(", ")
}

fn nodes(items: &[StartingItem]) -> Vec<Node> {
    let mut all = Vec::new();
    for item in items {
        let inside = || {
            nodes(&item.gun_mods)
                .into_iter()
                .chain(nodes(&item.contents))
        };
        let mut node = Node {
            id: item.id.clone(),
            amount: item.charges,
            ammo: item.ammo.clone(),
            magazine: item.magazine.clone(),
            ..Node::default()
        };
        if let Some(vessel) = &item.container {
            node = Node {
                id: vessel.clone(),
                inside: std::iter::once(node).chain(inside()).collect(),
                ..Node::default()
            };
        } else {
            node.inside = inside().collect();
        }
        node.flags = item.flags.clone();
        all.extend(vec![node; item.count as usize]);
    }
    all
}

/// The chance of a group to load a gun and to give it a magazine.
#[derive(Clone, Copy, Default)]
struct Chance {
    ammo: u64,
    magazine: u64,
}

/// How many outer nodes are read, and what is left of the counted stacks: BN
/// merges the loose rounds, pipes or marbles of several entries at the end.
type State = (usize, BTreeMap<String, u32>);

struct Rules<'a> {
    base: &'a Checkout,
    traits: &'a BTreeSet<String>,
}

impl Rules<'_> {
    /// item::charges_per_volume of the type for the room of a container.
    fn room(&self, id: &str, vessel: &str) -> u32 {
        let def = self.base.data.item_definition(id).unwrap();
        let vessel = self.base.data.item_definition(vessel).unwrap();
        let room = vessel.container.map_or(0, |slot| slot.capacity_ml);
        let unit = def.volume_ml.max(1) as u64;
        (room * u64::from(def.stack_size) / unit) as u32
    }

    fn trade(&self, id: &str) -> Option<&Trade> {
        let has = |id: &String| self.traits.contains(id);
        let rules = self.base.trades.get(id)?;
        rules
            .iter()
            .find(|t| t.present.iter().all(has) && !t.absent.iter().any(has))
    }

    /// Where a draw of `group` that starts at `at` can end. A collection
    /// makes each entry by its chance, a distribution makes one of them.
    fn group(&self, group: &Value, default: &str, all: &[Node], at: State) -> BTreeSet<State> {
        let kind = group["subtype"].as_str().unwrap_or(default);
        let chance = |key: &str| group[key].as_u64().unwrap_or(0);
        let chance = Chance {
            ammo: chance("ammo"),
            magazine: chance("magazine"),
        };
        let mut entries = Vec::new();
        for key in ["entries", "items", "groups"] {
            for entry in list(&group[key]) {
                let name = if key == "groups" { "group" } else { "item" };
                entries.push(match entry {
                    Value::String(id) => json!({name: id}),
                    Value::Array(pair) => json!({name: pair[0], "prob": pair[1]}),
                    entry => entry.clone(),
                });
            }
        }
        let entries = entries
            .iter()
            .filter(|e| e["prob"].as_i64().unwrap_or(100) > 0);
        if kind != "collection" {
            return entries
                .flat_map(|e| self.entry(e, chance, all, at.clone()))
                .collect();
        }
        let mut ends = BTreeSet::from([at]);
        for entry in entries {
            let made = ends
                .iter()
                .flat_map(|at| self.entry(entry, chance, all, at.clone()));
            let mut made: BTreeSet<_> = made.collect();
            if entry["prob"].as_i64().unwrap_or(100) < 100 {
                made.extend(ends);
            }
            ends = made;
        }
        ends
    }

    fn named(&self, id: &str, all: &[Node], at: State) -> BTreeSet<State> {
        match self.base.groups.get(id) {
            Some(group) => self.group(group, "old", all, at),
            None if id == "EMPTY_GROUP" => [at].into(),
            None => panic!("unknown group {id}"),
        }
    }

    fn entry(&self, entry: &Value, chance: Chance, all: &[Node], at: State) -> BTreeSet<State> {
        for kind in ["collection", "distribution"] {
            if let Some(entries) = entry.get(kind) {
                let ammo = chance.ammo;
                let inner = json!({"subtype": kind, "entries": entries,
                    "ammo": ammo, "magazine": chance.magazine});
                return self.group(&inner, kind, all, at);
            }
        }
        let [lo, hi] = range(entry, "count").unwrap_or([1, 1]);
        let mut ends = BTreeSet::from([at]);
        let mut reached = BTreeSet::new();
        for n in 0..=hi {
            if n >= lo {
                reached.extend(ends.clone());
            }
            let next = ends.iter().flat_map(|at| match entry["group"].as_str() {
                Some(group) => {
                    for key in [
                        "charges",
                        "container-item",
                        "contents-item",
                        "contents-group",
                    ] {
                        assert!(entry.get(key).is_none(), "{key} of a group: {entry}");
                    }
                    let flags = names(&entry["custom-flags"]);
                    let ends = self.named(group, all, at.clone()).into_iter();
                    let marked = |n: &Node| flags.iter().all(|f| n.flags.contains(f));
                    ends.filter(|end| all[at.0..end.0].iter().all(marked))
                        .collect()
                }
                None => self.item(entry, chance, all, at.clone()),
            });
            ends = next.collect();
        }
        reached
    }

    /// One copy of an item entry with its package, or what a trait puts there.
    fn item(&self, entry: &Value, chance: Chance, all: &[Node], at: State) -> BTreeSet<State> {
        let id = entry["item"].as_str().unwrap();
        if id == "null" {
            return [at].into();
        }
        let bare = entry
            .as_object()
            .unwrap()
            .keys()
            .all(|k| k == "item" || k == "prob");
        let def = self.base.data.item_definition(id).unwrap();
        let package = entry["container-item"]
            .as_str()
            .or(def.default_container.as_deref());
        if let Some(outer) = package.filter(|outer| self.trade(outer).is_some()) {
            panic!("a trait replaces the package {outer}");
        }
        if let Some(trade) = self.trade(id) {
            let amount = if def.count_by_charges {
                u32::from(def.default_charges).max(1)
            } else {
                1
            };
            assert!(
                bare || !def.count_by_charges,
                "a trait replaces a counted {entry}"
            );
            return self.trade_ends(trade, amount, all, at);
        }
        for inner in list(&entry["contents-item"]) {
            assert!(
                self.trade(inner.as_str().unwrap()).is_none(),
                "a trait replaces contents"
            );
        }
        self.step(entry, chance, package, all, at)
    }

    /// One object of `entry`: the next node or a part of a merged stack.
    fn step(
        &self,
        entry: &Value,
        chance: Chance,
        package: Option<&str>,
        all: &[Node],
        (at, mut owed): State,
    ) -> BTreeSet<State> {
        let id = entry["item"].as_str().unwrap();
        let def = self.base.data.item_definition(id).unwrap();
        let own = range(entry, "charges").map_or(Some(def.default_charges.into()), |[lo, hi]| {
            (lo == hi).then_some(lo)
        });
        let loose = package.is_none() && def.count_by_charges;
        if let Some(own) = own.filter(|_| loose) {
            let own = u32::max(own, 1);
            if let Some(left) = owed.get_mut(id) {
                let Some(rest) = left.checked_sub(own) else {
                    return BTreeSet::new();
                };
                *left = rest;
                owed.retain(|_, n| *n > 0);
                return [(at, owed)].into();
            }
            let node = all
                .get(at)
                .filter(|node| node.id == id && node.inside.is_empty());
            let rest = node.and_then(|node| node.amount.unwrap_or(own).checked_sub(own));
            let Some(rest) = rest else {
                return BTreeSet::new();
            };
            if rest > 0 {
                owed.insert(id.to_owned(), rest);
            }
            return [(at + 1, owed)].into();
        }
        let node = all.get(at);
        let fits = node.is_some_and(|node| self.fits(entry, chance, package, node));
        fits.then_some((at + 1, owed)).into_iter().collect()
    }

    fn trade_ends(
        &self,
        trade: &Trade,
        amount: u32,
        all: &[Node],
        mut at: State,
    ) -> BTreeSet<State> {
        for (id, ratio) in &trade.new {
            let def = self.base.data.item_definition(id).unwrap();
            let units = (ratio * f64::from(amount)).round().max(1.0) as u32;
            let (copies, charges) = if def.count_by_charges {
                (1, Some(units))
            } else {
                (units, None)
            };
            for _ in 0..copies {
                if let Some(next) = self.trade(id) {
                    let ends = self.trade_ends(next, charges.unwrap_or(1), all, at);
                    let Some(end) = ends.first().cloned() else {
                        return ends;
                    };
                    at = end;
                    continue;
                }
                let package = def.default_container.as_deref();
                let entry = match charges.filter(|_| !(def.liquid && package.is_some())) {
                    Some(n) => json!({"item": id, "charges": n}),
                    None => json!({"item": id}),
                };
                let ends = self.step(&entry, Chance::default(), package, all, at);
                let Some(end) = ends.first().cloned() else {
                    return ends;
                };
                at = end;
            }
        }
        [at].into()
    }

    fn fits(&self, entry: &Value, chance: Chance, package: Option<&str>, node: &Node) -> bool {
        let id = entry["item"].as_str().unwrap();
        let def = self.base.data.item_definition(id).unwrap();
        let gun = package.filter(|id| {
            let kind = self.base.data.item_kind(id).unwrap();
            self.base.data.gun_stats(kind).is_some()
        });
        if let Some(gun) = gun {
            // A magazine with a gun as its package is in the gun.
            let load = range(entry, "charges").map(|[lo, hi]| {
                assert_eq!(lo, hi, "a random load of a packed magazine");
                lo
            });
            return node.id == gun
                && node.magazine.as_deref() == Some(id)
                && node.ammo.as_deref() == entry["ammo-item"].as_str()
                && node.amount == load
                && node.inside.is_empty();
        }
        let tank = package.filter(|id| {
            let kind = self.base.data.item_kind(id).unwrap();
            self.base.data.magazine_stats(kind).is_some()
        });
        if let Some(tank) = tank {
            // Not a container, so the chemicals keep the count of their type.
            assert!(entry.as_object().unwrap().len() == 1 && chance.ammo + chance.magazine == 0);
            let load = (node.ammo.as_deref(), node.amount);
            return node.id == tank && load == (Some(id), Some(def.default_charges.into()));
        }
        let (own, contents) = match package {
            Some(package) if node.id == package => match node.inside.split_first() {
                Some((own, contents)) => (own, contents),
                None => return false,
            },
            Some(_) => return false,
            None => (node, &node.inside[..]),
        };
        let marked = names(&entry["custom-flags"])
            .into_iter()
            .collect::<BTreeSet<_>>();
        // The record of a drink has only the flags of its bottle.
        if own.id != id || own.flags != marked && !(def.liquid && own.flags.is_empty()) {
            return false;
        }
        let mut contents = contents;
        if package.is_some() && !own.inside.is_empty() {
            return false;
        }
        let kind = self.base.data.item_kind(id).unwrap();
        let part = self.base.data.gun_mod_stats(kind);
        if part.is_some_and(|part| part.auxiliary.is_some()) {
            let load = range(entry, "charges").map(|[lo, hi]| {
                assert_eq!(lo, hi, "a random load of an underbarrel gun");
                lo
            });
            let round = load.and(entry["ammo-item"].as_str());
            return own.amount == load && own.ammo.as_deref() == round && contents.is_empty();
        }
        let limit = package.map(|package| self.room(id, package));
        let charges = range(entry, "charges");
        if self.base.data.gun_stats(kind).is_some() || self.base.data.magazine_stats(kind).is_some()
        {
            if !self.loaded(entry, chance, charges, own) {
                return false;
            }
        } else {
            let capacity = def.battery.map_or(def.tool_capacity, |cell| cell.capacity);
            let fine = match (charges, own.amount) {
                (Some([lo, hi]), Some(n)) if def.count_by_charges => {
                    // Lines 541 to 566: a missing maximum is the whole
                    // container, and nothing goes above that.
                    let limit = limit.unwrap_or(u32::MAX);
                    let hi = if hi == u32::MAX { limit } else { hi.min(limit) };
                    (lo.min(hi).max(1)..=hi.max(1)).contains(&n)
                }
                (Some([lo, hi]), Some(n)) => (lo.min(capacity)..=hi.min(capacity)).contains(&n),
                (Some(_), None) => capacity == 0 && !def.count_by_charges,
                (None, n) if def.liquid && def.count_by_charges && package.is_some() => {
                    n == limit.map(|n| n.max(1))
                }
                (None, Some(n)) => chance.ammo > 0 && n == capacity,
                (None, None) => true,
            };
            if !fine {
                return false;
            }
        }
        // A tool of a group with a chance for magazines brings a cell.
        if package.is_none() && chance.magazine + chance.ammo > 0 {
            if let Some((cell, rest)) = contents.split_first() {
                let cell = self.base.data.item_definition(&cell.id).unwrap();
                if cell.battery.is_some() {
                    contents = rest;
                }
            }
        }
        if self.base.data.gun_stats(kind).is_none() {
            return self.filled(entry, contents);
        }
        // The parts of a gun are listed before what only lies in it.
        orders(contents)
            .iter()
            .any(|contents| self.filled(entry, contents))
    }

    /// Whether `contents` are the contents that the entry names.
    fn filled(&self, entry: &Value, contents: &[Node]) -> bool {
        let mut ends = BTreeSet::from([State::default()]);
        for id in list(&entry["contents-item"]) {
            let inner = json!({ "item": id });
            let next = ends
                .iter()
                .flat_map(|at| self.item(&inner, Chance::default(), contents, at.clone()));
            ends = next.collect();
        }
        for id in list(&entry["contents-group"]) {
            let id = id.as_str().unwrap();
            ends = ends
                .iter()
                .flat_map(|at| self.named(id, contents, at.clone()))
                .collect();
        }
        ends.contains(&(contents.len(), BTreeMap::new()))
    }

    /// The rounds of a gun or a magazine, by item::ammo_set.
    fn loaded(&self, entry: &Value, chance: Chance, charges: Option<[u32; 2]>, own: &Node) -> bool {
        let data = &self.base.data;
        let kind = data.item_kind(&own.id).unwrap();
        let gun = data.gun_stats(kind);
        let magazine = own
            .magazine
            .as_deref()
            .map(|id| data.item_kind(id).unwrap());
        if let (Some(gun), Some(id)) = (gun, &own.magazine) {
            if !gun.magazines.values().any(|all| all.contains(id)) {
                return false;
            }
        }
        let stats = magazine
            .and_then(|m| data.magazine_stats(m))
            .or(data.magazine_stats(kind));
        let capacity = stats
            .map(|m| m.capacity)
            .or(gun.map(|g| g.clip_size))
            .unwrap();
        let expects = charges.is_some_and(|[_, hi]| hi > 0);
        let Some(ammo) = &own.ammo else {
            // Without an amount or a chance the gun is empty.
            let empty = own.amount.is_none() && (own.magazine.is_none() || chance.magazine > 0);
            return empty && !charges.is_some_and(|[lo, _]| lo > 0) && chance.ammo < 100;
        };
        let named = entry["ammo-item"].as_str();
        let Some(n) = own.amount else {
            return false;
        };
        let bounds = match charges {
            Some([lo, hi]) => lo.max(1).min(capacity.into())..=hi.min(capacity.into()),
            None if chance.ammo > 0 => 1..=capacity.into(),
            None => return false,
        };
        // The smallest magazine that takes the rounds, unless the default does.
        (named.map_or(true, |id| id == ammo))
            && (expects || charges.is_none())
            && bounds.contains(&n)
    }
}

fn orders(all: &[Node]) -> Vec<Vec<Node>> {
    let Some((first, rest)) = all.split_first() else {
        return vec![Vec::new()];
    };
    let mut out = Vec::new();
    for order in orders(rest) {
        for at in 0..all.len() {
            let mut order = order.clone();
            order.insert(at, first.clone());
            out.push(order);
        }
    }
    out
}

/// `key` as a number or a pair, with the separate limits of load_min_max.
fn range(entry: &Value, key: &str) -> Option<[u32; 2]> {
    let number = |v: &Value| v.as_u64().map(|n| n as u32);
    let mut pair = match &entry[key] {
        Value::Array(pair) => [number(&pair[0]), number(&pair[1])],
        one => [number(one); 2],
    };
    for (slot, end) in pair.iter_mut().zip(["min", "max"]) {
        *slot = number(&entry[format!("{key}-{end}")]).or(*slot);
    }
    match pair {
        [None, None] => None,
        [lo, hi] => Some([lo.unwrap_or(0), hi.unwrap_or(u32::MAX)]),
    }
}

/// Every profession in every scenario that has it.
fn starts() -> Vec<CharacterOptions> {
    let all = &checkout().characters;
    let pairs = all.scenarios_in_order().flat_map(|scene| {
        let jobs = all.professions.keys();
        let jobs = jobs.filter(|job| all.permits(&scene.id, job));
        jobs.map(|job| CharacterOptions {
            scenario: scene.id.clone(),
            profession: job.clone(),
            map_start: true,
            ..Default::default()
        })
    });
    pairs.collect()
}

/// Each profession once, in the first scenario that has it.
fn jobs() -> Vec<CharacterOptions> {
    let all = &checkout().characters;
    let options = all.professions.keys().filter_map(|job| {
        let scene = all.scenarios_in_order().find(|s| all.permits(&s.id, job))?;
        Some(CharacterOptions {
            scenario: scene.id.clone(),
            profession: job.clone(),
            map_start: true,
            ..Default::default()
        })
    });
    options.collect()
}

fn issue(options: &CharacterOptions, seed: u64) -> CharacterProfile {
    let base = checkout();
    let made = base.characters.preview(&base.data, options, seed);
    made.unwrap_or_else(|e| panic!("{}: {e:#}", options.profession))
        .profile
}

/// The issued outfit if BN could not have made it.
fn wrong_outfit(options: &CharacterOptions, seed: u64) -> Option<String> {
    let base = checkout();
    let profile = issue(options, seed);
    let rules = Rules {
        base,
        traits: &profile.traits,
    };
    let job = &base.characters.professions[&options.profession];
    let sex = if options.female { "female" } else { "male" };
    let made = nodes(&profile.items);
    let mut ends = BTreeSet::from([State::default()]);
    for key in ["both", sex] {
        for id in list(base.pool(&options.profession, key, true)) {
            let id = id.as_str().or(id[0].as_str()).unwrap();
            let entry = json!({ "item": id });
            let next = ends.iter();
            ends = next
                .flat_map(|at| rules.item(&entry, Chance::default(), &made, at.clone()))
                .collect();
        }
    }
    for key in ["both", sex] {
        let source = base.pool(&options.profession, key, false);
        if !source.is_null() {
            let next = ends.iter().flat_map(|at| match source.as_str() {
                Some(name) => rules.named(name, &made, at.clone()),
                None => rules.group(source, "collection", &made, at.clone()),
            });
            ends = next.collect();
        }
    }
    for bonus in &base.bonuses {
        let when = &bonus["bonus"];
        let has = |id: &String| profile.traits.contains(id);
        if !names(&when["present"]).iter().all(has) || names(&when["absent"]).iter().any(has) {
            continue;
        }
        let next = ends.iter().flat_map(|at| match bonus["item"].as_str() {
            Some(id) if job.no_bonus.contains(id) => [at.clone()].into(),
            Some(id) => {
                let fits = made.get(at.0).is_some_and(|n| n.id == id);
                fits.then_some((at.0 + 1, at.1.clone()))
                    .into_iter()
                    .collect()
            }
            None => rules.named(bonus["item_group"].as_str().unwrap(), &made, at.clone()),
        });
        ends = next.collect();
    }

    let fits = ends.contains(&(made.len(), BTreeMap::new()));
    (!fits).then(|| show(&made))
}

/// What: every profession starts with the items, the amounts and the contents
/// that BN gives it. Why: a canteen held one sip, pistols, knives and rounds
/// lay beside their holsters and pouches, and guns that BN issues empty were
/// full. How: read the profession as a grammar whose draws are the choices of
/// its groups, and ask whether the issued outfit is one of its sentences.
#[test]
fn every_profession_starts_with_what_bn_puts_inside() {
    // The traits of a scenario can replace items, and the dice choose others.
    let mut all: Vec<_> = starts().into_iter().map(|start| (start, 42)).collect();
    for (female, seed) in [(true, 42), (false, 7), (true, 1234)] {
        let more = jobs().into_iter();
        all.extend(more.map(|start| (CharacterOptions { female, ..start }, seed)));
    }
    println!("{} starts", all.len());
    let wrong = all.iter().filter_map(|(start, seed)| {
        let made = wrong_outfit(start, *seed)?;
        Some(format!(
            "{} in {} by {seed}: {made}",
            start.profession, start.scenario
        ))
    });
    let wrong: Vec<_> = wrong.collect();
    assert!(
        wrong.is_empty(),
        "{} wrong\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// One object of the world, with the amount that it holds or is.
#[derive(Clone, Debug, Default)]
struct Thing {
    id: String,
    amount: Option<u32>,
    inside: Vec<Thing>,
}

/// Counted things of one kind, which the world can keep in several packs.
fn poured(data: &Catalog, all: Vec<Thing>) -> Vec<Thing> {
    let mut out: Vec<Thing> = Vec::new();
    for mut thing in all {
        let def = data.item_definition(&thing.id).unwrap();
        if def.count_by_charges {
            let own = thing.amount.unwrap_or(def.default_charges.into()).max(1);
            thing.amount = Some(own);
            if let Some(other) = out.iter_mut().find(|t| t.id == thing.id) {
                *other.amount.as_mut().unwrap() += own;
                continue;
            }
        }
        out.push(thing);
    }
    out
}

/// What the survivor should have for a record. Solid food lies beside its
/// package, unless that is a factory seal which keeps the food fresh.
fn wanted(data: &Catalog, node: &Node, beside: &mut Vec<Thing>) -> Thing {
    let def = data.item_definition(&node.id).unwrap();
    let fresh = def.preserves && def.container.is_some_and(|slot| !slot.seals);
    let mut thing = Thing {
        id: node.id.clone(),
        amount: node.amount,
        inside: Vec::new(),
    };
    if let Some(ammo) = &node.ammo {
        let amount = thing.amount.take();
        let rounds = Thing {
            id: ammo.clone(),
            amount,
            inside: Vec::new(),
        };
        thing.inside.push(match &node.magazine {
            Some(id) => Thing {
                id: id.clone(),
                amount: None,
                inside: vec![rounds],
            },
            None => rounds,
        });
    } else if let Some(id) = &node.magazine {
        thing.inside.push(Thing {
            id: id.clone(),
            ..Thing::default()
        });
    }
    for inner in &node.inside {
        let made = wanted(data, inner, beside);
        let def = data.item_definition(&inner.id).unwrap();
        if def.kind == "COMESTIBLE" && !def.liquid && !fresh {
            beside.push(made);
        } else {
            thing.inside.push(made);
        }
    }
    thing.inside = poured(data, thing.inside);
    thing
}

fn found(world: &World<'_>, id: u64, kind: crt_core::Item) -> Thing {
    let data = &checkout().data;
    let mut inside = Vec::new();
    let counted = data
        .item_definition(data.item_id(kind))
        .unwrap()
        .count_by_charges;
    let own = world.instance(id).filter(|_| counted);
    let stack = own.map(|_| world.item_units(id));
    for gear in world.packed_gear().iter().filter(|g| g.holder == id) {
        if gear.id == id {
            let id = data.item_id(gear.kind).to_owned();
            inside.push(Thing {
                id,
                amount: gear.amount,
                inside: Vec::new(),
            });
            continue;
        }
        let mut inner = found(world, gear.id, gear.kind);
        inner.amount = gear.amount.or(inner.amount);
        inside.push(inner);
    }
    inside.extend(world.toolmods(id).iter().map(|part| Thing {
        id: part.id.clone(),
        ..Thing::default()
    }));
    Thing {
        id: data.item_id(kind).to_owned(),
        amount: world
            .tool_charges(id)
            .or(world.battery(id).map(|cell| cell.charges))
            .or(stack),
        inside: poured(data, inside),
    }
}

/// Take what `want` describes out of `got`. An amount that the record leaves
/// open is the default of the type.
fn take(want: &Thing, got: &mut Vec<Thing>) -> bool {
    let same = |thing: &Thing| {
        let mut rest = thing.inside.clone();
        thing.id == want.id
            && (want.amount.is_none() || want.amount == thing.amount)
            && want.inside.iter().all(|inner| take(inner, &mut rest))
            && rest.is_empty()
    };
    let at = got.iter().position(same);
    at.map(|at| got.remove(at)).is_some()
}

/// What: the world gives the survivor each outfit as the profession packs it.
/// Why: a gun without its parts, a cell beside its lamp or a lost stack would
/// not show in the list of the profession. How: equip every profession and
/// compare all objects, their holders and amounts with the records. The guns
/// come to hand in the order of their holsters in BN, which wears the outfit
/// from the inner layer to the outer one. Only a lack of room leaves gear
/// behind, because BN never weighs it.
#[test]
fn every_outfit_reaches_the_survivor_as_it_is_packed() {
    let data = &checkout().data;
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["........"],"fill_ter":"t_floor"})).unwrap();
    let mut empty = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    empty.set_manual_pickup(true);
    empty.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let mut wrong = Vec::new();
    let mut many = 0;
    for options in jobs() {
        let profile = issue(&options, 42);
        let mut world = empty.clone();
        let outfit = ScenarioOutfit {
            packed: true,
            transfer_overflow: true,
            ..Default::default()
        };
        let issued = match world.equip_scenario_outfit(&profile, outfit) {
            Ok(issued) => issued,
            Err(e) => {
                wrong.push(format!("{}: {e:#}", options.profession));
                continue;
            }
        };
        // The gear without room is still with the survivor here.
        let load = world.load();
        if !issued.ground.is_empty() && load.volume_ml <= load.storage_ml {
            wrong.push(format!("{}: too heavy to start with", options.profession));
        }
        let worn: Vec<_> = world.worn_armor_ids().collect();
        let once: BTreeSet<_> = worn.iter().collect();
        if once.len() != worn.len() {
            wrong.push(format!("{}: worn twice {worn:?}", options.profession));
        }
        let holsters = profile.items.iter().filter(|item| {
            let kind = data.item_kind(&item.id).unwrap();
            let held = item
                .contents
                .first()
                .and_then(|gun| data.item_kind(&gun.id));
            let slow = data.definition_for_item(kind).unwrap();
            world.armor_profile(kind).is_some()
                && !slow.flags.contains("NO_QUICKDRAW")
                && held.is_some_and(|gun| data.gun_stats(gun).is_some())
        });
        let mut draws: Vec<_> = holsters
            .map(|item| (data.item_kind(&item.id).unwrap(), &item.contents[0].id))
            .collect();
        draws.sort_by_key(|&(kind, _)| world.armor_profile(kind).unwrap().layer);
        many += usize::from(draws.len() > 1);
        let menu = world.quick_draws().into_iter();
        let menu: Vec<_> = menu
            .map(|row| {
                let kind = world.instance(row.holster).unwrap().kind;
                let mut held = world.packed_gear().into_iter();
                let gun = held.find(|gear| gear.id == row.gun).unwrap().kind;
                (kind, data.item_id(gun).to_owned())
            })
            .collect();
        let same = |((a, gun), (b, want)): (&(_, String), &(_, &String))| a == b && gun == *want;
        if menu.len() != draws.len() || !menu.iter().zip(&draws).all(same) {
            wrong.push(format!(
                "{}: draws {menu:?}, not {draws:?}",
                options.profession
            ));
        }
        let mut want = Vec::new();
        for node in nodes(&profile.items) {
            let first = wanted(data, &node, &mut want);
            want.push(first);
        }
        let want = poured(data, want);
        let all: Vec<_> = world
            .instances()
            .map(|it| found(&world, it.id, it.kind))
            .collect();
        let mut got = poured(data, all);
        let missing: Vec<_> = want.iter().filter(|thing| !take(thing, &mut got)).collect();
        if !missing.is_empty() || !got.is_empty() {
            wrong.push(format!(
                "{}: missing {missing:?}, surplus {got:?}",
                options.profession
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} wrong\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    assert!(many > 0, "no profession has two holsters");
}

/// What: the worn hip holster of the Police Sniper holds the pistol and then
/// its lanyard. Why: BN `Item_modifier::modify` puts the gun into the holster
/// first and the extra contents into what then holds the gun; the lanyard once
/// started loose. How: equip the profession, look into the holster, draw the
/// pistol, and look again.
#[test]
fn a_lanyard_starts_behind_the_pistol_in_its_holster() {
    let data = &checkout().data;
    let options = jobs().into_iter().find(|o| o.profession == "sniper_police");
    let profile = issue(&options.unwrap(), 42);
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
    let mut world = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    world.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let outfit = ScenarioOutfit {
        packed: true,
        ..Default::default()
    };
    world.equip_scenario_outfit(&profile, outfit).unwrap();
    let inside = |world: &World<'_>, holder: u64| -> Vec<_> {
        let rows = world
            .nested(holder)
            .map(|it| (it.id, world.item_id(it.kind)));
        rows.map(|(id, name)| (id, name.to_owned())).collect()
    };
    let holster = data.item_kind("holster").unwrap();
    let mut worn = world.worn_armor_ids();
    let holster = worn.find(|&id| world.instance(id).unwrap().kind == holster);
    drop(worn);
    let holster = holster.expect("the worn hip holster");
    let held = inside(&world, holster);
    let names: Vec<_> = held.iter().map(|(_, name)| name.as_str()).collect();
    assert_eq!(names, ["usp_45", "pistol_lanyard"]);
    world.draw_holstered(holster, held[0].0).unwrap();
    assert_eq!(inside(&world, holster), held[1..]);
}
