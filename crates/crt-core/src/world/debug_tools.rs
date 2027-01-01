//! Hidden deterministic sandbox/mapgen debug subsystem (`gates::DEBUG_DREAM_MENU`).
//! Unlocked exclusively when a player shouts [`DEBUG_UNLOCK_PHRASE`] via `C -> b`
//! in a world whose wave reaches [`gates::DEBUG_DREAM_MENU`].

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{features::subsystem::Subsystem, gates, Monster, World, MOVES_PER_TURN, PLAYER_MAX_HP};
use crate::{Direction, MapLibrary, MonsterAttitude, Point};

/// Secret shout sentence that unlocks the hidden debug menu.
pub const DEBUG_UNLOCK_PHRASE: &str = "dreamjourneymazitenshi!!!";

/// Sentinel Z-level stored in `revealed_overmaps` meaning every Z in `-10..=10`.
pub(in crate::world) const ALL_Z_LEVELS: i32 = i32::MIN;
/// Half-width in overmap terrain tiles covered by Reveal Overmap (180×180 grid).
pub const DEBUG_REVEAL_RADIUS: i32 = 90;
/// Maximum absolute OMT coordinate accepted by debug overmap operations.
/// Keeps `coord * 24` and `coord ± DEBUG_REVEAL_RADIUS` well within `i32`.
pub(in crate::world) const MAX_DEBUG_OMT_COORD: i32 = 10_000_000;
/// Starting monster spawn slot dedicated to debug-spawned creatures.
/// Sits well above every `SlotRange` entry (last is `Bodies = 1 << 31`) and
/// fits inside 32-bit `usize`.
const DEBUG_SLOT_BASE: usize = 0xE000_0000;
const DEBUG_SKILL_MAX: u8 = 10;
pub(in crate::world) const MAX_REVEALED_OVERMAPS: usize = 64;
const MAX_DEBUG_MONSTERS: usize = 256;
const MAX_CLEARED_MONSTERS: usize = 4096;
const MAX_DEBUG_VEHICLES: usize = 256;

/// One creature placed via the debug menu, retained so snapshots rebuild its
/// exact slot, species, loot seed, and allegiance without touching kill counts.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct DebugMonster {
    pub(super) zone: String,
    pub(super) slot: usize,
    pub(super) id: String,
    pub(super) at: Point,
    pub(super) seed: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) friendly: bool,
}

/// Persisted debug mode state inside `World::features`. Remains `None` (omitted
/// from saves) until [`World::unlock_debug_menu`] runs.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct DebugMode {
    pub(super) unlocked: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) clairvoyance: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) god_mode: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) recipes_unlocked: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) skills_boosted: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) healed: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) time_jumped: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) weather_override: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(super) revealed_overmaps: BTreeSet<[i32; 3]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) spawned_monsters: Vec<DebugMonster>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(super) cleared_monsters: BTreeSet<(String, usize)>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(super) spawned_vehicles: BTreeSet<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    next_slot: Option<usize>,
}

impl DebugMode {
    fn alloc_slot(&mut self) -> Result<usize> {
        let slot = self.next_slot.unwrap_or(DEBUG_SLOT_BASE);
        let next = slot.checked_add(1).context("debug monster slot overflow")?;
        self.next_slot = Some(next);
        Ok(slot)
    }

    pub(super) fn covers_overmap(&self, at: [i32; 3]) -> bool {
        self.revealed_overmaps.iter().any(|&[cx, cy, z]| {
            (z == ALL_Z_LEVELS || z == at[2])
                && at[0].abs_diff(cx) <= DEBUG_REVEAL_RADIUS as u32
                && at[1].abs_diff(cy) <= DEBUG_REVEAL_RADIUS as u32
        })
    }
}

impl Subsystem for DebugMode {
    fn wave() -> u16 {
        gates::DEBUG_DREAM_MENU
    }

    fn validate(&self, world: &World<'_>, _initial: &World<'_>) -> Result<()> {
        ensure!(self.unlocked, "debug mode record must be unlocked");
        ensure!(
            self.revealed_overmaps.len() <= MAX_REVEALED_OVERMAPS
                && self.revealed_overmaps.iter().all(|&[cx, cy, z]| {
                    cx.unsigned_abs() <= MAX_DEBUG_OMT_COORD as u32
                        && cy.unsigned_abs() <= MAX_DEBUG_OMT_COORD as u32
                        && (z == ALL_Z_LEVELS || (-10..=10).contains(&z))
                }),
            "invalid revealed overmap entry"
        );
        if let Some(weather) = &self.weather_override {
            ensure!(
                world.map.catalog().has_weather(weather),
                "unknown debug weather override"
            );
        }
        let mut seen_slots = BTreeSet::new();
        ensure!(
            self.spawned_monsters.len() <= MAX_DEBUG_MONSTERS
                && self.spawned_monsters.iter().all(|m| {
                    m.slot >= DEBUG_SLOT_BASE
                        && seen_slots.insert((m.zone.as_str(), m.slot))
                        && world.map.catalog().monster_definition(&m.id).is_some()
                }),
            "invalid debug spawned monster"
        );
        ensure!(
            self.cleared_monsters.len() <= MAX_CLEARED_MONSTERS,
            "too many cleared debug monsters"
        );
        ensure!(
            self.spawned_vehicles.len() <= MAX_DEBUG_VEHICLES,
            "too many spawned debug vehicles"
        );
        ensure!(
            self.next_slot.map_or(true, |n| n >= DEBUG_SLOT_BASE),
            "invalid debug spawn slot cursor"
        );
        Ok(())
    }
}

/// Summary row produced when scanning generated overmaps for sites/specials.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DebugSite {
    pub raw_id: String,
    pub base_id: String,
    pub at: [i32; 3],
    pub distance: u32,
}

/// Diagnostic snapshot of the survivor's active zone and mapgen metadata.
#[derive(Clone, Debug, PartialEq)]
pub struct DebugMapgenInfo {
    pub zone_id: String,
    pub omt_id: String,
    pub rotation_turns: u16,
    pub omt_coords: [i32; 3],
    pub mapgen_source: String,
    pub seed: Option<u64>,
    pub wave: Option<String>,
    pub vehicle_prototypes: Vec<(String, usize)>,
    pub monster_count: usize,
    pub hostile_count: usize,
    pub friendly_count: usize,
    pub item_count: usize,
    pub light: u8,
    pub temperature_c: Option<f32>,
    pub radiation: u32,
    pub weather_id: Option<String>,
}

/// Strip a trailing cardinal rotation suffix (`_north`/`_east`/`_south`/`_west`)
/// from an overmap terrain id, matching `bn_save::nearby::generate::turned`.
fn strip_rotation(id: &str) -> (&str, u16) {
    if id.starts_with("road_") {
        return (id, 0);
    }
    ["_north", "_east", "_south", "_west"]
        .iter()
        .zip(0u16..)
        .find_map(|(suffix, turns)| Some((id.strip_suffix(suffix)?, turns)))
        .unwrap_or((id, 0))
}

fn debug_site_base_id<'a>(catalog: &crate::Catalog, raw_id: &'a str) -> &'a str {
    if raw_id.starts_with("road_") || raw_id.starts_with("hiway_") {
        return raw_id;
    }
    if let Some(stripped) = crate::overmap::strip_omt_shape_suffix(raw_id) {
        if catalog
            .display_name_entry(crate::Named::OvermapTerrain, stripped)
            .is_some()
        {
            return stripped;
        }
    }
    strip_rotation(raw_id).0
}

fn is_filler_omt(base: &str) -> bool {
    matches!(
        base,
        "field"
            | "forest"
            | "forest_thick"
            | "forest_water"
            | "open_air"
            | "empty_rock"
            | "rock_border"
            | "river"
            | "lake_surface"
            | "lake_shore"
            | "lake_bed"
            | "lake_underwater_shore"
    ) || base.starts_with("road_")
        || base.starts_with("hiway_")
        || base.starts_with("forest_trail")
}

