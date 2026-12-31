//! Scenario-only projection of BN fixtures, alongside the normal placement streams.
//! Keep a fixture and its inventory on the same square, even for ranged coordinates.

use super::known::Known;
use super::paint::{index, Canvas, Size};
use super::spawn::{defaulted, defaulted_liquid, LiquidRange, Range, SpawnRolls};
use super::weights::Selection;
use super::{annotations, ItemPlacement, Spawn, SpawnKind, SpawnRule};
use crate::{random::Random, FieldKind, FieldPlacement, Point};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default)]
pub(super) struct Fixtures {
    pub symbols: BTreeMap<String, Vec<Fixture>>,
    pub coordinates: Vec<Fixture>,
    /// Graffiti and vehicles, which change no tile.
    pub placed: annotations::PlacedRules,
    /// Keys whose squares lose furniture and traps before the terrain (BN `remove_all`).
    pub removals: BTreeSet<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct Fixture {
    x: Option<Range>,
    y: Option<Range>,
    #[serde(default, deserialize_with = "defaulted::<_,1>")]
    repeat: Option<Range>,
    #[serde(flatten)]
    object: Object,
    /// The text, commands or fuel that come with the tile.
    #[serde(skip)]
    note: Option<annotations::Rule>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "fixture")]
enum Object {
    #[serde(rename = "traps")]
    Trap { trap: Selection },
    #[serde(rename = "fields")]
    Field {
        field: FieldKind,
        #[serde(default = "default_intensity")]
        intensity: u8,
        #[serde(default)]
        age: u32,
    },
    #[serde(rename = "toilets")]
    Toilet {
        #[serde(default, deserialize_with = "defaulted::<_,0>")]
        amount: Option<Range>,
    },
    #[serde(rename = "liquids")]
    Liquid {
        liquid: String,
        #[serde(default, deserialize_with = "defaulted::<_,0>")]
        amount: Option<Range>,
        /// Wide liquid range (`u32`) rewritten only for `W_CODEX_MAPGEN_W2_B1` (`#457`).
        #[serde(
            default,
            rename = "\0codex_amount",
            deserialize_with = "defaulted_liquid"
        )]
        large_amount: Option<LiquidRange>,
        #[serde(default, deserialize_with = "defaulted::<_,1>")]
        chance: Option<Range>,
    },
    #[serde(rename = "gaspumps")]
    Pump { fuel: Option<String> },
    #[serde(rename = "computers")]
    Computer,
    #[serde(rename = "signs")]
    Sign,
    #[serde(rename = "vendingmachines")]
    Vending {
        #[serde(default)]
        reinforced: bool,
        stock: Box<ItemPlacement>,
    },
    #[serde(rename = "sealed_item")]
    Sealed {
        furniture: String,
        item: Option<Box<SpawnRule>>,
        items: Option<Box<ItemPlacement>>,
        #[serde(default, deserialize_with = "defaulted::<_,100>")]
        chance: Option<Range>,
    },
}

fn default_intensity() -> u8 {
    1
}

/// The new rules place every field kind that CRT knows.
fn supported(name: &str, rule: &Value, ruled: bool) -> bool {
    name != "fields"
        || ruled && FieldKind::deserialize(&rule["field"]).is_ok()
        || matches!(
            rule["field"].as_str(),
            Some("fd_fire" | "fd_smoke" | "fd_toxic_gas" | "fd_nuke_gas")
        )
}

/// BN draws a repeat such as `[-1, 3]` and then places once at least, as for zero.
fn at_least_none(rule: &mut Value) {
    if let Some(ends) = rule.get_mut("repeat").and_then(Value::as_array_mut) {
        for end in ends {
            if end.as_i64().is_some_and(|n| n < 0) {
                *end = 0.into();
            }
        }
    }
}

fn read(name: &str, mut value: Value) -> Option<Fixture> {
    let note = annotations::Rule::read(name, &value);
    let rule = value.as_object_mut()?;
    if name == "vendingmachines" {
        let id = rule
            .remove("item_group")
            .unwrap_or_else(|| json!("default_vending_machine"));
        rule.insert("stock".into(), json!({"item":id,"chance":100}));
    }
    rule.insert("fixture".into(), name.into());
    let mut fixture: Fixture = serde_json::from_value(value).ok()?;
    fixture.note = note;
    Some(fixture)
}

