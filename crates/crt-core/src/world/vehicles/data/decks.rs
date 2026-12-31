//! Prototypes with several decks, and the catalog without them for the games
//! that started before vehicles had decks.
use super::{Extra, Mount, Rules, VehicleCatalog, VehiclePrototype};
use crate::{
    fingerprint::Fingerprint, mapgen::weights::Weighted, random::Random, world::gates, Wave,
};
use anyhow::{ensure, Context, Result};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, OnceLock},
};

/// The `z` of a part, a layer or an item rule. The ground is 0.
pub(in crate::world::vehicles) fn height(entry: &Value) -> Result<i8> {
    match entry.get("z") {
        None => Ok(0),
        Some(z) => z
            .as_i64()
            .and_then(|z| i8::try_from(z).ok())
            .context("invalid height of a vehicle deck"),
    }
}

/// The rows of a blueprint, each with its height and its number in the layer.
/// A plain list of rows is one layer on the ground.
pub(super) fn blueprint(row: &Value) -> Result<Vec<(i8, usize, &str)>> {
    let list = row["blueprint"]
        .as_array()
        .context("missing vehicle blueprint")?;
    if !list.iter().any(Value::is_object) {
        return rows(0, list);
    }
    let mut heights = BTreeSet::new();
    let mut all = Vec::new();
    for layer in list {
        ensure!(layer.get("z").is_some(), "a blueprint layer without height");
        let z = height(layer)?;
        ensure!(heights.insert(z), "two blueprint layers at height {z}");
        all.extend(rows(
            z,
            layer["rows"].as_array().context("invalid blueprint")?,
        )?);
    }
    Ok(all)
}

fn rows(z: i8, lines: &[Value]) -> Result<Vec<(i8, usize, &str)>> {
    lines
        .iter()
        .enumerate()
        .map(|(y, line)| Ok((z, y, line.as_str().context("invalid blueprint")?)))
        .collect()
}

/// Mounts in the order of the data, sorted into decks.
#[derive(Default)]
pub(super) struct Stack {
    ground: Vec<Mount>,
    others: BTreeMap<i8, Vec<Mount>>,
}

impl Stack {
    pub fn with_capacity(n: usize) -> Self {
        Self {
            ground: Vec::with_capacity(n),
            others: BTreeMap::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.ground.len() + self.others.values().map(Vec::len).sum::<usize>()
    }

    pub fn add(&mut self, z: i8, mount: Mount) {
        match z {
            0 => self.ground.push(mount),
            _ => self.others.entry(z).or_default().push(mount),
        }
    }

    /// The lowest deck becomes the first one, whatever its height in the data.
    pub fn prototype(mut self, name: String, extra: Extra) -> Result<VehiclePrototype> {
        if !self.ground.is_empty() && !self.others.is_empty() {
            self.others.insert(0, std::mem::take(&mut self.ground));
        }
        let lowest = self.others.keys().next().copied().unwrap_or(0);
        ensure!(
            self.others
                .keys()
                .enumerate()
                .all(|(i, &z)| i64::from(z) == i64::from(lowest) + i as i64),
            "a gap between vehicle decks"
        );
        let mut decks = self.others.into_values();
        let parts = decks.next().unwrap_or(self.ground);
        Ok(VehiclePrototype {
            name,
            parts,
            decks: decks.collect(),
            lowest,
            extra,
        })
    }
}

impl VehiclePrototype {
    /// The mounts of one deck. The lowest is 0.
    pub fn deck(&self, level: u8) -> &[Mount] {
        match level.checked_sub(1) {
            None => &self.parts,
            Some(i) => self.decks.get(usize::from(i)).map_or(&[], Vec::as_slice),
        }
    }
}

/// Parts that exist only to join decks.
const PASSAGES: [&str; 2] = ["VEHICLE_STAIRS_UP", "VEHICLE_STAIRS_DOWN"];
/// Vehicle prototypes introduced under `W_FLOATING_CARGO_SHIP`.
const WAVE_CARGO_SHIPS: &[&str] = &["cargo_ship"];
/// Mapgen overmap terrain prefix introduced under `W_FLOATING_CARGO_SHIP`.
const WAVE_CARGO_SHIP_TERRAIN_PREFIX: &str = "floating_cargo_ship_";

fn default_chance() -> u8 {
    100
}

/// A creature entry declared in a vehicle prototype's `"monsters"` field for
/// multi-deck ships under `W_FLOATING_CARGO_SHIP`.
#[derive(Clone, Debug, serde::Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct ShipMonsterSpawn {
    pub x: i16,
    pub y: i16,
    #[serde(default)]
    pub z: i8,
    #[serde(default = "default_chance")]
    pub chance: u8,
    #[serde(default)]
    pub monster: Option<String>,
    #[serde(default)]
    pub group: Option<String>,
}

