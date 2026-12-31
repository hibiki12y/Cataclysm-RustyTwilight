//! Scenario overmap and catalog helpers exposed to the hidden debug menu.

use anyhow::{Context, Result};
use crt_core::{DebugMapgenInfo, DebugSite, Direction, Point};

use super::Mission;

impl Mission<'_> {
    pub(crate) fn debug_unlock(&mut self) -> bool {
        let newly = self.world.unlock_debug_menu();
        if newly {
            // Cover the initial 180×180 search radius once on unlock so the
            // read-only site browser works immediately without mutating state
            // inside `PanelDef::content`.
            let _ = self.world.debug_cover_search();
        }
        newly
    }

    pub(crate) fn debug_reveal_overmap(&mut self, all_z: bool) -> Result<bool> {
        self.world.debug_reveal_overmap(all_z)
    }

    pub(crate) fn debug_overmap_sites(&self, radius: i32) -> Vec<DebugSite> {
        self.world.debug_covered_overmap_sites(radius)
    }

    pub(crate) fn debug_teleport_omt(&mut self, target: [i32; 3]) -> Result<Point> {
        let maps = self
            .scenario_maps()
            .context("overmap teleport requires a scenario world")?;
        self.world.debug_teleport_omt(maps, target, None)
    }

    pub(crate) fn debug_step_z(&mut self, dz: i8) -> Result<Point> {
        let maps = self
            .scenario_maps()
            .context("Z-level teleport requires a scenario world")?;
        self.world.debug_step_z(maps, dz)
    }

    pub(crate) fn debug_teleport_local(&mut self, target: Point) -> Result<()> {
        self.world.debug_teleport_local(target)
    }

    pub(crate) fn debug_mapgen_info(&self) -> DebugMapgenInfo {
        self.world.debug_mapgen_info()
    }

    pub(crate) fn debug_spawn_vehicle(&mut self, proto: &str, facing: Direction) -> Result<u32> {
        self.world.debug_spawn_vehicle(proto, facing)
    }

    pub(crate) fn debug_vehicle_ids(&self) -> Vec<String> {
        self.world
            .map()
            .catalog()
            .vehicle_catalog()
            .map(|c| c.prototypes().keys().cloned().collect())
            .unwrap_or_default()
    }

    pub(crate) fn debug_item_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .world
            .map()
            .catalog()
            .item_definitions()
            .map(|d| d.id.clone())
            .collect();
        ids.sort();
        ids
    }

    pub(crate) fn debug_monster_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .world
            .map()
            .catalog()
            .monster_definitions()
            .map(|d| d.id.clone())
            .collect();
        ids.sort();
        ids
    }

    pub(crate) fn debug_weather_ids(&self) -> Vec<String> {
        self.world
            .map()
            .catalog()
            .weather_ids()
            .map(str::to_owned)
            .collect()
    }
}