/// BN's trap array is one weighted choice for each marker. Object entries
/// can wrap the id in "trap", including the value in a counted pair.
fn trap_symbol(value: Value) -> Option<Fixture> {
    fn id(value: Value) -> Value {
        match value {
            Value::Object(mut o) if o.contains_key("trap") => o.remove("trap").unwrap(),
            v => v,
        }
    }
    let trap = match value {
        Value::Array(entries) => {
            let choices: Vec<_> = entries
                .into_iter()
                .map(|entry| match entry {
                    Value::Array(mut pair) if pair.len() == 2 => {
                        pair[0] = id(pair[0].take());
                        Value::Array(pair)
                    }
                    value => id(value),
                })
                .collect();
            json!({"distribution":choices})
        }
        value => id(value),
    };
    read("traps", json!({"trap":trap}))
}

/// Consume only known optional layers. Unknown map operations remain visible to
/// the strict map parser, including predecessor maps and conditional nesting.
/// `ruled` keeps the neighbor conditions and takes the layers of the new rules.
pub(super) fn project(value: &mut Value, ruled: bool) -> Option<Fixtures> {
    let object = value.as_object_mut()?;
    for name in ["faction_owner", "place_npcs", "npcs", "place_zones"] {
        object.remove(name);
    }
    let placed = annotations::PlacedRules::take(object);
    // A scenario is embedded in the standalone valley, with no neighboring BN
    // mapgen ids. Use only the explicit fallback of a neighbor-dependent chunk.
    if let Some(nests) = object.get_mut("place_nested").and_then(Value::as_array_mut) {
        nests.retain_mut(|entry| {
            if let Some(rule) = entry.as_object_mut() {
                if !ruled && rule.remove("neighbors").is_some() {
                    let Some(fallback) = rule.remove("else_chunks") else {return false};
                    rule.insert("chunks".into(),fallback);
                }
                if let Some(chunks) = rule.get_mut("chunks").and_then(Value::as_array_mut) {
                    chunks.retain(|chunk| !matches!(chunk.as_array(),Some(pair) if pair.len()==2 && pair[1]==0));
                }
            }
            true
        });
    }
    let mut fixtures = Fixtures {
        placed,
        ..Fixtures::default()
    };
    // As in load_place_mapings, mapping precedes the explicit dictionary.
    if let Some(mapping) = object.get_mut("mapping").and_then(Value::as_object_mut) {
        for (key, row) in mapping {
            let row = row.as_object_mut()?;
            if ruled && row.remove("remove_all").is_some() {
                fixtures.removals.insert(key.clone());
            }
            if let Some(entry) = ruled.then(|| row.remove("fields")).flatten() {
                let list = match entry {
                    Value::Array(list) => list,
                    value => vec![value],
                };
                let rules = fixtures.symbols.entry(key.clone()).or_default();
                for value in list.into_iter().filter(|v| supported("fields", v, ruled)) {
                    rules.push(read("fields", value)?);
                }
            }
            if let Some(trap) = row.remove("traps") {
                fixtures
                    .symbols
                    .entry(key.clone())
                    .or_default()
                    .push(trap_symbol(trap)?);
            }
        }
    }
    if let Some(Value::Object(keys)) = ruled.then(|| object.remove("remove_all")).flatten() {
        fixtures
            .removals
            .extend(keys.into_iter().map(|(key, _)| key));
    }
    if let Some(traps) = object.remove("traps") {
        let Value::Object(entries) = traps else {
            return None;
        };
        for (key, value) in entries {
            fixtures
                .symbols
                .entry(key)
                .or_default()
                .push(trap_symbol(value)?);
        }
    }
    if let Some(traps) = object.remove("place_traps") {
        let Value::Array(entries) = traps else {
            return None;
        };
        for entry in entries {
            fixtures.coordinates.push(read("traps", entry)?);
        }
    }
    for name in [
        "computers",
        "signs",
        "toilets",
        "liquids",
        "gaspumps",
        "vendingmachines",
        "sealed_item",
        "fields",
    ] {
        if let Some(entries) = object.remove(name) {
            let Value::Object(entries) = entries else {
                return None;
            };
            for (key, entry) in entries {
                let rules = fixtures.symbols.entry(key).or_default();
                let list = match entry {
                    Value::Array(list) => list,
                    value => vec![value],
                };
                for value in list.into_iter().filter(|v| supported(name, v, ruled)) {
                    rules.push(read(name, value)?);
                }
            }
        }
        if let Some(entries) = object.remove(&format!("place_{name}")) {
            let Value::Array(entries) = entries else {
                return None;
            };
            for mut entry in entries.into_iter().filter(|v| supported(name, v, ruled)) {
                if ruled {
                    at_least_none(&mut entry);
                }
                fixtures.coordinates.push(read(name, entry)?);
            }
        }
    }
    Some(fixtures)
}

