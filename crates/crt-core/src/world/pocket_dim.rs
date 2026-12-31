//! BN `iuse_pocket_dimension` (`src/iuse_actor.cpp:7511-7898`) and
//! `pocket_dimension_key` (`data/json/items/tool/dimensional_travel.json:56-77`).
//!
//! Each key creates and tracks a bounded 24x24 pocket zone backed by the
//! world's zone switcher (`World::place_in_zone`). State lives in a
//! [`Subsystem`] inside `World::features` and is gated on
//! [`gates::ITEMS_POCKET_DIMENSION`].

use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::{
    random::Random,
    world::{features::subsystem::Subsystem, gates, World, MOVES_PER_TURN},
    Catalog, Cell, Map, Point, UseRule,
};

/// Fixed bounded pocket dimension footprint (24x24, matching one OMT sector).
pub const POCKET_SIZE: u16 = 24;
/// Canonical zone id prefix for pocket dimension zones.
pub const POCKET_PREFIX: &str = "pocket/";

/// Persistent state of one initialized pocket dimension key.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PocketEntry {
    pub item: u64,
    pub zone: String,
    pub pocket_name: String,
    pub entry_mapgen: String,
    pub boundary_terrain: String,
    /// Empty when the player is outside and the key is unlocked for reuse
    /// (`src/iuse_actor.cpp:7879`).
    pub return_zone: String,
    pub return_point: Point,
    pub entry_point: Point,
    pub lifetime_seconds: Option<u64>,
    pub last_exit_seconds: Option<u64>,
    pub terrain_generated: bool,
}

/// Outcome of activating a `pocket_dimension` item.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PocketOutcome {
    Entered {
        zone: String,
        name: String,
    },
    Exited {
        zone: String,
    },
    /// Refused because the key is tied to a different return zone
    /// (`src/iuse_actor.cpp:7559-7563`).
    WrongOrigin,
}

/// World-level registry of initialized pocket dimension keys.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct PocketDimensions {
    entries: BTreeMap<u64, PocketEntry>,
}

impl PocketDimensions {
    pub(in crate::world) fn boundary_for(&self, zone: &str) -> Option<&str> {
        self.entries
            .values()
            .find(|entry| entry.zone == zone && entry.terrain_generated)
            .map(|entry| entry.boundary_terrain.as_str())
    }
}

impl Subsystem for PocketDimensions {
    fn wave() -> u16 {
        gates::ITEMS_POCKET_DIMENSION
    }

    fn validate(&self, world: &World<'_>, _initial: &World<'_>) -> Result<()> {
        ensure!(!self.entries.is_empty(), "empty pocket dimension state");
        for (&item, entry) in &self.entries {
            ensure!(
                item == entry.item && (1..=world.items.last_id).contains(&item),
                "pocket dimension of unknown item"
            );
            ensure!(
                entry.zone.starts_with(POCKET_PREFIX),
                "invalid pocket zone id"
            );
            ensure!(
                !entry.boundary_terrain.is_empty()
                    && entry.pocket_name.len() <= 128
                    && !entry.pocket_name.chars().any(char::is_control),
                "invalid pocket metadata"
            );
            ensure!(
                entry.return_zone.is_empty()
                    || entry.return_zone == world.active_zone()
                    || world.zones.parked.contains_key(&entry.return_zone),
                "unknown pocket return zone"
            );
            ensure!(
                !entry.terrain_generated
                    || entry.zone == world.active_zone()
                    || world.zones.parked.contains_key(&entry.zone),
                "missing generated pocket zone"
            );
            if entry.terrain_generated {
                let map = world.zone_map(&entry.zone).context("missing pocket map")?;
                ensure!(
                    map.at(entry.entry_point).is_some(),
                    "pocket entry out of bounds"
                );
            }
        }
        Ok(())
    }
}

/// Parse the deterministic seed encoded in a pocket zone id (`pocket/{item}_{seed}`).
pub fn pocket_zone_seed(zone: &str) -> Option<u64> {
    let rest = zone.strip_prefix(POCKET_PREFIX)?;
    let (item, sec) = rest.split_once('_')?;
    let item: u64 = item.parse().ok()?;
    let sec: u64 = sec.parse().ok()?;
    Some(item.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ sec)
}