impl VehiclePrototype {
    /// Creature spawns declared on this prototype (`"monsters"`). Ignored
    /// before `W_FLOATING_CARGO_SHIP` and omitted from pre-wave fingerprints.
    pub(crate) fn ship_monsters(&self) -> Result<Vec<ShipMonsterSpawn>> {
        let entries = self
            .extra
            .get::<Vec<ShipMonsterSpawn>>("monsters")?
            .unwrap_or_default();
        for entry in &entries {
            ensure!(
                entry.chance <= 100 && entry.monster.is_some() ^ entry.group.is_some(),
                "invalid vehicle monster spawn"
            );
        }
        Ok(entries)
    }
}

impl VehicleCatalog {
    /// The catalog of a game with the rules of `wave`. Games before
    /// `W_FLOATING_CARGO_SHIP` exclude `cargo_ship` and its mapgen placements;
    /// games before `VEH_DECKS` additionally exclude multi-deck prototypes and
    /// passage parts. Both preserve the exact pre-wave catalog fingerprint.
    pub(crate) fn of_wave(&self, wave: Option<Wave>) -> &Self {
        if wave.is_some_and(|w| w.reaches(gates::W_FLOATING_CARGO_SHIP)) {
            return self;
        }
        let without_ship = if self.0.has_floating_cargo_ship() {
            self.0
                .flat
                .get_or_init(|| self.0.without_floating_cargo_ship().map(Self))
                .as_ref()
                .unwrap_or(self)
        } else {
            self
        };
        if wave.is_some_and(|w| w.reaches(gates::VEH_DECKS)) {
            return without_ship;
        }
        without_ship
            .0
            .flat
            .get_or_init(|| without_ship.0.without_decks().map(Self))
            .as_ref()
            .unwrap_or(without_ship)
    }

    /// The prototype that a mapgen entry names, itself or through a group.
    pub(crate) fn choose<'a>(&'a self, name: &'a str, rng: &mut Random) -> Option<&'a str> {
        let Some(group) = self.groups().get(name) else {
            return Some(self.0.lone.get(name).map_or(name, String::as_str));
        };
        let choices = Weighted::from_counts(group.iter().map(|(id, n)| (id.as_str(), *n))).ok()?;
        Some(*choices.pick(rng))
    }
}

impl Rules {
    fn has_floating_cargo_ship(&self) -> bool {
        WAVE_CARGO_SHIPS
            .iter()
            .any(|&id| self.prototypes.contains_key(id))
            || self
                .placements
                .keys()
                .any(|id| id.starts_with(WAVE_CARGO_SHIP_TERRAIN_PREFIX))
            || self.groups.values().any(|group| {
                group
                    .iter()
                    .any(|(model, _)| WAVE_CARGO_SHIPS.contains(&model.as_str()))
            })
    }

    fn without_floating_cargo_ship(&self) -> Option<Arc<Self>> {
        if !self.has_floating_cargo_ship() {
            return None;
        }
        let mut stripped = self.clone();
        stripped.flat = OnceLock::new();
        for &id in WAVE_CARGO_SHIPS {
            stripped.prototypes.remove(id);
        }
        stripped
            .placements
            .retain(|om, _| !om.starts_with(WAVE_CARGO_SHIP_TERRAIN_PREFIX));
        for (id, group) in &self.groups {
            let mut rest = group.clone();
            rest.retain(|(model, _)| !WAVE_CARGO_SHIPS.contains(&model.as_str()));
            if rest.len() == group.len() {
                continue;
            }
            if rest.len() < 2 {
                stripped.groups.remove(id);
                if let Some((model, _)) = rest.pop() {
                    stripped.lone.insert(id.clone(), model);
                }
            } else {
                stripped.groups.insert(id.clone(), rest);
            }
        }
        for variant in stripped.placements.values_mut().flatten() {
            variant.rename(&stripped.lone);
        }
        let mut hash = Fingerprint::new();
        hash.record(&stripped).ok()?;
        stripped.hash = hash.finish();
        Some(Arc::new(stripped))
    }

