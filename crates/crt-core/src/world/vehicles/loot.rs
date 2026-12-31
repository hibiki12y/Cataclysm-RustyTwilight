//! The loot of a newly generated vehicle, `vehicle::place_spawn_items`.
//!
//! It is made only in the call that creates the vehicle, so nothing remembers
//! which vehicles are stocked, and nothing new is saved: the loot is ordinary
//! cargo. Turret ammunition belongs to the turret packages: they load it,
//! they do that before the rows below, from a stream of their own
//! (`World::stock_turrets`).
use super::{systems::System, Vehicle, VehiclePrototype, World};
use crate::{
    fingerprint::Fingerprint,
    random::Random,
    world::items::{LootRule, Room},
    Direction, Point, SpawnKind,
};
use anyhow::{ensure, Context, Result};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// The system only binds `items` to the games that have loot. It keeps no
/// state.
pub(super) const ROW: System = System {
    name: "loot",
    wave: crate::world::gates::VEH_LOOT,
    reads: &["items", "ammo", "ammo_types", "ammo_qty"],
    ..System::NONE
};

/// One row of `items` of a BN vehicle, `vehicle_item_spawn`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LootEntry {
    pub offset: [i16; 2],
    pub z: i16,
    pub chance: i32,
    pub ammo: u8,
    pub magazine: u8,
    pub items: Vec<String>,
    pub groups: Vec<String>,
}

fn names(value: &Value) -> Result<Vec<String>> {
    match value {
        Value::Null => Ok(vec![]),
        Value::String(id) => Ok(vec![id.clone()]),
        _ => serde_json::from_value(value.clone()).context("loot names"),
    }
}

impl LootEntry {
    fn read(row: &Map<String, Value>) -> Result<Self> {
        const KEYS: [&str; 8] = [
            "x",
            "y",
            "z",
            "chance",
            "ammo",
            "magazine",
            "items",
            "item_groups",
        ];
        for key in row.keys() {
            ensure!(
                key.starts_with("//") || KEYS.contains(&key.as_str()),
                "unknown vehicle loot field {key}"
            );
        }
        let number = |key: &str| -> Result<Option<i64>> {
            row.get(key)
                .map(|v| v.as_i64().with_context(|| format!("loot {key}")))
                .transpose()
        };
        let needed = |key: &str| number(key)?.with_context(|| format!("loot without {key}"));
        // BN clamps both chances.
        let percent =
            |key: &str| -> Result<u8> { Ok(number(key)?.unwrap_or(0).clamp(0, 100) as u8) };
        let list = |key: &str| row.get(key).map_or(Ok(vec![]), names);
        Ok(Self {
            offset: [needed("x")?.try_into()?, needed("y")?.try_into()?],
            z: number("z")?.unwrap_or(0).try_into()?,
            chance: needed("chance")?.try_into()?,
            ammo: percent("ammo")?,
            magazine: percent("magazine")?,
            items: list("items")?,
            groups: list("item_groups")?,
        })
    }
}

impl VehiclePrototype {
    /// All rows of the loot of this model, in BN order.
    pub fn loot(&self) -> Result<Vec<LootEntry>> {
        let rows = self.extra.get::<Vec<Map<String, Value>>>("items")?;
        rows.iter().flatten().map(LootEntry::read).collect()
    }
}

/// A stream of its own for each vehicle, so that loot moves no other draw and
/// does not depend on the order of visits. `twin` tells apart two vehicles of
/// one map that are asked for on the same square.
fn stream(seed: u64, v: &Vehicle, twin: Option<u64>) -> Result<Random> {
    let mut hash = Fingerprint::new();
    hash.record(&(
        "vehicle loot",
        seed,
        &v.zone,
        &v.prototype,
        v.origin,
        v.facing,
    ))?;
    if let Some(twin) = twin {
        hash.record(&twin)?;
    }
    Ok(Random(hash.finish()))
}