/// Build the bounded 24x24 pocket cave map used by `pocket_dimension_key`
/// (`entry_mapgen: "Cave"`). Uses `boundary_terrain` (`t_pd_border` fallback
/// to `t_rock`) on the perimeter so movement stays inside the pocket.
pub fn build_pocket_map<'a>(
    data: &'a Catalog,
    boundary_terrain: &str,
    seed: u64,
) -> Result<World<'a>> {
    let border = data
        .terrain(boundary_terrain)
        .or_else(|| data.terrain("t_pd_border"))
        .or_else(|| data.terrain("t_rock"))
        .context("missing pocket boundary terrain")?;
    let wall = data.terrain("t_rock").unwrap_or(border);
    let floor = data
        .terrain("t_rock_floor")
        .or_else(|| data.terrain("t_dirt"))
        .context("missing pocket floor terrain")?;
    let mut rng = Random(seed ^ 0x504f_434b_4554_4449);
    let size = usize::from(POCKET_SIZE);
    let mut cells = Vec::with_capacity(size * size);
    let center = POCKET_SIZE / 2;
    for y in 0..POCKET_SIZE {
        for x in 0..POCKET_SIZE {
            let on_edge = x == 0 || y == 0 || x == POCKET_SIZE - 1 || y == POCKET_SIZE - 1;
            let clear = x.abs_diff(center) <= 2 && y.abs_diff(center) <= 2;
            let terrain = if on_edge {
                border
            } else if !clear && rng.below(10) == 0 {
                wall
            } else {
                floor
            };
            cells.push(Cell {
                terrain,
                furniture: None,
            });
        }
    }
    let map = Map::from_cells(data, POCKET_SIZE, POCKET_SIZE, cells);
    let spawn = Point {
        x: center,
        y: center,
    };
    World::new(map, spawn)
}

fn find_safe_spot(world: &World<'_>, target: Point) -> Option<Point> {
    find_open_in_parked(world.map(), world.monsters(), target)
}

fn find_open_in_parked(
    map: &Map<'_>,
    monsters: &[crate::world::Zombie],
    target: Point,
) -> Option<Point> {
    let open =
        |p: Point| map.standing_cost(p).is_some() && !monsters.iter().any(|m| m.position == p);
    if open(target) {
        return Some(target);
    }
    for radius in 1i32..=10 {
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if dx.abs().max(dy.abs()) != radius {
                    continue;
                }
                let (Ok(x), Ok(y)) = (
                    u16::try_from(i32::from(target.x) + dx),
                    u16::try_from(i32::from(target.y) + dy),
                ) else {
                    continue;
                };
                let cand = Point { x, y };
                if open(cand) {
                    return Some(cand);
                }
            }
        }
    }
    None
}