impl Fixture {
    pub(super) fn below(&self, height: u16) -> bool {
        self.y.is_some_and(|y| y.bounds().0 >= height)
    }

    pub(super) fn check(&self, size: Option<Size>, catalog: Known) -> Result<()> {
        match size {
            Some((w, h)) => {
                self.x.context("missing fixture x")?.check_axis("x", w)?;
                self.y.context("missing fixture y")?.check_axis("y", h)?;
            }
            None => ensure!(
                self.x.is_none() && self.y.is_none(),
                "coordinates on fixture symbol"
            ),
        }
        let furn = |id: &str| {
            catalog
                .furniture(id)
                .with_context(|| format!("unknown fixture {id}"))
                .map(|_| ())
        };
        let ter = |id: &str| {
            catalog
                .terrain(id)
                .with_context(|| format!("unknown fixture {id}"))
                .map(|_| ())
        };
        match &self.object {
            Object::Trap { trap } => {
                for id in trap.values() {
                    ensure!(
                        id == "tr_null" || catalog.trap(id).is_some(),
                        "unknown trap {id}"
                    );
                }
            }
            Object::Field { intensity, .. } => {
                ensure!((1..=3).contains(intensity), "invalid field intensity")
            }
            Object::Toilet { .. } => {
                furn("f_toilet")?;
                ensure!(catalog.has_item("water"), "missing water");
            }
            Object::Liquid { liquid, chance, .. } => {
                ensure!(catalog.has_item(liquid), "unknown liquid {liquid}");
                ensure!(
                    !chance.is_some_and(|r| r.bounds().0 == 0),
                    "invalid liquid chance"
                );
            }
            Object::Pump { fuel } => match fuel.as_deref() {
                Some("gasoline") => ter("t_gas_pump")?,
                Some("diesel") => ter("t_diesel_pump")?,
                None => {
                    ter("t_gas_pump")?;
                    ter("t_diesel_pump")?;
                }
                _ => anyhow::bail!("unsupported pump fuel"),
            },
            Object::Sign => furn("f_sign")?,
            Object::Computer => ter("t_console")?,
            Object::Vending { reinforced, stock } => {
                stock.validate(None, catalog)?;
                if *reinforced {
                    furn("f_vending_reinforced")?
                } else {
                    furn("f_vending_c")?;
                    furn("f_vending_o")?;
                }
            }
            Object::Sealed {
                furniture,
                item,
                items,
                chance,
            } => {
                furn(furniture)?;
                ensure!(
                    !chance.is_some_and(|r| r.bounds().1 > 100),
                    "invalid sealed item chance"
                );
                ensure!(item.is_some() || items.is_some(), "empty sealed item rule");
                if let Some(rule) = item {
                    rule.validate(SpawnKind::Item, None, catalog)?;
                }
                if let Some(rule) = items {
                    rule.validate(None, catalog)?;
                }
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn apply(
        &self,
        at: Option<Point>,
        canvas: &mut Canvas,
        rng: &mut Random,
        out: &mut SpawnRolls,
        fields: &mut FieldRolls,
        notes: &mut annotations::Rolls<'_>,
        codex_fixes: bool,
        codex_w2_b1: bool,
    ) -> Result<()> {
        // Adding a trap or field cannot perturb existing terrain, loot or actors.
        let rng = match &self.object {
            Object::Trap { .. } => &mut fields.traps,
            Object::Field { .. } => &mut fields.rng,
            _ => rng,
        };
        let catalog = canvas.catalog;
        let attempts = self.repeat.unwrap_or(Range::Fixed(1)).pick(rng).max(1);
        if matches!(self.object, Object::Trap { .. }) {
            fields.trap_attempts = fields
                .trap_attempts
                .checked_add(attempts)
                .context("too many mapgen traps")?;
        } else if matches!(self.object, Object::Field { .. }) {
            ensure!(
                fields.placements.len() + usize::from(attempts) <= usize::from(u16::MAX),
                "too many mapgen fields"
            );
        } else {
            out.reserve(attempts)?;
        }
        for _ in 0..attempts {
            let p = match at {
                Some(p) => p,
                None => Point {
                    x: self.x.context("missing fixture x")?.pick(rng),
                    y: self.y.context("missing fixture y")?.pick(rng),
                },
            };
            let tile = &mut canvas.tiles[index(p, canvas.size.0)];
            let mut filled = "";
            let mut liquid_stack = |id: &str, count: u16| {
                if count > 0 {
                    out.spawns
                        .push(Spawn::new(SpawnKind::Item, id, p, u32::from(count)));
                }
            };
            match &self.object {
                Object::Trap { trap } => {
                    let id = trap.pick(rng);
                    if id != "tr_null" && !tile.terrain.is_some_and(|t| t.trap.is_some()) {
                        tile.trap = Some(&catalog.trap(id).context("unknown projected trap")?.id);
                    }
                }
                Object::Field {
                    field,
                    intensity,
                    age,
                } => fields.placements.push(FieldPlacement {
                    position: p,
                    kind: *field,
                    intensity: *intensity,
                    age: *age,
                }),
                Object::Toilet { amount } => {
                    tile.furniture = catalog.furniture("f_toilet");
                    let amount = amount.unwrap_or(Range::Fixed(0)).pick(rng);
                    liquid_stack("water", if amount == 0 { 24 } else { amount });
                }
                Object::Liquid {
                    liquid,
                    amount,
                    large_amount,
                    chance,
                } => {
                    let chance = chance.unwrap_or(Range::Fixed(1)).pick(rng);
                    if chance > 1 && rng.below(u64::from(chance)) != 0 {
                        continue;
                    }
                    let def_charges = catalog
                        .item_definition(liquid)
                        .context("missing liquid")?
                        .default_charges
                        .max(1);
                    if codex_w2_b1 {
                        let total = match (large_amount, amount) {
                            (Some(r), _) if r.bounds().1 > 0 => r.pick(rng),
                            (_, Some(r)) if r.bounds().1 > 0 => u32::from(r.pick(rng)),
                            _ => u32::from(def_charges),
                        };
                        if total == 0 {
                            continue;
                        }
                        let unit = u32::from(def_charges);
                        let mut full = total / unit;
                        let rem = total % unit;
                        while full > 0 {
                            let batch = full.min(u32::from(u16::MAX));
                            out.spawns
                                .push(Spawn::new(SpawnKind::Item, liquid, p, batch));
                            full -= batch;
                        }
                        if rem > 0 {
                            let seed = rng.0
                                ^ (out.spawns.len() as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
                            out.spawns.push(Spawn {
                                state: Some(Box::new(super::FoundState::fixed_charges(seed, rem))),
                                ..Spawn::new(SpawnKind::Item, liquid, p, 1)
                            });
                        }
                    } else {
                        let count = if codex_fixes {
                            match amount {
                                Some(r) if r.bounds().1 > 0 => r.pick(rng).div_ceil(def_charges),
                                _ => 1,
                            }
                        } else {
                            match amount {
                                Some(r) if r.bounds().1 > 0 => r.pick(rng),
                                _ => def_charges,
                            }
                        };
                        liquid_stack(liquid, count);
                    }
                }
                Object::Pump { fuel } => {
                    let diesel = fuel
                        .as_deref()
                        .map_or_else(|| rng.below(4) == 0, |id| id == "diesel");
                    tile.terrain = catalog.terrain(annotations::pump_terrain(diesel));
                    tile.furniture = None;
                    filled = if diesel { "diesel" } else { "gasoline" };
                }
                Object::Sign => tile.furniture = catalog.furniture("f_sign"),
                Object::Computer => {
                    tile.terrain = catalog.terrain("t_console");
                    tile.furniture = None;
                }
                Object::Vending { reinforced, stock } => {
                    let open = !*reinforced && rng.below(2) == 0;
                    let id = if open {
                        "f_vending_o"
                    } else if *reinforced {
                        "f_vending_reinforced"
                    } else {
                        "f_vending_c"
                    };
                    tile.furniture = catalog.furniture(id);
                    if !open {
                        stock.roll(Some(p), catalog, rng, out)?;
                    }
                }
                Object::Sealed {
                    furniture,
                    item,
                    items,
                    chance,
                } => {
                    let chance = chance.unwrap_or(Range::Fixed(100)).pick(rng);
                    if chance < 100 && rng.below(100) >= u64::from(chance) {
                        continue;
                    }
                    tile.furniture = catalog.furniture(furniture);
                    if let Some(rule) = item {
                        rule.roll(Some(p), catalog, rng, out)?;
                    }
                    if let Some(rule) = items {
                        rule.roll(Some(p), catalog, rng, out)?;
                    }
                }
            }
            if let Some(rule) = &self.note {
                notes.fixture(rule, p, filled);
            }
        }
        Ok(())
    }
}

pub(super) struct FieldRolls {
    pub traps: Random,
    pub trap_attempts: u16,
    pub rng: Random,
    pub placements: Vec<FieldPlacement>,
}
