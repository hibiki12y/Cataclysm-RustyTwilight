//! Static spawns belong to the overmap terrain. Apply the BN population
//! budget after drawing a local tile and its extra, before start protection.
use super::Geography;
use crate::{random::Random, GeneratedMap, Point};
use anyhow::Result;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub(super) struct Population {
    group: String,
    chance: u16,
    population: [u16; 2],
}

impl Population {
    fn draw(&self, density: f64, rng: &mut Random) -> u64 {
        let chance = f64::from(self.chance.min(100));
        let cap = 50.0 + chance * 0.5;
        let odds = chance * density;
        let extra = (odds / cap).max(1.0);
        let count = extra.floor() as u64 + u64::from(rng.uniform() < extra.fract());
        if rng.uniform() * 100.0 >= odds.min(cap) {
            return 0;
        }
        let [lo, hi] = self.population.map(u64::from);
        count.saturating_mul(lo + rng.below(1 + hi.saturating_sub(lo)))
    }
}

impl Geography {
    pub(crate) fn populate(&self, id: &str, seed: u64, tile: &mut GeneratedMap<'_>) -> Result<()> {
        let Some(entry) = self.sites.population(id) else {
            return Ok(());
        };
        let data = tile.map.catalog();
        let option = if data.groups.is_animal(&entry.group) {
            "SPAWN_ANIMAL_DENSITY"
        } else {
            "SPAWN_DENSITY"
        };
        let mut rng = Random(seed ^ 0x6f6d_742d_706f_7073);
        let budget = entry.draw(data.options().number(option).unwrap_or(1.0), &mut rng);
        let spawns = data.groups.population(&entry.group, budget, &mut rng)?;
        if spawns.is_empty() {
            return Ok(());
        }
        let free = (0..tile.map.height())
            .flat_map(|y| (0..tile.map.width()).map(move |x| Point { x, y }))
            .filter(|&p| tile.map.standing_cost(p).is_some())
            .collect::<Vec<_>>();
        if !free.is_empty() {
            for mut spawn in spawns {
                if data.spawn_enabled(spawn.kind, &spawn.id) {
                    spawn.position = free[rng.below(free.len() as u64) as usize];
                    tile.spawns.push(spawn);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overmap::geography::Sites;
    use serde_json::json;

    /// A single terrain declaration can cover a school and several wings.
    /// Check inherited groups, rotations, and how density scales a sure roll.
    #[test]
    fn inherited_and_rotated_spawns_use_the_declared_budget() {
        let mut sites = Sites::default();
        sites.add(&json!({"type":"overmap_terrain","abstract":"base",
            "spawns":{"group":"GROUP_SCHOOL","population":[6,6],"chance":100}}));
        sites.add(
            &json!({"type":"overmap_terrain","id":["school_1","school_2"],"copy-from":"base"}),
        );
        let mut rng = Random(42);
        for name in ["school_1_south", "school_2_west"] {
            let p = sites.population(name).unwrap();
            assert_eq!(p.group, "GROUP_SCHOOL");
            assert_eq!(p.draw(0.0, &mut rng), 0);
            assert_eq!(p.draw(1.0, &mut rng), 6);
            assert_eq!(p.draw(2.0, &mut rng), 12);
        }
        assert!(sites.population("school_3").is_none());
        sites.add(
            &json!({"type":"overmap_terrain","id":"road","flags":["LINEAR"],
            "spawns":{"group":"GROUP_ROAD","population":[1,1],"chance":100}}),
        );
        for id in ["road_end_south", "road_ew", "road_nesw"] {
            assert_eq!(sites.population(id).unwrap().group, "GROUP_ROAD");
        }
        assert!(sites.population("road_nesw_manhole").is_none());
    }
}