    /// `None` if the data has nothing about decks.
    fn without_decks(&self) -> Option<Arc<Self>> {
        let joins = |id: &String| PASSAGES.iter().any(|&f| self.parts[id].flags.contains(f));
        let tall = |id: &String| {
            let model = &self.prototypes[id];
            !model.decks.is_empty() || model.parts.iter().any(|m| joins(&m.part))
        };
        if !self.parts.keys().any(joins) && !self.prototypes.keys().any(tall) {
            return None;
        }
        let mut flat = self.clone();
        flat.flat = OnceLock::new();
        // The numbers of the parts stay, because clients read the full catalog.
        flat.parts.retain(|id, _| !joins(id));
        flat.prototypes.retain(|id, _| !tall(id));
        for (id, group) in &self.groups {
            let mut rest = group.clone();
            rest.retain(|(model, _)| !tall(model));
            if rest.len() == group.len() {
                continue;
            }
            // A group made for the choice between one vehicle and its taller
            // version. The map named the vehicle itself, without a roll.
            if rest.len() < 2 {
                flat.groups.remove(id);
                if let Some((model, _)) = rest.pop() {
                    flat.lone.insert(id.clone(), model);
                }
            } else {
                flat.groups.insert(id.clone(), rest);
            }
        }
        for variant in flat.placements.values_mut().flatten() {
            variant.rename(&flat.lone);
        }
        let mut hash = Fingerprint::new();
        hash.record(&flat).ok()?;
        flat.hash = hash.finish();
        Some(Arc::new(flat))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn part(id: &str, flags: &[&str]) -> Value {
        json!({"type":"vehicle_part","id":id,"item":id,"location":"center","symbol":"x",
            "durability":10,"flags":flags})
    }

    /// The part `f`, two flat vehicles, and what a mapgen row and a group ask for.
    fn flat_rows(wanted: &str, group: Value) -> Vec<Value> {
        vec![
            part("f", &[]),
            json!({"type":"vehicle","id":"bus","name":"Bus","parts":[{"x":0,"y":0,"part":"f"}]}),
            json!({"type":"vehicle","id":"car","name":"Car","parts":[{"x":0,"y":0,"part":"f"}]}),
            json!({"type":"vehicle_group","id":"city","vehicles":group}),
            json!({"type":"mapgen","om_terrain":["road"],"object":{"place_vehicles":[
                {"vehicle":wanted,"x":3,"y":4,"chance":50}]}}),
        ]
    }

    fn catalog(rows: &[Value]) -> VehicleCatalog {
        VehicleCatalog::from_json(&json!(rows).to_string()).unwrap()
    }

    /// Why: the same bus must come out of rows with heights, of layers and of a list that starts
    /// under the ground. How: write it in the three forms and compare the decks. A layer without
    /// a height, a height twice and a gap between decks are refused.
    #[test]
    fn a_prototype_reads_its_decks_from_every_form() {
        let palette = json!({"a":["f"],"b":["f","s"]});
        let layered = |blueprint: Value| {
            json!({"type":"vehicle","id":"v","name":"V","palette":palette,
                "blueprint_origin":{"x":1,"y":0},"blueprint":blueprint})
        };
        let load = |row: Value| {
            let rows = [part("f", &[]), part("s", &["VEHICLE_STAIRS_UP"]), row];
            VehicleCatalog::from_json(&json!(rows).to_string())
        };
        let mounts = |deck: &[Mount]| -> Vec<(String, [i16; 2])> {
            deck.iter().map(|m| (m.part.clone(), m.offset)).collect()
        };
        let f = |x| ("f".to_owned(), [x, 0]);
        let s = |x| ("s".to_owned(), [x, 0]);
        for row in [
            layered(json!([{"z":0,"rows":["ab"]},{"z":1,"rows":[" a"]}])),
            layered(json!([{"z":1,"rows":[" a"]},{"z":0,"rows":["ab"]}])),
            layered(json!([{"z":-1,"rows":["ab"]},{"z":0,"rows":[" a"]}])),
            json!({"type":"vehicle","id":"v","name":"V","parts":[
                {"x":-1,"y":0,"part":"f"},{"x":0,"y":0,"z":0,"parts":["f","s"]},
                {"x":0,"y":0,"z":1,"part":"f"}]}),
        ] {
            let data = load(row).unwrap();
            let model = &data.prototypes()["v"];
            assert_eq!(mounts(model.deck(0)), [f(-1), f(0), s(0)]);
            assert_eq!(mounts(model.deck(1)), [f(0)]);
            assert!(model.deck(2).is_empty());
        }
        for blueprint in [
            json!([{"rows":["a"]}]),
            json!([{"z":0,"rows":["a"]},{"z":0,"rows":["b"]}]),
            json!([{"z":0,"rows":["a"]},{"z":2,"rows":["a"]}]),
        ] {
            assert!(load(layered(blueprint)).is_err());
        }
    }

    /// Why: a campaign that began before the double-decker bus must roll the same vehicles and
    /// find its fingerprint again. How: compare the catalog of an old wave with one from data
    /// without decks, then the choices of both for many seeds. The group that only offers the
    /// taller version takes no roll, because the map named the bus itself then.
    #[test]
    fn an_older_game_sees_the_catalog_without_decks() {
        let old = catalog(&flat_rows("bus", json!([["bus", 50], ["car", 7]])));
        let mut rows = flat_rows("either", json!([["bus", 50], ["tall", 10], ["car", 7]]));
        rows.extend([
            part("stairs", &["VEHICLE_STAIRS_UP"]),
            json!({"type":"vehicle","id":"tall","name":"Tall","parts":[
                {"x":0,"y":0,"part":"f"},{"x":0,"y":0,"z":1,"part":"f"}]}),
            json!({"type":"vehicle_group","id":"either","vehicles":[["bus",100],["tall",20]]}),
        ]);
        let new = catalog(&rows);
        let before = Wave::of_release("0.210.0");
        let flat = new.of_wave(before);
        assert_eq!(flat.0.hash, old.0.hash);
        assert_ne!(new.0.hash, old.0.hash);
        assert!(!flat.parts().contains_key("stairs") && !flat.prototypes().contains_key("tall"));
        for seed in 0..200 {
            let roll = |data: &VehicleCatalog, name| {
                let mut rng = Random(seed);
                (data.choose(name, &mut rng).map(str::to_owned), rng.0)
            };
            assert_eq!(roll(flat, "city"), roll(&old, "city"));
            assert_eq!(roll(flat, "either"), (Some("bus".to_owned()), seed));
        }
        assert_eq!(new.of_wave(Some(Wave::CURRENT)).0.hash, new.0.hash);
        assert_eq!(old.of_wave(before).0.hash, old.0.hash);
        // Both number the parts alike, so a client may read either.
        assert_eq!(flat.part_id("f"), new.part_id("f"));
    }

    /// Why: pre-`W_FLOATING_CARGO_SHIP` saves (`0.234.0` and `< VEH_DECKS`) must keep their exact
    /// vehicle catalog fingerprint after adding `cargo_ship` and `floating_cargo_ship_*` mapgen.
    /// How: compare `of_wave(0.234.0)` and `of_wave(0.210.0)` against catalogs built without
    /// `cargo_ship` and its placements, and verify `"monsters"` parses cleanly via `extra`.
    #[test]
    fn pre_wave_catalog_matches_hash_without_cargo_ship() {
        let mut base_rows = flat_rows("bus", json!([["bus", 50], ["car", 7]]));
        let old_flat = catalog(&base_rows);
        base_rows.extend([
            part("stairs", &["VEHICLE_STAIRS_UP"]),
            part("landing", &["VEHICLE_STAIRS_DOWN"]),
            json!({"type":"vehicle","id":"bus_tall","name":"Tall Bus","parts":[
                {"x":0,"y":0,"z":0,"parts":["f","stairs"]},
                {"x":0,"y":0,"z":1,"parts":["f","landing"]}]}),
        ]);
        let pre_ship = catalog(&base_rows);
        let mut with_ship_rows = base_rows;
        with_ship_rows.extend([
            json!({"type":"vehicle","id":"cargo_ship","name":"Cargo Ship",
                "parts":[
                    {"x":0,"y":0,"z":0,"parts":["f","stairs"]},
                    {"x":0,"y":0,"z":1,"parts":["f","landing"]}],
                "monsters":[{"x":0,"y":0,"z":0,"chance":100,"monster":"mon_zombie"}]}),
            json!({"type":"vehicle_group","id":"ship_or_bus","vehicles":[["bus",50],["cargo_ship",10]]}),
            json!({"type":"mapgen","om_terrain":["floating_cargo_ship_b"],"object":{
                "place_vehicles":[{"vehicle":"cargo_ship","x":12,"y":12,"chance":100}]}}),
        ]);
        let with_ship = catalog(&with_ship_rows);
        let pre_wave = Wave::try_from(gates::W_FLOATING_CARGO_SHIP - 1).ok();
        let v0210 = Wave::of_release("0.210.0");
        let filtered_234 = with_ship.of_wave(pre_wave);
        assert_eq!(filtered_234.0.hash, pre_ship.0.hash);
        assert_ne!(with_ship.0.hash, pre_ship.0.hash);
        assert!(!filtered_234.prototypes().contains_key("cargo_ship"));
        assert!(!filtered_234
            .0
            .placements
            .contains_key("floating_cargo_ship_b"));
        assert_eq!(
            filtered_234.choose("ship_or_bus", &mut Random(0)),
            Some("bus")
        );
        let filtered_210 = with_ship.of_wave(v0210);
        assert_eq!(filtered_210.0.hash, old_flat.0.hash);
        assert!(!filtered_210.prototypes().contains_key("bus_tall"));
        assert_eq!(
            with_ship.of_wave(Some(Wave::CURRENT)).0.hash,
            with_ship.0.hash
        );
        let spawns = with_ship.prototypes()["cargo_ship"]
            .ship_monsters()
            .unwrap();
        assert_eq!(spawns.len(), 1);
        assert_eq!(spawns[0].monster.as_deref(), Some("mon_zombie"));
        assert_eq!(spawns[0].chance, 100);
    }
}
