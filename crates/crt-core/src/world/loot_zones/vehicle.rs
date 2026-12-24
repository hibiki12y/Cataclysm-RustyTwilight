//! Zones that BN keeps in a vehicle and moves with it.
use super::{data::LootCatalog, LootZone, World, ZoneSquare};
use crate::Point;
use serde_json::Value;
use std::collections::BTreeSet;

impl LootZone {
    /// One `zone` record of BN `vehicle::serialize`. None for a zone that this
    /// game cannot have.
    pub(in crate::world) fn from_vehicle(
        row: &Value,
        known: &LootCatalog,
        warnings: &mut BTreeSet<String>,
    ) -> Option<Self> {
        let mut row = row.clone();
        row.as_object_mut()?.remove("is_vehicle");
        match super::import::read(&row, known, warnings) {
            Ok(zone) => zone,
            Err(_) => {
                warnings.insert("A damaged BN vehicle zone was omitted.".into());
                None
            }
        }
    }
}

impl World<'_> {
    fn square_on(&self, map: &str, at: Point) -> Option<ZoneSquare> {
        let area = self.zone_map(map)?;
        area.at(at)?;
        Some(match area.absolute_position(at) {
            Some(at) => ZoneSquare { map: None, at },
            None => ZoneSquare {
                map: Some(map.to_owned()),
                at: [at.x.into(), at.y.into(), area.elevation().into()],
            },
        })
    }

    /// Put an imported vehicle zone on one square. Returns its id.
    pub(in crate::world) fn bind_vehicle_zone(
        &mut self,
        zone: &LootZone,
        map: &str,
        at: Point,
    ) -> Option<u64> {
        if !self.in_wave(2) {
            return None;
        }
        let square = self.square_on(map, at)?;
        let mut zone = zone.clone();
        (zone.map, zone.start, zone.end) = (square.map, square.at, square.at);
        self.loot_zones.push(zone).ok()
    }

    /// False if the zone is gone.
    pub(in crate::world) fn move_vehicle_zone(&mut self, id: u64, map: &str, at: Point) -> bool {
        let Some(square) = self.square_on(map, at) else {
            return true;
        };
        let zone = self.loot_zones.zones.iter_mut().find(|z| z.id == id);
        zone.map(|zone| (zone.map, zone.start, zone.end) = (square.map, square.at, square.at))
            .is_some()
    }

    pub(in crate::world) fn drop_vehicle_zone(&mut self, id: u64) {
        self.loot_zones.zones.retain(|z| z.id != id);
    }
}