impl World<'_> {
    /// Whether Wave 19 pocket dimension keys (`gates::ITEMS_POCKET_DIMENSION`)
    /// are enabled in this world.
    pub fn pocket_dimension_enabled(&self) -> bool {
        self.in_wave(gates::ITEMS_POCKET_DIMENSION)
    }

    /// Return the initialized pocket metadata for item `item`, if any.
    pub fn pocket_dimension_entry(&self, item: u64) -> Option<&PocketEntry> {
        self.features.pocket_dims.as_deref()?.entries.get(&item)
    }

    /// Saved perimeter terrain id for a generated pocket dimension zone.
    pub(crate) fn pocket_boundary(&self, zone: &str) -> Option<&str> {
        self.features.pocket_dims.as_deref()?.boundary_for(zone)
    }

    /// Check whether a temporary pocket has collapsed due to `lifetime_hours`
    /// (`src/iuse_actor.cpp:7579-7586`).
    pub fn pocket_dimension_collapsed(&self, item: u64) -> bool {
        let Some(entry) = self.pocket_dimension_entry(item) else {
            return false;
        };
        let (Some(life), Some(exited)) = (entry.lifetime_seconds, entry.last_exit_seconds) else {
            return false;
        };
        let now = self.elapsed_moves / u64::from(MOVES_PER_TURN);
        exited.saturating_add(life) < now
    }

    /// Activate a carried item with `use_action` `"pocket_dimension"`
    /// (`src/iuse_actor.cpp:7533-7898`).
    pub fn use_pocket_dimension(&mut self, item: u64) -> Result<PocketOutcome> {
        ensure!(
            self.pocket_dimension_enabled(),
            "pocket dimensions disabled"
        );
        ensure!(self.hp > 0, "dead");
        let inst = self.instance(item).context("no such item")?;
        ensure!(inst.position.is_none(), "item is not carried");
        let spec = self
            .uses_of(inst.kind)
            .and_then(|uses| {
                uses.values().find_map(|action| match &action.rule {
                    UseRule::PocketDimension(spec) => Some(spec.as_ref().clone()),
                    _ => None,
                })
            })
            .context("item is not a pocket dimension key")?;
        if spec.need_charges > 0 {
            let have = self.power(item).map_or(0, |(_, level)| level);
            ensure!(
                have >= spec.need_charges,
                "not enough charges for pocket dimension"
            );
        }
        ensure!(
            !self.pocket_dimension_collapsed(item),
            "the pocket dimension has collapsed"
        );
        let now = self.elapsed_moves / u64::from(MOVES_PER_TURN);
        let cur_zone = self.active_zone().to_owned();
        let cur_pos = self.player();
        let entry = if let Some(existing) = self.pocket_dimension_entry(item) {
            existing.clone()
        } else {
            let zone = format!("{POCKET_PREFIX}{item}_{now}");
            let boundary = spec
                .boundary_terrain
                .unwrap_or_else(|| "t_pd_border".to_owned());
            let name = if spec.pocket_name.is_empty() {
                "Pocket Dimension".to_owned()
            } else {
                spec.pocket_name
            };
            PocketEntry {
                item,
                zone,
                pocket_name: name,
                entry_mapgen: spec.entry_mapgen,
                boundary_terrain: boundary,
                return_zone: cur_zone.clone(),
                return_point: cur_pos,
                entry_point: Point {
                    x: POCKET_SIZE / 2,
                    y: POCKET_SIZE / 2,
                },
                lifetime_seconds: spec.lifetime_hours.map(|h| (h.max(0.0) * 3600.0) as u64),
                last_exit_seconds: None,
                terrain_generated: false,
            }
        };

        let mut next = self.clone();
        let outcome = if cur_zone == entry.zone {
            ensure!(
                !entry.return_zone.is_empty(),
                "pocket has no return destination"
            );
            let arrival = if let Some(parked) = next.zones.parked.get(&entry.return_zone) {
                if parked.map.standing_cost(entry.return_point).is_some()
                    && !parked
                        .monsters
                        .iter()
                        .any(|m| m.position == entry.return_point)
                {
                    entry.return_point
                } else {
                    find_open_in_parked(&parked.map, &parked.monsters, entry.return_point)
                        .unwrap_or(entry.return_point)
                }
            } else {
                entry.return_point
            };
            let ret_zone = entry.return_zone.clone();
            next.place_in_zone(&ret_zone, None, arrival)?;
            let mut updated = entry;
            updated.return_zone.clear();
            if updated.lifetime_seconds.is_some() {
                updated.last_exit_seconds = Some(now);
            }
            next.features
                .pocket_dims
                .get_or_insert_with(Default::default)
                .entries
                .insert(item, updated);
            PocketOutcome::Exited { zone: ret_zone }
        } else if entry.return_zone.is_empty() || cur_zone == entry.return_zone {
            let mut updated = entry;
            updated.return_zone = cur_zone;
            updated.return_point = cur_pos;
            updated.last_exit_seconds = None;
            if !updated.terrain_generated {
                let seed = pocket_zone_seed(&updated.zone).unwrap_or(item);
                let fresh = build_pocket_map(next.map.catalog(), &updated.boundary_terrain, seed)?;
                let safe =
                    find_safe_spot(&fresh, updated.entry_point).unwrap_or(updated.entry_point);
                updated.entry_point = safe;
                updated.terrain_generated = true;
                next.place_in_zone(&updated.zone, Some(fresh), safe)?;
            } else {
                let arrival = updated.entry_point;
                next.place_in_zone(&updated.zone, None, arrival)?;
            }
            let out = PocketOutcome::Entered {
                zone: updated.zone.clone(),
                name: updated.pocket_name.clone(),
            };
            next.features
                .pocket_dims
                .get_or_insert_with(Default::default)
                .entries
                .insert(item, updated);
            out
        } else {
            return Ok(PocketOutcome::WrongOrigin);
        };

        if spec.need_charges > 0 {
            let (holder, _) = next.power(item).context("missing pocket key power")?;
            ensure!(
                next.drain(holder, spec.need_charges),
                "failed to spend pocket key charges"
            );
        }
        *self = next;
        Ok(outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data_root, MapSpec, Survivor, Wave};
    use serde_json::json;
    use std::sync::OnceLock;

    fn shared_catalog() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| Catalog::load(&data_root().join("json")).unwrap())
    }

    fn test_world(wave: Wave) -> World<'static> {
        let data = shared_catalog();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec![".".repeat(12); 12],
            "fill_ter": "t_dirt"
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 5, y: 5 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w
    }

    /// Checks Wave 19 `ITEMS_POCKET_DIMENSION`: entering generates a bounded
    /// 24x24 pocket cave zone, exiting returns to the origin, third-zone reuse
    /// returns `WrongOrigin`, snapshots round-trip, and `0.225.0` disables it.
    #[test]
    fn pocket_dimension_key_enters_exits_round_trips_and_respects_wave() {
        let data = shared_catalog();
        let mut w = test_world(Wave::CURRENT);
        let key_kind = data.item_kind("pocket_dimension_key").unwrap();
        let key = w.give_starting_item(key_kind).unwrap();
        let origin_zone = w.active_zone().to_owned();
        let origin_pos = w.player();

        let entered = w.use_pocket_dimension(key).unwrap();
        let pocket_zone = match entered {
            PocketOutcome::Entered { zone, name } => {
                assert_eq!(name, "Pocket Cave");
                zone
            }
            other => panic!("unexpected outcome: {other:?}"),
        };
        assert_eq!(w.active_zone(), pocket_zone);
        assert_eq!(w.map().width(), POCKET_SIZE);
        assert_eq!(w.map().height(), POCKET_SIZE);

        // Snapshot round-trips while inside the pocket dimension.
        let snap = w.snapshot().unwrap();
        let mut restored = test_world(Wave::CURRENT);
        restored
            .restore_snapshot(&snap, |id| {
                let seed = pocket_zone_seed(id).unwrap();
                Ok(build_pocket_map(data, "t_pd_border", seed).unwrap())
            })
            .unwrap();
        assert_eq!(restored.active_zone(), pocket_zone);

        // Exit returns to the original zone and tile.
        let exited = restored.use_pocket_dimension(key).unwrap();
        assert_eq!(
            exited,
            PocketOutcome::Exited {
                zone: origin_zone.clone()
            }
        );
        assert_eq!(restored.active_zone(), origin_zone);
        assert_eq!(restored.player(), origin_pos);

        // Re-enter after exit works cleanly (return_zone was cleared on exit).
        let reentered = restored.use_pocket_dimension(key).unwrap();
        assert!(matches!(reentered, PocketOutcome::Entered { zone, .. } if zone == pocket_zone));
        assert_eq!(restored.active_zone(), pocket_zone);

        // Tampered third-zone origin returns WrongOrigin without moving.
        let mut third = test_world(Wave::CURRENT);
        let third_key = third.give_starting_item(key_kind).unwrap();
        let _ = third.use_pocket_dimension(third_key).unwrap();
        let third_zone = third.active_zone().to_owned();
        let _ = third.use_pocket_dimension(third_key).unwrap();
        let mut other = third.clone();
        other
            .features
            .pocket_dims
            .as_mut()
            .unwrap()
            .entries
            .get_mut(&third_key)
            .unwrap()
            .return_zone = third_zone;
        assert_eq!(
            other.use_pocket_dimension(third_key).unwrap(),
            PocketOutcome::WrongOrigin
        );

        // Temporary pocket collapses after lifetime_hours elapses since exit.
        let mut temp = restored.clone();
        let _ = temp.use_pocket_dimension(key).unwrap();
        let entry = temp
            .features
            .pocket_dims
            .as_mut()
            .unwrap()
            .entries
            .get_mut(&key)
            .unwrap();
        entry.lifetime_seconds = Some(10);
        entry.last_exit_seconds = Some(0);
        temp.elapsed_moves = 20 * u64::from(MOVES_PER_TURN);
        assert!(temp.pocket_dimension_collapsed(key));
        assert!(temp.use_pocket_dimension(key).is_err());

        // Pre-Wave-19 release 0.225.0 keeps pocket dimensions disabled.
        let mut old = test_world(Wave::of_release("0.225.0").unwrap());
        let ok = old.give_starting_item(key_kind).unwrap();
        assert!(!old.pocket_dimension_enabled());
        assert!(old.use_pocket_dimension(ok).is_err());
    }

    /// Checks `#216`: `WorldSnapshot::pocket_boundary` preserves a modded
    /// pocket dimension's custom `boundary_terrain` instead of forcing `t_pd_border`.
    #[test]
    fn custom_boundary_terrain_round_trips_through_snapshot() {
        let records = json!([
            {"type":"terrain","id":"t_dirt","name":"dirt","symbol":".","move_cost":2},
            {"type":"terrain","id":"t_rock","name":"rock","symbol":"#","move_cost":0},
            {"type":"terrain","id":"t_rock_floor","name":"rock floor","symbol":".","move_cost":2},
            {"type":"terrain","id":"t_pd_border","name":"border","symbol":"%","move_cost":0},
            {"type":"terrain","id":"t_mod_border","name":"mod border","symbol":"X","move_cost":0},
            {"type":"TOOL","id":"custom_key","name":{"str":"custom key"},"symbol":",",
             "volume":"50 ml","weight":"10 g",
             "use_action":[{"type":"pocket_dimension","pocket_name":"Mod Vault",
                 "entry_mapgen":"Cave","boundary_terrain":"t_mod_border"}]}
        ]);
        let data = Catalog::from_json(&records.to_string()).unwrap();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec![".".repeat(12); 12],
            "fill_ter": "t_dirt"
        }))
        .unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 5, y: 5 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        w.enable_injuries().unwrap();
        let key = w
            .give_starting_item(data.item_kind("custom_key").unwrap())
            .unwrap();
        let PocketOutcome::Entered { zone, .. } = w.use_pocket_dimension(key).unwrap() else {
            panic!("expected Entered");
        };
        assert_eq!(
            w.map().at(Point { x: 0, y: 0 }).unwrap().terrain.id,
            "t_mod_border"
        );

        let snap = w.snapshot().unwrap();
        assert_eq!(snap.pocket_boundary(&zone), Some("t_mod_border"));
        let mut restored = World::new(spec.build(&data).unwrap(), Point { x: 5, y: 5 }).unwrap();
        restored.enable_wave(Wave::CURRENT).unwrap();
        restored.set_survivor(Survivor::new(&data)).unwrap();
        restored.enable_injuries().unwrap();
        restored
            .restore_snapshot(&snap, |id| {
                let seed = pocket_zone_seed(id).unwrap();
                let boundary = snap.pocket_boundary(id).unwrap_or("t_pd_border");
                Ok(build_pocket_map(&data, boundary, seed).unwrap())
            })
            .unwrap();
        assert_eq!(
            restored.map().at(Point { x: 0, y: 0 }).unwrap().terrain.id,
            "t_mod_border"
        );
    }

    /// Checks `#497` and pocket-dim zone validators: entering a pocket dimension
    /// inside a native BN scenario world with community NPCs and vehicle fleet
    /// enabled round-trips through `World::restore_snapshot` both while active
    /// inside the pocket and after exiting with the pocket parked, passes
    /// `validate_native_floors`, `validate_resident_zones`,
    /// `validate_vehicle_zones`, and `validate_site_zones`, and still rejects
    /// unknown extra zones.
    #[test]
    fn native_bn_world_reloads_active_and_parked_pocket_dimension() {
        let (data, maps) = crate::catalog::checkout::checkout();
        let characters = data.character_catalog().unwrap();
        let community = data.community_catalog().unwrap();
        let vehicles = data.vehicle_catalog().unwrap();
        let build = || {
            let start = crate::overmap::ScenarioStart {
                seed: 42,
                location: characters.start_location("sloc_shelter").unwrap(),
                bordered: false,
                map_extra: None,
                survivor: Survivor::new(data),
                wave: Wave::CURRENT,
            };
            let (mut w, _) = World::new_scenario(data, maps, start).unwrap();
            w.clear_starting_monsters(w.player()).unwrap();
            w.enable_community(community).unwrap();
            w.enable_vehicles(vehicles, crate::Calendar::default())
                .unwrap();
            let start_zone = w.active_zone().to_owned();
            w.register_bare_community(&start_zone);
            w.register_bare_vehicles(&start_zone);
            w
        };

        let mut w = build();
        let origin_zone = w.active_zone().to_owned();
        let origin_pos = w.player();
        let key = w
            .give_starting_item(data.item_kind("pocket_dimension_key").unwrap())
            .unwrap();
        let PocketOutcome::Entered { zone, .. } = w.use_pocket_dimension(key).unwrap() else {
            panic!("expected Entered");
        };
        assert_eq!(w.active_zone(), zone);
        w.validate_native_floors().unwrap();
        w.validate_resident_zones().unwrap();
        w.validate_vehicle_zones().unwrap();
        w.validate_site_zones(None).unwrap();

        // Reload while inside the pocket dimension.
        let inside_snap = w.snapshot().unwrap();
        let mut inside = build();
        inside
            .restore_snapshot(&inside_snap, |_| {
                panic!("native pocket rebuild must not call fallback closure")
            })
            .unwrap();
        assert_eq!(inside.active_zone(), zone);
        assert_eq!(
            inside.map().at(Point { x: 0, y: 0 }).unwrap().terrain.id,
            "t_pd_border"
        );
        inside.validate_native_floors().unwrap();
        inside.validate_resident_zones().unwrap();
        inside.validate_vehicle_zones().unwrap();
        inside.validate_site_zones(None).unwrap();

        // Exit back to bn/start and reload with the pocket parked.
        assert_eq!(
            inside.use_pocket_dimension(key).unwrap(),
            PocketOutcome::Exited {
                zone: origin_zone.clone()
            }
        );
        assert_eq!(inside.active_zone(), origin_zone);
        assert_eq!(inside.player(), origin_pos);
        inside.validate_native_floors().unwrap();
        inside.validate_resident_zones().unwrap();
        inside.validate_vehicle_zones().unwrap();
        inside.validate_site_zones(None).unwrap();
        let parked_snap = inside.snapshot().unwrap();
        let mut parked = build();
        parked
            .restore_snapshot(&parked_snap, |_| {
                panic!("parked native pocket rebuild must not call fallback closure")
            })
            .unwrap();
        assert_eq!(parked.active_zone(), origin_zone);
        assert_eq!(parked.player(), origin_pos);
        parked.validate_native_floors().unwrap();
        parked.validate_resident_zones().unwrap();
        parked.validate_vehicle_zones().unwrap();
        parked.validate_site_zones(None).unwrap();
        let reentered = parked.use_pocket_dimension(key).unwrap();
        assert!(matches!(reentered, PocketOutcome::Entered { zone: z, .. } if z == zone));

        // Forged non-pocket zone name must still be rejected.
        let mut forged_json = serde_json::to_value(&inside_snap).unwrap();
        let zones = forged_json["zones"].as_array_mut().unwrap();
        let mut extra = zones[0].clone();
        extra["id"] = serde_json::json!("bn/forged");
        zones.push(extra);
        let forged: crate::WorldSnapshot = serde_json::from_value(forged_json).unwrap();
        assert!(build()
            .restore_snapshot(&forged, |_| unreachable!())
            .is_err());
    }
}
