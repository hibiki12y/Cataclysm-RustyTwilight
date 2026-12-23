//! The loot of a newly generated vehicle, `vehicle::place_spawn_items`.
//!
//! It is made only in the call that creates the vehicle, so nothing remembers
//! which vehicles are stocked, and nothing new is saved: the loot is ordinary
//! cargo. Turret ammunition belongs to the turret packages. When they load it,
//! they do that before the rows below, from a stream of their own.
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
    reads: &["items"],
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
        let percent = |key: &str| -> Result<u8> { Ok(number(key)?.unwrap_or(0).clamp(0, 100) as u8) };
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
/// does not depend on the order of visits.
fn stream(seed: u64, v: &Vehicle) -> Result<Random> {
    let mut hash = Fingerprint::new();
    hash.record(&(
        "vehicle loot",
        seed,
        &v.zone,
        &v.prototype,
        v.origin,
        v.facing,
    ))?;
    Ok(Random(hash.finish()))
}

impl World<'_> {
    /// Let the map hooks of mods change the vehicles that the caller has just
    /// created, then fill them. Either both happen or neither.
    pub(in crate::world) fn furnish_vehicles(&mut self, ids: &[u32], seed: u64) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let mut next = self.clone();
        #[cfg(feature = "lua")]
        next.lua_mapgen(ids)?;
        next.stock_vehicles(ids, seed)?;
        *self = next;
        Ok(())
    }

    /// Fill the vehicles that the caller has just created. Does nothing
    /// before the gate.
    pub(in crate::world) fn stock_vehicles(&mut self, ids: &[u32], seed: u64) -> Result<()> {
        if !self.in_wave(crate::world::gates::VEH_LOOT) || ids.is_empty() {
            return Ok(());
        }
        let mut next = self.clone();
        for &id in ids {
            next.stock_vehicle(id, seed)?;
        }
        *self = next;
        Ok(())
    }

    fn stock_vehicle(&mut self, id: u32, seed: u64) -> Result<()> {
        let fleet = self.fleet.as_ref().context("vehicles disabled")?;
        let data = fleet.data.clone();
        let v = self.vehicle(id).context("missing generated vehicle")?;
        let Some(prototype) = data.prototypes().get(&v.prototype) else {
            return Ok(());
        };
        let entries = prototype.loot()?;
        if entries.is_empty() {
            return Ok(());
        }
        ensure!(
            v.folded_item.is_none() && v.cargo.is_empty(),
            "loot needs a new vehicle"
        );
        let mut rng = stream(seed, v)?;
        let catalog = self.map.catalog();
        let refrigeration = self.vehicle_refrigeration_enabled();
        let mut rooms = BTreeMap::new();
        for entry in entries {
            // BN stops when rng(1, 100) is above the chance.
            if rng.below(100) as i64 >= i64::from(entry.chance) {
                continue;
            }
            let v = self.vehicle(id).expect("checked");
            let cargo = v.parts.iter().enumerate().find(|(_, p)| {
                entry.z == 0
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
                if catalog.item_kind(item).is_some()
                    && catalog.spawn_enabled(SpawnKind::Item, item)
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
                let v = self.vehicle_mut(id);
                if refrigeration {
                    v.cargo_parts.extend(stored.iter().map(|_| index));
                }
                v.cargo.extend(stored);
            }
        }
        Ok(())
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
        let spec: MapSpec = serde_json::from_value(
            json!({"rows":vec![".".repeat(12);12],"fill_ter":"t_pavement"}),
        )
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
}