impl World<'_> {
    /// Let the map hooks of mods change the empty vehicles that the caller has
    /// just created, then fill them. Either both happen or neither.
    pub(in crate::world) fn furnish_vehicles(&mut self, ids: &[u32], seed: u64) -> Result<()> {
        let mut next = self.clone();
        next.run_vehicle_hooks(ids)?;
        next.stock_vehicles(ids, seed)?;
        *self = next;
        Ok(())
    }

    /// The same for vehicles that were filled before their collisions, as BN
    /// fills them. Only a vehicle that a hook replaces is filled again.
    pub(super) fn furnish_stocked_vehicles(&mut self, ids: &[u32], seed: u64) -> Result<()> {
        let mut next = self.clone();
        let replaced = next.run_vehicle_hooks(ids)?;
        next.stock_vehicles(&replaced, seed)?;
        *self = next;
        Ok(())
    }

    /// Returns the vehicles that a hook replaced. BN's replace_vehicle removes
    /// the old vehicle with its cargo.
    fn run_vehicle_hooks(&mut self, _ids: &[u32]) -> Result<Vec<u32>> {
        #[cfg(feature = "lua")]
        {
            let loot = self.in_wave(crate::world::gates::VEH_LOOT);
            self.lua_map_hook(_ids, loot)
        }
        #[cfg(not(feature = "lua"))]
        Ok(vec![])
    }

    /// Fill the vehicles that the caller has just created. Does nothing
    /// before the gate.
    pub(in crate::world) fn stock_vehicles(&mut self, ids: &[u32], seed: u64) -> Result<()> {
        if !self.in_wave(crate::world::gates::VEH_LOOT) || ids.is_empty() {
            return Ok(());
        }
        ensure!(
            ids.iter().all(|&id| self.vehicle(id).is_some()),
            "missing generated vehicle"
        );
        let mut next = self.clone();
        let ids: Vec<u32> = ids.iter().flat_map(|&id| self.deck_ids(id)).collect();
        next.stock_turrets(&ids, seed)?;
        for id in ids {
            next.fill_deck(id, seed)?;
        }
        *self = next;
        Ok(())
    }

    /// Fill the cargo of one deck, which has none yet.
    pub(super) fn fill_deck(&mut self, id: u32, seed: u64) -> Result<()> {
        let v = self.vehicle(id).context("missing vehicle")?.clone();
        let (cargo, parts) = self.load_vehicle(&v, seed, None)?.into_iter().unzip();
        let refrigeration = self.vehicle_refrigeration_enabled();
        let v = self.vehicle_mut(id);
        v.cargo = cargo;
        if refrigeration {
            v.cargo_parts = parts;
        }
        Ok(())
    }

    /// Make the loot of a new vehicle, which need not be in the fleet yet.
    /// Returns each item with the part that holds it. Empty before the gate.
    pub(super) fn load_vehicle(
        &mut self,
        v: &Vehicle,
        seed: u64,
        twin: Option<u64>,
    ) -> Result<Vec<(u64, usize)>> {
        let mut loaded = Vec::new();
        if !self.in_wave(crate::world::gates::VEH_LOOT) {
            return Ok(loaded);
        }
        let fleet = self.fleet.as_ref().context("vehicles disabled")?;
        let data = fleet.data.clone();
        let Some(prototype) = data.prototypes().get(&v.prototype) else {
            return Ok(loaded);
        };
        let entries = prototype.loot()?;
        if entries.is_empty() {
            return Ok(loaded);
        }
        ensure!(
            v.folded_item.is_none() && v.cargo.is_empty(),
            "loot needs a new vehicle"
        );
        let mut rng = stream(seed, v, twin)?;
        let catalog = self.map.catalog();
        let mut rooms = BTreeMap::new();
        for entry in entries {
            // BN stops when rng(1, 100) is above the chance.
            if rng.below(100) as i64 >= i64::from(entry.chance) {
                continue;
            }
            let cargo = v.parts.iter().enumerate().find(|(_, p)| {
                entry.z == i16::from(prototype.lowest) + i16::from(v.level())
                    && p.offset == entry.offset
                    && data.parts()[&p.part].flags.contains("CARGO")
            });
            // BN rolls one_in(2) for a broken compartment, but add_item then
            // refuses every item: it stays empty.
            let Some((index, part)) = cargo.filter(|(_, p)| p.hp > 0) else {
                continue;
            };
            let size = data.parts()[&part.part].size_ml;
            let mut pieces = Vec::new();
            for item in &entry.items {
                if catalog.item_kind(item).is_some() && catalog.spawn_enabled(SpawnKind::Item, item)
                {
                    pieces.push((catalog.cargo_item(item, &mut rng)?, false));
                }
            }
            for group in &entry.groups {
                if catalog.has_cargo_group(group) {
                    let made = catalog.cargo_group(group, &mut rng)?;
                    pieces.extend(made.into_iter().map(|piece| (piece, true)));
                }
            }
            pieces.retain(|(piece, _)| catalog.keeps_cargo(piece, &mut rng));
            let room = rooms.entry(index).or_insert(Room {
                free_ml: size,
                slots: Room::SLOTS,
            });
            for (piece, found) in pieces {
                let rule = LootRule {
                    ammo: entry.ammo,
                    magazine: entry.magazine,
                    found,
                };
                let stored = self.stow_loot(piece, rule, room, &mut rng)?;
                loaded.extend(stored.into_iter().map(|id| (id, index)));
            }
        }
        Ok(loaded)
    }

    /// Spawn one vehicle with its loot. `None` if the place is blocked. An
    /// error is bad data.
    pub fn spawn_stocked_vehicle(
        &mut self,
        prototype: &str,
        origin: Point,
        facing: Direction,
        fuel_pct: u8,
        seed: u64,
    ) -> Result<Option<u32>> {
        let fleet = self.fleet.as_ref().context("vehicles disabled")?;
        ensure!(
            fleet.data.prototypes().contains_key(prototype),
            "unknown vehicle {prototype}"
        );
        let mut next = self.clone();
        let Ok(id) = next.spawn_vehicle(prototype, origin, facing, fuel_pct) else {
            return Ok(None);
        };
        next.stock_vehicles(&[id], seed)?;
        *self = next;
        Ok(Some(id))
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        vehicles::VehicleCatalog, Calendar, Catalog, Direction, MapSpec, Point, Wave, World,
    };
    use serde_json::json;
    use std::path::Path;

    /// BN's add_item refuses every item for a broken part, so a broken
    /// compartment stays empty and takes no item id. The car has a certain
    /// row and is checked whole and broken.
    #[test]
    fn a_broken_compartment_stays_empty() {
        let data = Catalog::load_for_mission(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
        )
        .unwrap();
        let cars = VehicleCatalog::from_json(
            &json!([
                {"type":"vehicle_part","id":"trunk","item":"frame","durability":40,
                 "flags":["CARGO"],"size":"100 L"},
                {"type":"vehicle","id":"car","parts":[{"x":0,"y":0,"part":"trunk"}],
                 "items":[{"x":0,"y":0,"chance":100,"items":["rag"]}]}
            ])
            .to_string(),
        )
        .unwrap();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":vec![".".repeat(12);12],"fill_ter":"t_pavement"}))
                .unwrap();
        for (hp, count) in [(40, 1), (0, 0)] {
            let mut w = World::new(spec.build(&data).unwrap(), Point { x: 1, y: 1 }).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.enable_vehicles(&cars, Calendar::default()).unwrap();
            let id = w
                .spawn_vehicle("car", Point { x: 5, y: 5 }, Direction::East, 0)
                .unwrap();
            w.vehicle_mut(id).parts[0].hp = hp;
            w.stock_vehicles(&[id], 7).unwrap();
            assert_eq!(w.vehicle(id).unwrap().cargo.len(), count, "{hp}");
        }
    }

    /// BN stocks the turrets of a new vehicle from the blueprint. The humvee
    /// gun gets 3 to 30 rounds in 60 of 100 cases, the test vehicle always 100.
    /// An old game stocks nothing, and the state survives a restore.
    #[test]
    fn new_turrets_come_with_the_rounds_of_the_blueprint() {
        let data = crate::catalog::checkout::data();
        let cars =
            VehicleCatalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
                .unwrap();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":vec![".".repeat(24);24],"fill_ter":"t_pavement"}))
                .unwrap();
        for (wave, rounds) in [
            (Wave::CURRENT, 100),
            (Wave::of_release("0.209.0").unwrap(), 0),
        ] {
            let build = || {
                let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 1 }).unwrap();
                w.enable_wave(wave).unwrap();
                w.set_survivor(crate::Survivor::new(data)).unwrap();
                w.enable_injuries().unwrap();
                w.enable_combat().unwrap();
                w.enable_ranged().unwrap();
                w.enable_vehicles(&cars, Calendar::default()).unwrap();
                w
            };
            let mut w = build();
            let id = w
                .spawn_stocked_vehicle("turret_test", Point { x: 12, y: 12 }, Direction::East, 0, 7)
                .unwrap()
                .unwrap();
            let loaded: u64 = w
                .vehicle_turrets(id)
                .into_iter()
                .filter_map(|at| w.turret(at))
                .map(|view| view.rounds)
                .sum();
            assert_eq!(loaded, rounds, "{wave:?}");
            let snap = w.snapshot().unwrap();
            let mut again = build();
            again.restore_snapshot(&snap, |_| unreachable!()).unwrap();
            assert_eq!(
                serde_json::to_value(again.snapshot().unwrap()).unwrap(),
                serde_json::to_value(snap).unwrap()
            );
        }
    }
}