/// Deterministic PRNG seed derived purely from simulation state (never OS RNG).
fn debug_seed(elapsed_moves: u64, counter: u64, salt: u64) -> u64 {
    let mut x = elapsed_moves
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(counter.wrapping_mul(0xBF58_476D_1CE4_E5B9))
        ^ salt;
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

impl<'a> World<'a> {
    fn debug_state(&self) -> Option<&DebugMode> {
        self.in_wave(gates::DEBUG_DREAM_MENU)
            .then_some(())
            .and(self.features.debug_mode.as_deref())
            .filter(|d| d.unlocked)
    }

    fn debug_state_mut(&mut self) -> Result<&mut DebugMode> {
        ensure!(
            self.in_wave(gates::DEBUG_DREAM_MENU),
            "debug menu requires wave {}",
            gates::DEBUG_DREAM_MENU
        );
        let state = self
            .features
            .debug_mode
            .as_deref_mut()
            .filter(|d| d.unlocked)
            .context("debug menu is locked")?;
        Ok(state)
    }

    fn ensure_debug_unlocked(&self) -> Result<()> {
        ensure!(
            self.in_wave(gates::DEBUG_DREAM_MENU),
            "debug menu requires wave {}",
            gates::DEBUG_DREAM_MENU
        );
        ensure!(self.debug_menu_unlocked(), "debug menu is locked");
        Ok(())
    }

    /// True only when this world runs wave `DEBUG_DREAM_MENU` or newer and the
    /// survivor unlocked the menu by shouting [`DEBUG_UNLOCK_PHRASE`].
    pub fn debug_menu_unlocked(&self) -> bool {
        self.debug_state().is_some()
    }

    /// Unlock the hidden debug menu. Returns `false` on pre-`DEBUG_DREAM_MENU`
    /// waves or if it was already unlocked.
    pub fn unlock_debug_menu(&mut self) -> bool {
        if !self.in_wave(gates::DEBUG_DREAM_MENU) || self.debug_menu_unlocked() {
            return false;
        }
        self.features.debug_mode = Some(Box::new(DebugMode {
            unlocked: true,
            ..Default::default()
        }));
        true
    }

    /// Cover the initial `180×180` overmap search radius around the survivor
    /// without revealing fog of war, so the read-only site browser sees specials.
    pub fn debug_cover_search(&mut self) -> Result<()> {
        self.ensure_debug_unlocked()?;
        if self.has_scenario_map() {
            let [cx, cy] = self.atlas_position();
            ensure!(
                cx.unsigned_abs() <= MAX_DEBUG_OMT_COORD as u32
                    && cy.unsigned_abs() <= MAX_DEBUG_OMT_COORD as u32,
                "coordinates out of range"
            );
            self.cover_overmap([cx, cy, 0], DEBUG_REVEAL_RADIUS)?;
        }
        Ok(())
    }

    pub fn debug_clairvoyance(&self) -> bool {
        self.debug_state().is_some_and(|d| d.clairvoyance)
    }

    pub fn debug_god_mode(&self) -> bool {
        self.debug_state().is_some_and(|d| d.god_mode)
    }

    pub fn debug_recipes_unlocked(&self) -> bool {
        self.debug_state().is_some_and(|d| d.recipes_unlocked)
    }

    pub(in crate::world) fn debug_skills_boosted(&self) -> bool {
        self.debug_state().is_some_and(|d| d.skills_boosted)
    }

    pub(in crate::world) fn debug_healed(&self) -> bool {
        self.debug_state().is_some_and(|d| d.healed)
    }

    pub(in crate::world) fn debug_time_jumped(&self) -> bool {
        self.debug_state().is_some_and(|d| d.time_jumped)
    }

    pub(in crate::world) fn debug_weather_override(&self) -> Option<&str> {
        self.debug_state()?.weather_override.as_deref()
    }

    pub(in crate::world) fn debug_revealed_overmap(&self, at: [i32; 3]) -> bool {
        self.debug_state().is_some_and(|d| d.covers_overmap(at))
    }

    pub(in crate::world) fn debug_spawned_vehicle(&self, id: u32) -> bool {
        self.debug_state()
            .is_some_and(|d| d.spawned_vehicles.contains(&id))
    }

    pub(in crate::world) fn debug_spawned_slot(
        &self,
        zone: &str,
        slot: usize,
    ) -> Option<&DebugMonster> {
        self.debug_state()?
            .spawned_monsters
            .iter()
            .find(|m| m.zone == zone && m.slot == slot)
    }

    pub(in crate::world) fn debug_cleared_slot(&self, zone: &str, slot: usize) -> bool {
        self.debug_state()
            .is_some_and(|d| d.cleared_monsters.contains(&(zone.to_owned(), slot)))
    }

    pub(in crate::world) fn debug_is_friendly_spawn(&self, slot: usize) -> bool {
        self.debug_state().is_some_and(|d| {
            d.spawned_monsters
                .iter()
                .any(|m| m.slot == slot && m.friendly)
        })
    }

    /// Rebuild a debug-spawned creature deterministically during snapshot restore.
    pub(in crate::world) fn restore_debug_monster(
        &self,
        spec: &DebugMonster,
    ) -> Result<Monster<'a>> {
        let data = self.map.catalog();
        let def = data
            .monster_definition(&spec.id)
            .with_context(|| format!("unknown debug monster {}", spec.id))?;
        let mut actor = Monster::spawned(spec.slot, spec.at, def, data, spec.seed)?;
        if spec.friendly {
            actor.timers.friendly_until = Some(u64::MAX);
        }
        Ok(actor)
    }

    /// Reveal the `180×180` overmap radius around the survivor on the current
    /// Z-level, or across all Z-levels `-10..=10` when `all_z` is true.
    pub fn debug_reveal_overmap(&mut self, all_z: bool) -> Result<bool> {
        self.ensure_debug_unlocked()?;
        let [cx, cy] = self.atlas_position();
        ensure!(
            cx.unsigned_abs() <= MAX_DEBUG_OMT_COORD as u32
                && cy.unsigned_abs() <= MAX_DEBUG_OMT_COORD as u32,
            "coordinates out of range"
        );
        let z = if all_z {
            ALL_Z_LEVELS
        } else {
            i32::from(self.elevation())
        };
        {
            let state = self.debug_state().context("debug menu is locked")?;
            ensure!(
                state.revealed_overmaps.len() < MAX_REVEALED_OVERMAPS
                    || state.revealed_overmaps.contains(&[cx, cy, z]),
                "too many revealed overmap areas"
            );
        }
        if self.has_scenario_map() {
            self.cover_overmap([cx, cy, 0], DEBUG_REVEAL_RADIUS)?;
        } else {
            for y in 0..self.map.height() {
                for x in 0..self.map.width() {
                    self.reveal_tile(Point { x, y });
                }
            }
        }
        Ok(self
            .debug_state_mut()?
            .revealed_overmaps
            .insert([cx, cy, z]))
    }

    /// Read-only scan of already-covered overmaps up to `radius` OMTs from the
    /// survivor, returning the nearest representative of each `(base_id, z)`.
    pub fn debug_covered_overmap_sites(&self, radius: i32) -> Vec<DebugSite> {
        if self.debug_state().is_none() || !self.has_scenario_map() {
            return Vec::new();
        }
        let [px, py] = self.atlas_position();
        let radius = radius.clamp(1, DEBUG_REVEAL_RADIUS) as u32;
        let mut best: BTreeMap<(String, i32), DebugSite> = BTreeMap::new();
        let catalog = self.map.catalog();
        for (at, raw_id) in self.scenario_indexed_tiles() {
            let base = debug_site_base_id(catalog, &raw_id);
            if is_filler_omt(base) {
                continue;
            }
            let dx = at[0].abs_diff(px);
            let dy = at[1].abs_diff(py);
            if dx > radius || dy > radius {
                continue;
            }
            let dist = dx.max(dy);
            let key = (base.to_owned(), at[2]);
            let replace = best.get(&key).map_or(true, |prev| {
                dist < prev.distance || (dist == prev.distance && at < prev.at)
            });
            if replace {
                best.insert(
                    key,
                    DebugSite {
                        raw_id: raw_id.clone(),
                        base_id: base.to_owned(),
                        at,
                        distance: dist,
                    },
                );
            }
        }
        let mut sites: Vec<_> = best.into_values().collect();
        sites.sort_by(|a, b| {
            a.distance
                .cmp(&b.distance)
                .then_with(|| a.at[2].cmp(&b.at[2]))
                .then_with(|| a.base_id.cmp(&b.base_id))
                .then_with(|| a.at.cmp(&b.at))
        });
        sites
    }

    /// Cover overmaps up to `radius` and scan sites (for tests and direct calls).
    pub fn debug_scan_overmap_sites(&mut self, radius: i32) -> Result<Vec<DebugSite>> {
        self.ensure_debug_unlocked()?;
        ensure!(self.has_scenario_map(), "not a scenario world");
        let [px, py] = self.atlas_position();
        ensure!(
            px.unsigned_abs() <= MAX_DEBUG_OMT_COORD as u32
                && py.unsigned_abs() <= MAX_DEBUG_OMT_COORD as u32,
            "coordinates out of range"
        );
        let radius = radius.clamp(1, DEBUG_REVEAL_RADIUS);
        self.cover_overmap([px, py, 0], radius)?;
        Ok(self.debug_covered_overmap_sites(radius))
    }

    /// Safely unboard vehicles, dismount animals, and clear movement holds so
    /// debug teleports cannot violate seat/grab/shell invariants on reload.
    pub(super) fn debug_detach_for_teleport(&mut self) {
        self.debug_unboard_for_teleport();
        self.release_mount();
        self.drag = None;
        self.peeked = None;
        self.peeked_edge = None;
        self.reset_aim();
        self.stopped_running = false;
    }

    /// Materialize the `5×5`-aligned native area containing `target` OMT and
    /// teleport the survivor to a safe standing/deck square inside it.
    pub fn debug_teleport_omt(
        &mut self,
        maps: &MapLibrary,
        target: [i32; 3],
        keep_local: Option<Point>,
    ) -> Result<Point> {
        self.ensure_debug_unlocked()?;
        ensure!(
            (-10..=10).contains(&target[2]),
            "Z-level must be between -10 and 10"
        );
        ensure!(
            target[0].unsigned_abs() <= MAX_DEBUG_OMT_COORD as u32
                && target[1].unsigned_abs() <= MAX_DEBUG_OMT_COORD as u32,
            "coordinates out of range"
        );
        let start_origin = self
            .zone_map(self.initial_zone_id())
            .and_then(|m| m.native.as_ref())
            .context("teleport requires a scenario world")?
            .origin;
        let tx = target[0].checked_mul(24).context("target x overflow")?;
        let ty = target[1].checked_mul(24).context("target y overflow")?;
        let ax = tx
            .checked_sub(start_origin[0])
            .context("origin x overflow")?
            .div_euclid(120)
            .checked_mul(120)
            .and_then(|v| v.checked_add(start_origin[0]))
            .context("area x overflow")?;
        let ay = ty
            .checked_sub(start_origin[1])
            .context("origin y overflow")?
            .div_euclid(120)
            .checked_mul(120)
            .and_then(|v| v.checked_add(start_origin[1]))
            .context("area y overflow")?;
        let ox = u16::try_from(tx.checked_sub(ax).context("local x overflow")?)
            .context("local x out of range")?
            .min(119);
        let oy = u16::try_from(ty.checked_sub(ay).context("local y overflow")?)
            .context("local y out of range")?
            .min(119);
        self.cover_overmap(target, 15)?;
        let origin = [ax, ay, target[2]];
        let id = self
            .native_floor_name(origin)
            .context("missing floor name")?;
        if self.zone_map(&id).is_none() {
            self.ensure_debug_zone(maps, &id, origin)?;
        }
        let center = keep_local.unwrap_or(Point {
            x: (ox + 12).min(119),
            y: (oy + 12).min(119),
        });
        let landing = self.pick_debug_landing(&id, ox, oy, center)?;
        self.debug_detach_for_teleport();
        if id == self.active_zone() {
            self.player = landing;
            self.enter_water();
            self.sight_epoch = self.sight_epoch.wrapping_add(1);
            self.refresh_vehicle_sight();
            self.rebuild_senses();
            self.observe();
        } else {
            self.debug_switch_zone(&id, landing)?;
        }
        Ok(landing)
    }

    fn debug_tile_supported(&self, id: &str, p: Point) -> bool {
        let Some(map) = self.zone_map(id) else {
            return false;
        };
        let in_air = map
            .at(p)
            .is_some_and(|c| c.terrain.flags.contains("NO_FLOOR") && map.elevation() != 0);
        if self.vehicle_supports_in_air(id, p) {
            // After `debug_detach_for_teleport` clears `aboard`, reload (`vehicles/save.rs:381-386`)
            // permits a vehicle overlap only on a still, standable foothold.
            return self.vehicle_in_zone(id, p).is_some_and(|v| {
                let ground = self.vehicle(v.base()).unwrap_or(v);
                self.in_wave(gates::VEH_ACCESS_DOORS)
                    && v.speed == 0
                    && !ground.engine_on
                    && self.vehicle_foothold(map, v, p).is_some()
            });
        }
        // Reject ground vehicles to keep saves reloadable (`vehicle overlaps player`, #420).
        !in_air && self.vehicle_in_zone(id, p).is_none() && map.standing_cost(p).is_some()
    }

    fn pick_debug_landing(&self, id: &str, ox: u16, oy: u16, center: Point) -> Result<Point> {
        let map = self.zone_map(id).context("missing target zone")?;
        let actors = if id == self.active_zone() {
            self.zombies.as_slice()
        } else {
            self.zones
                .parked
                .get(id)
                .map_or(&[][..], |z| z.monsters.as_slice())
        };
        let safe = |p: Point| {
            self.debug_tile_supported(id, p)
                && self.npc_in_zone(id, p).is_none()
                && !actors.iter().any(|m| m.position == p)
        };
        if safe(center) {
            return Ok(center);
        }
        let dist = |p: Point| p.x.abs_diff(center.x) + p.y.abs_diff(center.y);
        let omt_hit = (oy..(oy + 24).min(map.height()))
            .flat_map(|y| (ox..(ox + 24).min(map.width())).map(move |x| Point { x, y }))
            .filter(|&p| safe(p))
            .min_by_key(|&p| dist(p));
        if let Some(p) = omt_hit {
            return Ok(p);
        }
        (0..map.height())
            .flat_map(|y| (0..map.width()).map(move |x| Point { x, y }))
            .filter(|&p| safe(p))
            .min_by_key(|&p| dist(p))
            .context("no safe landing tile in target area")
    }

    /// Swap active and parked zones without blocking on grabs, explosives,
    /// active shells, or vehicle-door rules, while keeping zone transition hooks
    /// (food temperature, monster clocks, lifecycle, moods, helm senses, water).
    fn debug_switch_zone(&mut self, id: &str, landing: Point) -> Result<()> {
        use super::zones::Zone;
        let next_arc = self
            .zones
            .parked
            .remove(id)
            .with_context(|| format!("missing zone {id}"))?;
        let mut next =
            std::sync::Arc::try_unwrap(next_arc).unwrap_or_else(|shared| (*shared).clone());
        self.resume_food_temperature(&mut next.ground);
        self.park_offscreen(id);
        next.resume_monster_clocks(self.elapsed_moves, self.layered_floors_enabled());
        let previous = Zone {
            map: std::mem::replace(&mut self.map, next.map),
            player: std::mem::replace(&mut self.player, landing),
            ground: self.items.change_ground(next.ground),
            monsters: std::mem::replace(&mut self.zombies, next.monsters),
            unplaced: std::mem::replace(&mut self.unplaced_monsters, next.unplaced),
            charger: std::mem::replace(&mut self.charger, next.charger),
            paused_at: self.elapsed_moves,
        };
        let old = self
            .zones
            .active
            .replace(id.to_owned())
            .unwrap_or_else(|| self.initial_zone_id().to_owned());
        self.zones
            .parked
            .insert(old.clone(), std::sync::Arc::new(previous));
        self.enter_environment(&old, id, next.paused_at);
        self.enter_traps();
        self.enter_settlement(next.paused_at);
        self.refresh_vehicle_sight();
        self.sync_helm_senses(&old);
        self.change_senses_zone(&old, id);
        let stayed = self.monster_slots();
        self.advance_lifecycle(next.paused_at, true);
        self.settle_moods(next.paused_at, &stayed);
        self.enter_water();
        self.sight_epoch = self.sight_epoch.wrapping_add(1);
        self.observe();
        Ok(())
    }

    /// Move one floor up (`dz = 1`) or down (`dz = -1`) without stairs.
    pub fn debug_step_z(&mut self, maps: &MapLibrary, dz: i8) -> Result<Point> {
        self.ensure_debug_unlocked()?;
        let [px, py] = self.atlas_position();
        let next_z = i32::from(self.elevation()) + i32::from(dz);
        ensure!((-10..=10).contains(&next_z), "Z-level limit reached");
        self.debug_teleport_omt(maps, [px, py, next_z], Some(self.player))
    }

    /// Teleport the survivor to an unoccupied, supported tile `(x, y)` on the
    /// active map, leaving position and mounts intact when refused (`#419`).
    pub fn debug_teleport_local(&mut self, target: Point) -> Result<()> {
        self.ensure_debug_unlocked()?;
        ensure!(self.map.at(target).is_some(), "target outside the map");
        if target == self.player {
            return Ok(());
        }
        let zone = self.active_zone();
        ensure!(
            self.npc_in_zone(zone, target).is_none(),
            "target tile is occupied by an NPC"
        );
        ensure!(
            !self.zombies.iter().any(|m| m.position == target),
            "target tile is occupied by a monster"
        );
        ensure!(
            self.debug_tile_supported(zone, target),
            "target tile has no safe footing"
        );
        self.debug_detach_for_teleport();
        self.player = target;
        self.enter_water();
        self.sight_epoch = self.sight_epoch.wrapping_add(1);
        self.refresh_vehicle_sight();
        self.rebuild_senses();
        self.observe();
        Ok(())
    }

    /// Read-only mapgen diagnostic summary for the survivor's active zone.
    pub fn debug_mapgen_info(&self) -> DebugMapgenInfo {
        let omt_coords = self
            .map
            .absolute_position(self.player)
            .map(|[x, y, z]| [x.div_euclid(24), y.div_euclid(24), z])
            .unwrap_or_else(|| {
                let [x, y] = self.atlas_position();
                [x, y, i32::from(self.elevation())]
            });
        let omt_id = self
            .scenario_terrain(omt_coords)
            .or_else(|| self.drawn_terrain(self.player))
            .unwrap_or("unknown")
            .to_owned();
        let (_, rotation_turns) = strip_rotation(&omt_id);
        let section = self.map.floor_sections.iter().find(|s| {
            let x = self.player.x;
            let y = self.player.y;
            x >= s.origin.x && x < s.origin.x + 24 && y >= s.origin.y && y < s.origin.y + 24
        });
        let mapgen_source = section
            .map(|s| format!("{} ({},{})", s.map, s.origin.x, s.origin.y))
            .unwrap_or_else(|| self.active_zone().to_owned());
        let mut seen_bases: BTreeSet<u32> = BTreeSet::new();
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for v in self.vehicles() {
            if v.zone == self.active_zone() && seen_bases.insert(v.base()) {
                *counts.entry(v.prototype.clone()).or_default() += 1;
            }
        }
        let friendly_count = self
            .zombies
            .iter()
            .filter(|m| m.on_survivors_side())
            .count();
        let monster_count = self.zombies.len();
        let hostile_count = self
            .zombies
            .iter()
            .filter(|m| {
                !m.on_survivors_side() && m.attitude(self.player) == MonsterAttitude::Attack
            })
            .count();
        let item_count = (0..self.map.height())
            .flat_map(|y| (0..self.map.width()).map(move |x| Point { x, y }))
            .map(|p| self.items.ground_batches(p).count())
            .sum();
        let radiation = self.exposure().map_or(0, |e| e.radiation);
        let temperature_c = self.weather().map(|w| w.temperature_c);
        let weather_id = self.weather().map(|w| w.id.clone());
        DebugMapgenInfo {
            zone_id: self.active_zone().to_owned(),
            omt_id,
            rotation_turns,
            omt_coords,
            mapgen_source,
            seed: self.scenario_seed(),
            wave: self.wave.map(|w| format!("{w:?}")),
            vehicle_prototypes: counts.into_iter().collect(),
            monster_count,
            hostile_count,
            friendly_count,
            item_count,
            light: self.light_at(self.player),
            temperature_c,
            radiation: radiation.into(),
            weather_id,
        }
    }

    /// Spawn a vehicle or multi-deck ship with full fuel/battery, upper decks
    /// raised, and water-hull placement allowed on river/lake squares.
    pub fn debug_spawn_vehicle(&mut self, prototype: &str, facing: Direction) -> Result<u32> {
        self.ensure_debug_unlocked()?;
        ensure!(self.vehicles_enabled(), "vehicles are disabled");
        let needed = self.debug_vehicle_slot_count(prototype)?;
        {
            let state = self.debug_state().context("debug menu is locked")?;
            ensure!(
                state.spawned_vehicles.len().saturating_add(needed) <= MAX_DEBUG_VEHICLES,
                "too many spawned debug vehicles (limit {MAX_DEBUG_VEHICLES})"
            );
        }
        let (id, deck_ids) = self.spawn_debug_vehicle(prototype, facing)?;
        let state = self.debug_state_mut()?;
        ensure!(
            state.spawned_vehicles.len().saturating_add(deck_ids.len()) <= MAX_DEBUG_VEHICLES,
            "too many spawned debug vehicles (limit {MAX_DEBUG_VEHICLES})"
        );
        for vid in deck_ids {
            state.spawned_vehicles.insert(vid);
        }
        self.refresh_vehicle_sight();
        self.observe();
        Ok(id)
    }

    /// Spawn one item with default ammo/charges/containers at the survivor's
    /// feet (or nearest open adjacent tile). Uses a pure deterministic seed.
    pub fn debug_wish_item(&mut self, id: &str) -> Result<Point> {
        self.ensure_debug_unlocked()?;
        ensure!(self.map.catalog().has_item(id), "unknown item {id}");
        let seed = debug_seed(self.elapsed_moves, self.last_item_id(), 0x5749_5348);
        let player = self.player;
        let at = std::iter::once(player)
            .chain(
                Direction::ALL
                    .into_iter()
                    .filter_map(|d| player.neighbor(d)),
            )
            .find(|&p| self.spawn_item(p, id, seed).is_ok())
            .with_context(|| format!("no room to spawn {id}"))?;
        Ok(at)
    }

    /// Spawn a monster (hostile or permanently friendly) on the nearest free
    /// square around the survivor without altering world RNG or kill counts.
    pub fn debug_spawn_monster(&mut self, id: &str, friendly: bool) -> Result<Point> {
        self.ensure_debug_unlocked()?;
        let data = self.map.catalog();
        let def = data
            .monster_definition(id)
            .with_context(|| format!("unknown monster {id}"))?;
        let is_free = |p: Point| {
            self.map.at(p).is_some()
                && p != self.player
                && self.npc_at(p).is_none()
                && !self.zombies.iter().any(|m| m.position == p)
        };
        let can_fly = self.in_wave(gates::COMBAT_MONSTER_GAIT) && def.flags.contains("FLIES");
        let can_place = |p: Point| {
            if can_fly {
                self.map.at(p).is_some_and(|c| c.move_cost().is_some())
            } else {
                self.map.standing_cost(p).is_some()
                    && self.map.at(p).is_some_and(|c| def.allows_water_depth(c))
            }
        };
        let mut chosen = None;
        'search: for radius in 1i32..=8 {
            for dy in -radius..=radius {
                for dx in -radius..=radius {
                    if dx.abs().max(dy.abs()) != radius {
                        continue;
                    }
                    let x = i32::from(self.player.x) + dx;
                    let y = i32::from(self.player.y) + dy;
                    if x < 0 || y < 0 {
                        continue;
                    }
                    let p = Point {
                        x: x as u16,
                        y: y as u16,
                    };
                    if !is_free(p) {
                        continue;
                    }
                    if can_place(p) {
                        chosen = Some(p);
                        break 'search;
                    }
                }
            }
        }
        let at = chosen.with_context(|| format!("no valid square near player for {id}"))?;
        let seed = debug_seed(
            self.elapsed_moves,
            self.debug_state()
                .map_or(0, |d| d.spawned_monsters.len() as u64),
            0x4D4F_4E53,
        );
        let zone = self.active_zone().to_owned();
        let slot = {
            let state = self.debug_state_mut()?;
            ensure!(
                state.spawned_monsters.len() < MAX_DEBUG_MONSTERS,
                "too many debug-spawned monsters"
            );
            state.alloc_slot()?
        };
        let mut actor = Monster::spawned(slot, at, def, data, seed)?;
        if friendly {
            actor.timers.friendly_until = Some(u64::MAX);
        }
        let insert_at = self.zombies.partition_point(|m| m.spawn_index < slot);
        self.zombies.insert(insert_at, actor);
        self.debug_state_mut()?.spawned_monsters.push(DebugMonster {
            zone,
            slot,
            id: id.to_owned(),
            at,
            seed,
            friendly,
        });
        Ok(at)
    }

    /// Remove every hostile creature in the active zone while preserving
    /// allies/pets/ridden mounts and keeping snapshot accounting consistent.
    pub fn debug_clear_area_monsters(&mut self) -> Result<usize> {
        self.ensure_debug_unlocked()?;
        let zone = self.active_zone().to_owned();
        let ridden = self.ridden_slot();
        let state = self
            .features
            .debug_mode
            .as_deref_mut()
            .filter(|d| d.unlocked)
            .context("debug menu is locked")?;
        let mut kept = Vec::with_capacity(self.zombies.len());
        let mut removed_slots = Vec::new();
        let mut count = 0usize;
        let mut blocked = 0usize;
        for actor in self.zombies.drain(..) {
            if actor.on_survivors_side()
                || actor.attitude(self.player) != MonsterAttitude::Attack
                || ridden == Some(actor.spawn_index)
            {
                kept.push(actor);
                continue;
            }
            let slot = actor.spawn_index;
            if let Some(pos) = state
                .spawned_monsters
                .iter()
                .position(|m| m.zone == zone && m.slot == slot)
            {
                state.spawned_monsters.remove(pos);
                removed_slots.push(slot);
                count += 1;
            } else {
                let key = (zone.clone(), slot);
                if state.cleared_monsters.contains(&key) {
                    removed_slots.push(slot);
                    count += 1;
                } else if state.cleared_monsters.len() < MAX_CLEARED_MONSTERS {
                    state.cleared_monsters.insert(key);
                    removed_slots.push(slot);
                    count += 1;
                } else {
                    blocked += 1;
                    kept.push(actor);
                }
            }
        }
        self.zombies = kept;
        for slot in removed_slots {
            self.forget_breeding_slot(&zone, slot);
        }
        ensure!(
            count > 0 || blocked == 0,
            "cleared monster record limit reached ({MAX_CLEARED_MONSTERS})"
        );
        Ok(count)
    }

    /// Toggle full-map clairvoyance and night vision.
    pub fn debug_toggle_clairvoyance(&mut self) -> Result<bool> {
        let next = {
            let state = self.debug_state_mut()?;
            state.clairvoyance = !state.clairvoyance;
            state.clairvoyance
        };
        self.sight_epoch = self.sight_epoch.wrapping_add(1);
        self.invalidate_visibility();
        self.observe();
        Ok(next)
    }

    /// Toggle invulnerability (god mode).
    pub fn debug_toggle_god_mode(&mut self) -> Result<bool> {
        let state = self.debug_state_mut()?;
        state.god_mode = !state.god_mode;
        Ok(state.god_mode)
    }

    /// Restore all limbs, stamina, mana, bionic power, and clear pain, bleeding,
    /// infection, radiation, hunger, thirst, fatigue, and sickness.
    pub fn debug_full_heal(&mut self) -> Result<()> {
        self.ensure_debug_unlocked()?;
        if !self.debug_restore_all_limbs() {
            self.hp = PLAYER_MAX_HP;
        }
        let stamina_max = self.stamina_max();
        if let Some(s) = &mut self.survivor {
            s.stamina = stamina_max;
        }
        self.regenerate_mana(u64::MAX);
        self.add_bionic_power_j(u64::MAX);
        if let Some(n) = &mut self.needs {
            n.stored_kcal = n.healthy_kcal;
            n.stomach_kcal = 0;
            n.hunger = 0;
            n.thirst = 0;
            n.fatigue = 0;
            n.sleep_deprivation = 0;
            n.health = 0;
            n.stimulant = 0;
            n.sickness_seconds = 0;
            n.bloated_seconds = 0;
            n.parasites = false;
            n.disease = None;
            n.infestation = None;
            n.death = None;
        }
        if let Some(e) = &mut self.environment {
            e.exposure.radiation = 0;
        }
        self.debug_state_mut()?.healed = true;
        Ok(())
    }

    /// Maximize every selectable skill and unlock all crafting recipes.
    pub fn debug_boost_skills_and_recipes(&mut self) -> Result<usize> {
        self.ensure_debug_unlocked()?;
        let skill_ids: Vec<String> = self
            .map
            .catalog()
            .character_catalog()?
            .skills
            .keys()
            .cloned()
            .collect();
        let count = skill_ids.len();
        if let Some(training) = &mut self.training {
            for id in &skill_ids {
                let prev = training.level(id);
                training.skills.insert(id.clone(), DEBUG_SKILL_MAX);
                training.practice.remove(id);
                training.recovery.remove(id);
                for earned in prev..DEBUG_SKILL_MAX {
                    training.experience = training
                        .experience
                        .saturating_add(100 * (1 + u64::from(earned)).pow(2));
                }
            }
            if let Some(s) = &mut self.survivor {
                s.melee = training.level("melee");
            }
        }
        let state = self.debug_state_mut()?;
        state.skills_boosted = true;
        state.recipes_unlocked = true;
        Ok(count)
    }

    /// Jump the world clock forward by `seconds` without starving or killing
    /// the survivor during mapgen/lighting inspection.
    pub fn debug_advance_seconds(&mut self, seconds: u64) -> Result<()> {
        self.ensure_debug_unlocked()?;
        ensure!(
            self.active_explosives().is_empty(),
            "cannot jump time while an explosive fuse is active"
        );
        let delta = seconds
            .checked_mul(u64::from(MOVES_PER_TURN))
            .context("time jump overflow")?;
        self.elapsed_moves = self
            .elapsed_moves
            .checked_add(delta)
            .context("clock overflow")?;
        self.debug_state_mut()?.time_jumped = true;
        self.settle_timed_events();
        let crops_changed = self.settle_debug_crops();
        self.debug_refresh_weather();
        if crops_changed {
            self.rebuild_senses();
        } else {
            self.sight_epoch = self.sight_epoch.wrapping_add(1);
            self.invalidate_visibility();
        }
        self.observe();
        Ok(())
    }

    /// Jump forward to the next occurrence of `hour:minute` on the world calendar.
    pub fn debug_set_time_of_day(&mut self, hour: u8, minute: u8) -> Result<u64> {
        self.ensure_debug_unlocked()?;
        ensure!(hour < 24 && minute < 60, "invalid time of day");
        let calendar = self
            .senses
            .as_ref()
            .map(|s| s.calendar)
            .or_else(|| self.environment.as_ref().map(|e| e.calendar))
            .context("calendar disabled")?;
        let clock = calendar.at(self.elapsed_moves);
        let now_sec =
            u64::from(clock.hour) * 3600 + u64::from(clock.minute) * 60 + u64::from(clock.second);
        let target_sec = u64::from(hour) * 3600 + u64::from(minute) * 60;
        let delta = if target_sec >= now_sec {
            target_sec - now_sec
        } else {
            86_400 - now_sec + target_sec
        };
        if delta > 0 {
            self.debug_advance_seconds(delta)?;
        }
        Ok(delta)
    }

    /// Override the active weather deterministically until changed or cleared.
    pub fn debug_set_weather(&mut self, weather_id: &str) -> Result<()> {
        self.ensure_debug_unlocked()?;
        ensure!(
            self.map.catalog().has_weather(weather_id),
            "unknown weather {weather_id}"
        );
        self.debug_state_mut()?.weather_override = Some(weather_id.to_owned());
        self.debug_refresh_weather();
        self.sight_epoch = self.sight_epoch.wrapping_add(1);
        self.invalidate_visibility();
        self.observe();
        Ok(())
    }

    fn debug_refresh_weather(&mut self) {
        let override_id = self.debug_weather_override().map(str::to_owned);
        let elapsed = self.elapsed_moves;
        let data = self.map.catalog();
        if let Some(e) = &mut self.environment {
            let next = match override_id.as_deref() {
                Some(id) => data.weather_with_id(e.calendar, e.seed, elapsed, id),
                None => data.weather_at(e.calendar, e.seed, elapsed),
            };
            e.current = Some(next);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{vehicles::VehicleCatalog, Calendar, Catalog, MapSpec, Survivor, Wave};
    use serde_json::json;

    fn test_world_with_vehicle() -> World<'static> {
        let data = crate::catalog::checkout::data();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec!["............"; 12],
            "fill_ter": "t_floor",
        }))
        .expect("map spec");
        let mut w = World::new(spec.build(data).expect("map"), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        let vehicles = VehicleCatalog::from_json(
            &json!([
                {
                    "type": "vehicle_part",
                    "id": "frame",
                    "name": "frame",
                    "item": "rock",
                    "location": "structure",
                    "symbol": "+",
                    "durability": 100,
                    "flags": ["INITIAL_PART"],
                    "requirements": { "install": { "time": "1 m" }, "removal": { "time": "1 m" } }
                },
                {
                    "type": "vehicle_part",
                    "id": "seat",
                    "name": "seat",
                    "item": "rock",
                    "location": "center",
                    "symbol": "#",
                    "durability": 100,
                    "flags": ["SEAT", "BOARDABLE"],
                    "requirements": { "install": { "time": "1 m" }, "removal": { "time": "1 m" } }
                },
                {
                    "type": "vehicle_part",
                    "id": "wall",
                    "name": "wall",
                    "item": "rock",
                    "location": "center",
                    "symbol": "#",
                    "durability": 100,
                    "flags": ["OBSTACLE"],
                    "requirements": { "install": { "time": "1 m" }, "removal": { "time": "1 m" } }
                },
                {
                    "type": "vehicle_part",
                    "id": "wheel",
                    "name": "wheel",
                    "item": "rock",
                    "location": "under",
                    "symbol": "o",
                    "durability": 100,
                    "flags": ["WHEEL", "STEERABLE"],
                    "requirements": { "install": { "time": "1 m" }, "removal": { "time": "1 m" } }
                },
                {
                    "id": "test_decker",
                    "type": "vehicle",
                    "name": "Test Decker",
                    "parts": [
                        { "x": 0, "y": 0, "z": 0, "parts": ["frame", "seat", "wheel"] },
                        { "x": 0, "y": 0, "z": 1, "parts": ["frame", "seat"] }
                    ]
                }
            ])
            .to_string(),
        )
        .expect("vehicle catalog");
        w.enable_vehicles(&vehicles, Calendar::default()).unwrap();
        assert!(w.unlock_debug_menu());
        w
    }

    /// `debug_spawn_vehicle` must check `MAX_DEBUG_VEHICLES` including upper
    /// decks before spawning, leaving `fleet` and `spawned_vehicles` untouched.
    #[test]
    fn spawn_vehicle_rejects_before_exceeding_cap_with_decks() {
        let mut w = test_world_with_vehicle();
        let state = w.features.debug_mode.as_deref_mut().unwrap();
        for id in 1000..(1000 + MAX_DEBUG_VEHICLES as u32 - 1) {
            state.spawned_vehicles.insert(id);
        }
        assert_eq!(w.debug_vehicle_slot_count("test_decker").unwrap(), 2);
        let err = w
            .debug_spawn_vehicle("test_decker", Direction::North)
            .unwrap_err();
        assert!(err.to_string().contains("too many spawned debug vehicles"));
        assert_eq!(w.vehicles().count(), 0);
        assert_eq!(
            w.features
                .debug_mode
                .as_deref()
                .unwrap()
                .spawned_vehicles
                .len(),
            MAX_DEBUG_VEHICLES - 1
        );
    }

    /// `debug_clear_area_monsters` must never drop a non-debug monster without
    /// recording it in `cleared_monsters`, while still clearing debug-spawned
    /// monsters even when the cleared record set is already at cap.
    #[test]
    fn clear_area_monsters_respects_cap_without_desync() {
        let mut w = test_world_with_vehicle();
        let zone = w.active_zone().to_owned();
        let def = w
            .map
            .catalog()
            .monster_definition("mon_zombie")
            .expect("mon_zombie");
        let native = Monster::spawned(1, Point { x: 2, y: 2 }, def, w.map.catalog(), 1).unwrap();
        w.zombies.push(native);
        {
            let state = w.features.debug_mode.as_deref_mut().unwrap();
            for slot in 100..(100 + MAX_CLEARED_MONSTERS) {
                state.cleared_monsters.insert((zone.clone(), slot));
            }
        }
        // Only the native monster is present and cap is full -> refuse cleanly.
        let err = w.debug_clear_area_monsters().unwrap_err();
        assert!(err
            .to_string()
            .contains("cleared monster record limit reached"));
        assert_eq!(w.zombies.len(), 1);
        assert_eq!(w.zombies[0].spawn_index, 1);

        // Adding a debug-spawned hostile lets the debug monster clear while the
        // native monster remains alive instead of disappearing unrecorded.
        w.debug_spawn_monster("mon_zombie", false).unwrap();
        assert_eq!(w.zombies.len(), 2);
        let cleared = w.debug_clear_area_monsters().unwrap();
        assert_eq!(cleared, 1);
        assert_eq!(w.zombies.len(), 1);
        assert_eq!(w.zombies[0].spawn_index, 1);
        assert_eq!(
            w.features
                .debug_mode
                .as_deref()
                .unwrap()
                .cleared_monsters
                .len(),
            MAX_CLEARED_MONSTERS
        );
    }

    /// `debug_reveal_overmap` must check `MAX_REVEALED_OVERMAPS` before
    /// modifying tiles or generating overmaps.
    #[test]
    fn reveal_overmap_rejects_at_cap_before_revealing() {
        let mut w = test_world_with_vehicle();
        {
            let state = w.features.debug_mode.as_deref_mut().unwrap();
            for i in 0..MAX_REVEALED_OVERMAPS as i32 {
                state.revealed_overmaps.insert([i + 100, 0, 0]);
            }
        }
        let err = w.debug_reveal_overmap(false).unwrap_err();
        assert!(err.to_string().contains("too many revealed overmap areas"));
        assert_eq!(
            w.features
                .debug_mode
                .as_deref()
                .unwrap()
                .revealed_overmaps
                .len(),
            MAX_REVEALED_OVERMAPS
        );
    }

    /// Checks: `debug_advance_seconds` settles and removes expired timed events
    /// such as a bank alarm `Wanted` timer so saving immediately after a jump
    /// stays reloadable (`#446`).
    /// Why: `restore_timed_events` rejects `until <= now` for a living survivor.
    /// How: queue a 1800s `Wanted` event, jump +3600s, and verify queue & restore.
    #[test]
    fn debug_time_jump_settles_expired_timed_events() {
        let mut w = test_world_with_vehicle();
        w.enable_lifecycle(42).unwrap();
        w.schedule_event(crate::TimedEventKind::Wanted, 1800)
            .unwrap();
        let stale = w.timed_events.clone();
        assert_eq!(w.timed_events().len(), 1);
        w.debug_advance_seconds(3600).unwrap();
        assert!(w.timed_events().is_empty());
        assert!(w.restore_timed_events(&stale).is_err());
        let settled = w.timed_events.clone();
        w.restore_timed_events(&settled).unwrap();
    }

    /// Checks: `debug_advance_seconds` refuses to advance the clock while an
    /// explosive fuse is active, leaving `elapsed_moves` and `detonate_at` intact
    /// (`#469`).
    /// Why: jumping past `detonate_at` fails reload with `invalid explosive or fuse deadline`.
    /// How: queue a 6s active fuse, attempt +3600s jump, and confirm refusal & state.
    #[test]
    fn debug_time_jump_refuses_active_explosive_fuse() {
        let mut w = test_world_with_vehicle();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.arm_explosive(
            "grenade_act".to_owned(),
            w.player,
            crate::ExplosionStats {
                damage: 100,
                radius: 3,
                fuse: 6,
                fragment_damage: 0,
                fragment_range: 0,
                fragment_type: crate::DamageType::Bullet,
                fragment_armor_percent: 0,
            },
            None,
        );
        let err = w.debug_advance_seconds(3600).unwrap_err();
        assert!(err.to_string().contains("explosive fuse"), "{err}");
        assert_eq!(w.elapsed_moves(), 0);
        assert_eq!(w.active_explosives().len(), 1);
        assert_eq!(w.active_explosives()[0].detonate_at, 600);
    }

    /// Checks: `give_up_life` kills the survivor even while debug god mode is on,
    /// while `die_from_needs` still honors god mode (`#443`).
    /// Why: intentional portal sacrifice must not record `sacrificed: true` on a
    /// living survivor (BN `src/iexamine.cpp:8250-8253`).
    /// How: enable injuries and god mode, call both methods, and inspect HP/limbs.
    #[test]
    fn portal_sacrifice_bypasses_god_mode_while_needs_honor_it() {
        let mut w = test_world_with_vehicle();
        w.enable_injuries().unwrap();
        assert!(w.debug_toggle_god_mode().unwrap());
        w.die_from_needs();
        assert!(w.hp() > 0);
        w.give_up_life();
        assert_eq!(w.hp(), 0);
        assert!(w.injuries().unwrap().parts().all(|(_, part)| part.hp == 0));
    }

    /// Checks: `debug_mapgen_info` counts distinct base vehicles occupying the
    /// active floor, including upper decks (`#437`).
    /// Why: standing on a double-decker bus or ship deck reported `vehicles: none`.
    /// How: spawn `test_decker`, switch into its upper-deck zone, and inspect.
    #[test]
    fn mapgen_info_counts_upper_deck_vehicles() {
        let mut w = test_world_with_vehicle();
        w.debug_spawn_vehicle("test_decker", Direction::North)
            .unwrap();
        let deck_zone = w
            .vehicles()
            .find(|v| v.is_upper_deck())
            .unwrap()
            .zone
            .clone();
        let prev = w.zones.active.replace(deck_zone);
        let info = w.debug_mapgen_info();
        w.zones.active = prev;
        assert_eq!(info.vehicle_prototypes, vec![("test_decker".to_owned(), 1)]);
    }

    /// Checks: incoming hits prevented by debug god mode record `0` dealt HP on
    /// `AttackReport` while preserving hit result, attacker, and body part (`#444`).
    /// Why: `view/messages.rs` skips `-N HP` when dealt damage is `0`.
    /// How: enable injuries, combat, and god mode, resolve a bash hit, and inspect.
    #[test]
    fn god_mode_reports_zero_dealt_hp_on_prevented_hits() {
        let mut w = test_world_with_vehicle();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        assert!(w.debug_toggle_god_mode().unwrap());
        let before = w.injuries().unwrap().part(crate::BodyPart::Torso).hp;
        let report = crate::AttackReport::new(
            crate::Combatant::Monster("mon_zombie".to_owned()),
            crate::Combatant::Player,
            10,
            0,
        );
        w.resolve_incoming(
            report,
            crate::BodyPart::Torso,
            vec![crate::DamageUnit {
                kind: crate::DamageType::Bash,
                amount: 8,
                penetration: 0,
            }],
            false,
            None,
            Default::default(),
        );
        assert_eq!(
            w.injuries().unwrap().part(crate::BodyPart::Torso).hp,
            before
        );
        let recorded = w.combat_report().unwrap().attacks.last().unwrap();
        assert_eq!(recorded.result, crate::HitResult::Hit);
        assert_eq!(recorded.part, Some(crate::BodyPart::Torso));
        assert!(recorded.damage.iter().all(|row| row.dealt == 0));
    }

    /// Extreme `[cx, cy]` values must be rejected by `DebugMode::validate`,
    /// `debug_teleport_omt`, and `cover_overmap` instead of overflowing `i32`.
    #[test]
    fn extreme_omt_coords_rejected_before_overflow() {
        let mut w = test_world_with_vehicle();
        let initial = w.clone();
        w.features
            .debug_mode
            .as_deref_mut()
            .unwrap()
            .revealed_overmaps
            .insert([MAX_DEBUG_OMT_COORD + 1, 0, 0]);
        let err = w
            .features
            .debug_mode
            .as_deref()
            .unwrap()
            .validate(&w, &initial)
            .unwrap_err();
        assert!(err.to_string().contains("invalid revealed overmap entry"));

        let err = w
            .cover_overmap([i32::MAX, 0, 0], DEBUG_REVEAL_RADIUS)
            .unwrap_err();
        assert!(err.to_string().contains("invalid overmap cover request"));

        let (_, maps) = crate::catalog::checkout::checkout();
        let err = w
            .debug_teleport_omt(maps, [i32::MAX, 0, 0], None)
            .unwrap_err();
        assert!(err.to_string().contains("coordinates out of range"));
    }

    /// `debug_switch_zone` must invoke `resume_monster_clocks` (expiring stale
    /// sightings on layered floors) when returning to a previously visited zone.
    #[test]
    fn switch_zone_resumes_monster_clocks_on_return() {
        let mut w = test_world_with_vehicle();
        let data = w.map.catalog();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec!["............"; 12],
            "fill_ter": "t_floor",
        }))
        .expect("map spec");
        let def = data.monster_definition("mon_zombie").expect("mon_zombie");
        let mut parked_mon = Monster::spawned(5, Point { x: 3, y: 3 }, def, data, 7).unwrap();
        parked_mon.last_seen = Some((Point { x: 0, y: 0 }, 10));
        let start_id = w.active_zone().to_owned();
        let next_zone = super::super::zones::Zone {
            map: spec.build(data).unwrap(),
            player: Point { x: 0, y: 0 },
            ground: super::super::items::Ground::empty(),
            monsters: vec![parked_mon],
            unplaced: 0,
            charger: None,
            paused_at: 0,
        };
        w.zones
            .parked
            .insert("other".to_owned(), std::sync::Arc::new(next_zone));
        w.elapsed_moves = 500;
        w.debug_switch_zone("other", Point { x: 1, y: 1 }).unwrap();
        assert_eq!(w.active_zone(), "other");
        assert_ne!(w.active_zone(), start_id);
        assert_eq!(w.zombies.len(), 1);
        let expected = if w.layered_floors_enabled() {
            None
        } else {
            Some((Point { x: 0, y: 0 }, 510))
        };
        assert_eq!(w.zombies[0].last_seen, expected);
    }

    /// Checks: `debug_teleport_local` rejects monster-occupied, non-deck
    /// vehicle-occupied, and `NO_FLOOR` air tiles without changing position
    /// (`#419`), `pick_debug_landing` skips ground vehicles (`#420`) and
    /// refuses all-air zones instead of returning unchecked center (`#421`).
    /// Why: keep every debug teleport saveable and reloadable.
    /// How: test against a small vehicle world and a synthetic Z=1 open-air zone.
    #[test]
    fn debug_teleport_refuses_unsafe_or_overlapping_tiles() {
        let mut w = test_world_with_vehicle();
        let start = w.player;
        w.debug_spawn_monster("mon_zombie", false).unwrap();
        let mon_pos = w.zombies[0].position;
        assert!(w
            .debug_teleport_local(mon_pos)
            .unwrap_err()
            .to_string()
            .contains("monster"));
        assert_eq!(w.player, start);

        // Place a ground vehicle at (1, 1) and confirm pick_debug_landing avoids it.
        w.debug_spawn_vehicle("test_decker", Direction::North)
            .unwrap();
        let veh_tile = w.vehicles().find(|v| !v.is_upper_deck()).unwrap().origin;
        let landed = w
            .pick_debug_landing(w.active_zone(), 0, 0, veh_tile)
            .unwrap();
        assert_ne!(landed, veh_tile);
        assert!(w.vehicle_in_zone(w.active_zone(), landed).is_none());

        // Still, standable upper-deck foothold is supported; moving, running-engine,
        // and non-foothold upper-deck mounts are rejected (#420/#421 reload contract).
        let (deck_id, base_id, deck_zone, deck_tile) = {
            let deck = w.vehicles().find(|v| v.is_upper_deck()).unwrap();
            (deck.id, deck.base(), deck.zone.clone(), deck.origin)
        };
        let deck_spec: MapSpec = serde_json::from_value(json!({
            "rows": vec!["............"; 12],
            "fill_ter": "t_open_air",
        }))
        .unwrap();
        let mut deck_map = deck_spec.build(crate::catalog::checkout::data()).unwrap();
        deck_map.set_elevation(1);
        w.zones.parked.insert(
            deck_zone.clone(),
            std::sync::Arc::new(super::super::zones::Zone {
                map: deck_map,
                player: deck_tile,
                ground: Default::default(),
                monsters: Vec::new(),
                unplaced: 0,
                charger: None,
                paused_at: 0,
            }),
        );
        assert!(w.debug_tile_supported(&deck_zone, deck_tile));
        w.vehicle_mut(deck_id).speed = 10;
        assert!(!w.debug_tile_supported(&deck_zone, deck_tile));
        w.vehicle_mut(deck_id).speed = 0;
        w.vehicle_mut(base_id).engine_on = true;
        assert!(!w.debug_tile_supported(&deck_zone, deck_tile));
        w.vehicle_mut(base_id).engine_on = false;
        for p in &mut w.vehicle_mut(deck_id).parts {
            if p.part == "seat" {
                p.part = "wall".to_owned();
                p.part_id.0 = None;
            }
        }
        assert!(!w.debug_tile_supported(&deck_zone, deck_tile));

        // Self-targeted local teleport returns early without detaching aboard.
        assert!(w.debug_teleport_local(w.player).is_ok());

        // Synthetic Z=1 all-open-air zone has no valid landing -> Err instead of center.
        let air_cat = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_open_air","name":"open air","symbol":" ","move_cost":2,"flags":["TRANSPARENT","NO_FLOOR","NO_MEMORY"]}
            ])
            .to_string(),
        )
        .unwrap();
        let air_spec: MapSpec = serde_json::from_value(json!({
            "rows": ["...", "...", "..."],
            "fill_ter": "t_open_air"
        }))
        .unwrap();
        let mut air_map = air_spec.build(&air_cat).unwrap();
        air_map.native = None;
        let mut air_world = World::new(air_map, Point { x: 1, y: 1 }).unwrap();
        air_world.map.set_elevation(1);
        assert!(!air_world.debug_tile_supported(air_world.active_zone(), Point { x: 1, y: 1 }));
        assert!(air_world
            .pick_debug_landing(air_world.active_zone(), 0, 0, Point { x: 1, y: 1 })
            .unwrap_err()
            .to_string()
            .contains("no safe landing"));
    }

    /// Checks: `debug_mapgen_info` counts neutral creatures separately from
    /// `hostile_count`, and `debug_clear_area_monsters` preserves neutral
    /// creatures while removing hostile ones (`#425`).
    /// Why: keep neutral wildlife intact in generated test areas.
    /// How: spawn a hostile zombie and a passive creature, inspect counts, and clear.
    #[test]
    fn clear_area_monsters_and_inspector_preserve_neutral_wildlife() {
        let cat = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
                {"type":"MONSTER","id":"mon_zombie","name":"zombie","default_faction":"zombie","aggression":100,"morale":100,"hp":80,"speed":100,"symbol":"Z","color":"green","vision_day":40,"vision_night":3,"melee_dice":1,"melee_dice_sides":4,"attack_cost":100,"flags":["SEES"]},
                {"type":"MONSTER","id":"mon_deer","name":"deer","default_faction":"small_animal","aggression":-30,"morale":5,"hp":60,"speed":100,"symbol":"d","color":"brown","vision_day":40,"vision_night":3,"melee_dice":1,"melee_dice_sides":4,"attack_cost":100,"flags":["SEES"]}
            ])
            .to_string(),
        )
        .unwrap();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec!["....."; 5],
            "fill_ter": "t_floor"
        }))
        .unwrap();
        let mut w = World::new(spec.build(&cat).unwrap(), Point { x: 1, y: 1 }).unwrap();
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        w.set_survivor(crate::Survivor::new(&cat)).unwrap();
        assert!(w.unlock_debug_menu());
        let deer_def = cat.monster_definition("mon_deer").expect("mon_deer");
        let neutral = Monster::spawned(2, Point { x: 3, y: 3 }, deer_def, &cat, 9).unwrap();
        assert_ne!(neutral.attitude(w.player), MonsterAttitude::Attack);
        assert!(!neutral.on_survivors_side());
        w.zombies.push(neutral);
        w.debug_spawn_monster("mon_zombie", false).unwrap();

        let info = w.debug_mapgen_info();
        assert_eq!(info.monster_count, 2);
        assert_eq!(info.friendly_count, 0);
        assert_eq!(info.hostile_count, 1);

        let cleared = w.debug_clear_area_monsters().unwrap();
        assert_eq!(cleared, 1);
        assert_eq!(w.zombies.len(), 1);
        assert_eq!(w.zombies[0].spawn_index, 2);
    }

    fn debug_life_world() -> World<'static> {
        let mut w = test_world_with_vehicle();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_lifecycle(42).unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w
    }

    /// Regression (#491): killing a debug-spawned monster (`0xE0000000+` slot)
    /// must reload with the creature dead and 1 kill recorded, clearing a
    /// living debug monster must reload with 0 kills, and unknown/mismatched
    /// dead debug slots or live-marked-dead tampering must still be rejected.
    #[test]
    fn killed_debug_monster_restores_with_kill_and_rejects_tampering() {
        let mut w = debug_life_world();
        w.debug_spawn_monster("mon_creeper_vine", false).unwrap();
        let vine_slot = w.zombies[0].spawn_index;
        assert!(vine_slot >= DEBUG_SLOT_BASE);
        assert!(w.kill_monster(0));
        assert_eq!(w.kills(), 1);
        assert!(w.zombies.is_empty());

        let vine_snap = w.snapshot().unwrap();
        let mut vine_resumed = debug_life_world();
        vine_resumed
            .restore_snapshot(&vine_snap, |_| unreachable!())
            .expect("killed debug vine snapshot must restore");
        assert_eq!(vine_resumed.kills(), 1);
        assert!(vine_resumed.zombies.is_empty());
        assert!(vine_resumed.corpses().next().is_none());

        // Also verify a corpse-leaving debug kill (`mon_zombie`).
        let mut zw = debug_life_world();
        zw.debug_spawn_monster("mon_zombie", false).unwrap();
        let slot = zw.zombies[0].spawn_index;
        assert!(slot >= DEBUG_SLOT_BASE);
        assert!(zw.kill_monster(0));
        assert_eq!(zw.kills(), 1);
        assert!(zw.zombies.is_empty());

        let snap = zw.snapshot().unwrap();
        let mut resumed = debug_life_world();
        resumed
            .restore_snapshot(&snap, |_| unreachable!())
            .expect("killed debug zombie snapshot must restore");
        assert_eq!(resumed.kills(), 1);
        assert!(resumed.zombies.is_empty());
        assert_eq!(
            resumed.corpses().next().map(|c| c.monster.as_str()),
            Some("mon_zombie")
        );

        // Tamper 1: dead slot not recorded in debug_mode.spawned_monsters.
        let mut unknown: serde_json::Value = serde_json::to_value(&snap).unwrap();
        let zone = zw.active_zone().to_owned();
        let dead_entry = unknown["lifecycle"]["zones"][&zone]["changed"][slot.to_string()].clone();
        unknown["lifecycle"]["zones"][&zone]["changed"]
            .as_object_mut()
            .unwrap()
            .insert((DEBUG_SLOT_BASE + 99).to_string(), dead_entry);
        let unknown: crate::WorldSnapshot = serde_json::from_value(unknown).unwrap();
        let err = debug_life_world()
            .restore_snapshot(&unknown, |_| unreachable!())
            .unwrap_err();
        assert!(
            format!("{err:#}").contains("unknown dead monster slot"),
            "{err:#}"
        );

        // Tamper 2: corpse species does not match recorded DebugMonster.id.
        let mut bad_corpse: serde_json::Value = serde_json::to_value(&snap).unwrap();
        bad_corpse["lifecycle"]["zones"][&zone]["changed"][slot.to_string()]["remains"]
            ["monster"] = json!("mon_creeper_vine");
        let bad_corpse: crate::WorldSnapshot = serde_json::from_value(bad_corpse).unwrap();
        let err = debug_life_world()
            .restore_snapshot(&bad_corpse, |_| unreachable!())
            .unwrap_err();
        assert!(format!("{err:#}").contains("invalid corpse"), "{err:#}");

        // Tamper 3: living debug monster marked dead in lifecycle.changed.
        let mut alive = debug_life_world();
        alive.debug_spawn_monster("mon_zombie", false).unwrap();
        let mut bad_live: serde_json::Value =
            serde_json::to_value(alive.snapshot().unwrap()).unwrap();
        bad_live["lifecycle"]["zones"][&zone]["changed"] =
            serde_json::to_value(&snap).unwrap()["lifecycle"]["zones"][&zone]["changed"].clone();
        let bad_live: crate::WorldSnapshot = serde_json::from_value(bad_live).unwrap();
        let err = debug_life_world()
            .restore_snapshot(&bad_live, |_| unreachable!())
            .unwrap_err();
        assert!(
            format!("{err:#}").contains("inconsistent mortality"),
            "{err:#}"
        );

        // Control: clearing a living debug monster leaves 0 kills and reloads.
        assert_eq!(alive.debug_clear_area_monsters().unwrap(), 1);
        let cleared_snap = alive.snapshot().unwrap();
        let mut cleared_resumed = debug_life_world();
        cleared_resumed
            .restore_snapshot(&cleared_snap, |_| unreachable!())
            .expect("cleared debug monster must restore");
        assert_eq!(cleared_resumed.kills(), 0);
        assert!(cleared_resumed.zombies.is_empty());
    }

    /// Regression (#495): waiting a turn after spawning a living `mon_dog`
    /// records a breeding date for the `0xE0000000+` debug slot; snapshots
    /// must restore both newly created and already-affected checkpoints while
    /// still rejecting unrecorded debug slots, `SlotRange::Summons` slots,
    /// and out-of-range dates.
    #[test]
    fn debug_spawned_animal_breeding_round_trips_and_rejects_tampering() {
        let mut w = debug_life_world();
        w.debug_spawn_monster("mon_dog", true).unwrap();
        let slot = w.zombies[0].spawn_index;
        assert!(slot >= DEBUG_SLOT_BASE);
        w.advance_time(MOVES_PER_TURN).unwrap();

        let snap = w.snapshot().unwrap();
        let zone = w.active_zone().to_owned();
        let val: serde_json::Value = serde_json::to_value(&snap).unwrap();
        let due = val["features"]["breeding"]["next"][&zone][slot.to_string()]
            .as_u64()
            .expect("breeding date recorded for debug dog");

        let mut resumed = debug_life_world();
        resumed
            .restore_snapshot(&snap, |_| unreachable!())
            .expect("debug dog breeding snapshot must restore");
        assert_eq!(resumed.zombies.len(), 1);
        assert_eq!(resumed.zombies[0].spawn_index, slot);

        // Tamper 1: unrecorded debug slot in breeding.next.
        let mut bad_debug = val.clone();
        bad_debug["features"]["breeding"]["next"][&zone]
            .as_object_mut()
            .unwrap()
            .insert((DEBUG_SLOT_BASE + 77).to_string(), json!(due));
        let bad_debug: crate::WorldSnapshot = serde_json::from_value(bad_debug).unwrap();
        let err = debug_life_world()
            .restore_snapshot(&bad_debug, |_| unreachable!())
            .unwrap_err();
        assert!(
            format!("{err:#}").contains("impossible date of offspring"),
            "{err:#}"
        );

        // Tamper 2: SlotRange::Summons slot is stripped on restore for legacy
        // <= 0.212.0 saves (forget_hallucinations) and rejected by validate().
        let mut bad_summon = val.clone();
        bad_summon["features"]["breeding"]["next"][&zone]
            .as_object_mut()
            .unwrap()
            .insert((1usize << 30).to_string(), json!(due));
        let bad_summon_state: super::super::lifecycle::Breeding =
            serde_json::from_value(bad_summon["features"]["breeding"].clone()).unwrap();
        let initial_check = debug_life_world();
        let err = bad_summon_state
            .validate(&resumed, &initial_check)
            .unwrap_err();
        assert!(
            format!("{err:#}").contains("impossible date of offspring"),
            "{err:#}"
        );
        let bad_summon: crate::WorldSnapshot = serde_json::from_value(bad_summon).unwrap();
        let mut stripped = debug_life_world();
        stripped
            .restore_snapshot(&bad_summon, |_| unreachable!())
            .expect("legacy summon date stripped by forget_hallucinations");
        let stripped_val: serde_json::Value =
            serde_json::to_value(stripped.snapshot().unwrap()).unwrap();
        assert!(stripped_val["features"]["breeding"]["next"][&zone]
            .get((1usize << 30).to_string())
            .is_none());

        // Tamper 3: out-of-range date on a recorded debug slot.
        let mut bad_date = val;
        bad_date["features"]["breeding"]["next"][&zone][slot.to_string()] = json!(0);
        let bad_date: crate::WorldSnapshot = serde_json::from_value(bad_date).unwrap();
        let err = debug_life_world()
            .restore_snapshot(&bad_date, |_| unreachable!())
            .unwrap_err();
        assert!(
            format!("{err:#}").contains("impossible date of offspring"),
            "{err:#}"
        );

        // Clearing a debug-spawned breeding animal drops its scheduled date too.
        w.forget_breeding_slot(&zone, slot);
        let cleared_val: serde_json::Value = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        assert!(cleared_val["features"]["breeding"]["next"][&zone]
            .get(slot.to_string())
            .is_none());
    }

    /// Regression (#450): local debug teleport must rebuild scent immediately
    /// so `scent_at(player)` matches a reloaded snapshot. Same-zone
    /// `debug_teleport_omt` is covered in `debug_menu::tests` with a scenario
    /// overmap.
    #[test]
    fn debug_local_and_same_zone_teleport_update_scent_immediately() {
        let mut w = debug_life_world();
        w.enable_needs().unwrap();
        let target = Point { x: 8, y: 8 };
        w.debug_teleport_local(target).unwrap();
        let live_scent = w.scent_at(target);
        assert!(live_scent > 0, "expected live scent after local teleport");
        let snap = w.snapshot().unwrap();
        let mut resumed = debug_life_world();
        resumed.enable_needs().unwrap();
        resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
        assert_eq!(live_scent, resumed.scent_at(target));
    }

    /// Regression (#496): `debug_spawn_monster` must refuse to spawn a
    /// non-flying creature inside `t_wall_metal` or over `t_open_air` when no
    /// supported standable tile is available, leaving monsters and slot cursor
    /// untouched, while still allowing a `FLIES` creature over open air.
    #[test]
    fn debug_spawn_monster_refuses_wall_and_open_air_for_ground_creature() {
        let cat = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
                {"type":"terrain","id":"t_wall_metal","name":"metal wall","symbol":"#","move_cost":0,"flags":["NOITEM"]},
                {"type":"terrain","id":"t_open_air","name":"open air","symbol":" ","move_cost":2,"flags":["TRANSPARENT","NO_FLOOR","NO_MEMORY"]},
                {"type":"MONSTER","id":"mon_zombie","name":"zombie","default_faction":"zombie","aggression":100,"morale":100,"hp":80,"speed":100,"symbol":"Z","color":"green","vision_day":40,"vision_night":3,"melee_dice":1,"melee_dice_sides":4,"attack_cost":100,"flags":["SEES"]},
                {"type":"MONSTER","id":"mon_crow","name":"crow","default_faction":"small_animal","aggression":-30,"morale":5,"hp":10,"speed":100,"symbol":"c","color":"black","vision_day":40,"vision_night":3,"melee_dice":1,"melee_dice_sides":1,"attack_cost":100,"flags":["SEES","FLIES"]}
            ])
            .to_string(),
        )
        .unwrap();
        let make = |rows: &[&str]| {
            let spec: MapSpec = serde_json::from_value(json!({
                "rows": rows,
                "terrain": { "#": "t_wall_metal", ".": "t_floor", " ": "t_open_air" }
            }))
            .unwrap();
            let mut m = spec.build(&cat).unwrap();
            m.set_elevation(1);
            let mut w = World::new(m, Point { x: 1, y: 1 }).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.set_survivor(Survivor::new(&cat)).unwrap();
            assert!(w.unlock_debug_menu());
            w
        };

        // Metal-walled pillar with the sole floor tile occupied by the player.
        let mut walled = make(&["###", "#.#", "###"]);
        let err = walled.debug_spawn_monster("mon_zombie", false).unwrap_err();
        assert!(err.to_string().contains("no valid square"), "{err}");
        assert!(walled.zombies.is_empty());
        assert!(walled
            .features
            .debug_mode
            .as_deref()
            .unwrap()
            .spawned_monsters
            .is_empty());
        assert_eq!(
            walled.features.debug_mode.as_deref().unwrap().next_slot,
            None
        );

        // Open-air ledge at Z=1 with the sole floor tile occupied by the player.
        let mut airy = make(&["   ", " . ", "   "]);
        let err = airy.debug_spawn_monster("mon_zombie", false).unwrap_err();
        assert!(err.to_string().contains("no valid square"), "{err}");
        assert!(airy.zombies.is_empty());
        assert_eq!(airy.features.debug_mode.as_deref().unwrap().next_slot, None);

        // Flying creature can still spawn over open air (but not inside walls).
        let at = airy.debug_spawn_monster("mon_crow", false).unwrap();
        assert_eq!(airy.map.at(at).unwrap().terrain.id, "t_open_air");
        assert!(walled.debug_spawn_monster("mon_crow", false).is_err());
    }

    /// Regression (#504): jumping the clock forward across zucchini growth
    /// boundaries (114h -> 120h -> 360h) must advance both `Crop::stage` and
    /// tile furniture immediately so the save reloads and harvest is ready.
    #[test]
    fn debug_time_jump_advances_planted_crops_and_reloads() {
        let data = crate::catalog::checkout::data();
        let make = || {
            let mut w = test_world_with_vehicle();
            w.enable_settlement(Calendar::new(15, 12, 30).unwrap())
                .unwrap();
            let plot = Point { x: 2, y: 1 };
            let mut cell = w.map.at(plot).unwrap();
            cell.terrain = data.terrain("t_dirtmound").unwrap();
            cell.furniture = data.furniture("f_plant_seed");
            w.edit_site(plot, cell);
            w.sow_crop_at(plot, "seed_zucchini".to_owned(), Default::default());
            w
        };
        let mut w = make();
        let plot = Point { x: 2, y: 1 };

        // 114 hours: still seed.
        w.debug_advance_seconds(114 * 3600).unwrap();
        assert_eq!(
            w.crop_at(plot).map(|c| c.stage),
            Some(super::super::settlement::CropStage::Seed)
        );
        assert_eq!(
            w.map.at(plot).unwrap().furniture.map(|f| f.id.as_str()),
            Some("f_plant_seed")
        );
        make()
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();

        // 120 hours (5 days): advances to seedling immediately and reloads.
        w.debug_advance_seconds(6 * 3600).unwrap();
        assert_eq!(
            w.crop_at(plot).map(|c| c.stage),
            Some(super::super::settlement::CropStage::Seedling)
        );
        assert_eq!(
            w.map.at(plot).unwrap().furniture.map(|f| f.id.as_str()),
            Some("f_plant_seedling")
        );
        make()
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();

        // 360 hours (15 days): advances to harvest immediately and reloads.
        w.debug_advance_seconds(240 * 3600).unwrap();
        assert_eq!(
            w.crop_at(plot).map(|c| c.stage),
            Some(super::super::settlement::CropStage::Harvest)
        );
        assert_eq!(
            w.map.at(plot).unwrap().furniture.map(|f| f.id.as_str()),
            Some("f_plant_harvest")
        );
        let snap = w.snapshot().unwrap();
        let mut resumed = make();
        resumed.restore_snapshot(&snap, |_| unreachable!()).unwrap();
        assert_eq!(
            resumed.crop_at(plot).map(|c| c.stage),
            Some(super::super::settlement::CropStage::Harvest)
        );
    }

    /// Linear subway and sewer OMT variants resolve to their catalog base ids
    /// for debug search deduplication and translation, while highway pieces
    /// remain unstripped filler and unknown stems stay intact (#542).
    #[test]
    fn debug_site_base_id_strips_known_linear_omt_suffixes() {
        let data = crate::catalog::checkout::data();
        assert_eq!(debug_site_base_id(data, "subway_ne"), "subway");
        assert_eq!(debug_site_base_id(data, "subway_end_south"), "subway");
        assert_eq!(debug_site_base_id(data, "sewer_isolated"), "sewer");
        assert_eq!(debug_site_base_id(data, "sewer_end_north"), "sewer");
        assert_eq!(debug_site_base_id(data, "sewer_ns"), "sewer");
        assert_eq!(
            debug_site_base_id(data, "evac_center_7_z1_east"),
            "evac_center_7_z1"
        );
        assert_eq!(debug_site_base_id(data, "hiway_ew"), "hiway_ew");
        assert!(is_filler_omt(debug_site_base_id(data, "hiway_ew")));
        assert_eq!(debug_site_base_id(data, "road_ns"), "road_ns");
        assert_eq!(
            debug_site_base_id(data, "not_a_real_omt_n"),
            "not_a_real_omt_n"
        );
    }
}
