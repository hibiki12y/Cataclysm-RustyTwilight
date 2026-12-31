//! Only show what can actually be observed. Reports from an adjacent
//! survivor give a single nearby region, with no counts or destinations.
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct HordeSighting {
    pub region: RegionCoord,
    /// A second size band is only available on direct observation.
    pub large: Option<bool>,
}

/// Real overmap horde cluster in absolute OMT coordinates (or region coords in
/// campaigns). Matches BN `HORDE_VISIBILITY_SIZE = 3`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OvermapHorde {
    pub at: [i32; 3],
    pub size: u16,
}

/// BN `HORDE_VISIBILITY_SIZE` in `src/game_constants.h`.
const HORDE_VISIBILITY_SIZE: usize = 3;

impl World<'_> {
    /// Approximate BN `Character::overmap_sight_range` for horde and weather overlays.
    pub fn overmap_sight_range(&self) -> u16 {
        if self.senses_enabled() && self.ambient_light() < 20 {
            return 3;
        }
        let per = self.perception();
        let z = self.elevation().max(0) as u8;
        (6 + u16::from(per / 2) + u16::from(z) * 2).max(3)
    }

    /// Real overmap horde markers on floor `z`, merging wandering horde packs,
    /// imported BN overmap hordes, and visible live horde monsters.
    pub fn overmap_hordes(&self, z: i32) -> Vec<OvermapHorde> {
        let mut counts = BTreeMap::<[i32; 3], usize>::new();
        if let Some(hordes) = self.lifecycle.as_ref().and_then(|l| l.hordes.as_ref()) {
            let packs = if z == 0 {
                hordes.packs.as_slice()
            } else if z < 0 {
                hordes.below()
            } else {
                &[]
            };
            for pack in packs {
                if i32::from(pack.z) != z {
                    continue;
                }
                let r = pack.pos.region();
                *counts.entry([r.x, r.y, z]).or_default() += pack.members.len();
            }
        }
        for horde in &self.overmap_hordes {
            if horde.at[2] == z {
                *counts.entry(horde.at).or_default() += usize::from(horde.size);
            }
        }
        if self.scenario_origin().is_some() && i32::from(self.elevation()) == z {
            let side = i32::from(crate::overmap::SECTOR_SIZE);
            for m in self
                .zombies
                .iter()
                .filter(|m| self.from_horde(m) && self.can_see(m.position))
            {
                if let Some([ax, ay, az]) = self.map.absolute_position(m.position) {
                    *counts
                        .entry([ax.div_euclid(side), ay.div_euclid(side), az])
                        .or_default() += 1;
                }
            }
        }
        counts
            .into_iter()
            .filter(|&(_, size)| size >= HORDE_VISIBILITY_SIZE)
            .map(|(at, size)| OvermapHorde {
                at,
                size: size.min(usize::from(u16::MAX)) as u16,
            })
            .collect()
    }

    pub fn horde_sightings(&self) -> Vec<HordeSighting> {
        let Some(hordes) = self.lifecycle.as_ref().and_then(|l| l.hordes.as_ref()) else {
            return vec![];
        };
        let Some(here) = RegionCoord::from_zone_id(self.active_zone()) else {
            return vec![];
        };
        if self.map.elevation() != 0 || !self.senses_enabled() || self.hp == 0 {
            return vec![];
        }
        let daylight = self.ambient_light() >= 40 && !self.sheltered(self.player);
        let neighbor = self.npcs().any(|n| {
            n.alive()
                && !n.hostile
                && n.zone == self.active_zone()
                && self.distance_to(self.player, n.position) <= 2
                && self.can_see(n.position)
        });
        let mut counts = BTreeMap::<RegionCoord, usize>::new();
        for pack in &hordes.packs {
            let region = pack.pos.region();
            if region != here && region.x.abs_diff(here.x).max(region.y.abs_diff(here.y)) <= 3 {
                *counts.entry(region).or_default() += pack.members.len();
            }
        }
        let local = self
            .zombies
            .iter()
            .filter(|m| self.from_horde(m) && self.can_see(m.position))
            .count();
        let mut result = Vec::new();
        if local >= 3 {
            result.push(HordeSighting {
                region: here,
                large: Some(local > 6),
            });
        }
        let mut rumor = None;
        for (region, size) in counts {
            if size < 3 {
                continue;
            }
            let dx = region.x - here.x;
            let dy = region.y - here.y;
            let distance = dx.abs().max(dy.abs());
            let edge = |d: i32, p: u16, n: u16| match d.signum() {
                -1 => 0,
                0 => p,
                _ => n - 1,
            };
            let p = Point {
                x: edge(dx, self.player.x, self.map.width()),
                y: edge(dy, self.player.y, self.map.height()),
            };
            if distance == 1 && daylight && self.map.outdoors(p) && self.can_see(p) {
                result.push(HordeSighting {
                    region,
                    large: Some(size > 6),
                });
            } else if neighbor && rumor.map_or(true, |(d, _)| distance < d) {
                rumor = Some((distance, region));
            }
        }
        if let Some((_, region)) = rumor {
            result.push(HordeSighting {
                region,
                large: None,
            });
        }
        result
    }
}

#[cfg(test)]
mod overlay_tests {
    use super::*;
    use crate::{catalog::checkout::checkout, overmap::ScenarioStart, Calendar, Survivor, Wave};

    /// What: `weather_map_display` reads BN `glyph` and `map_color` from JSON
    /// and `overmap_hordes` surfaces only hordes at or above
    /// `HORDE_VISIBILITY_SIZE = 3`. Why: `H` and `w` overlays must reflect real
    /// BN data without inventing markers. How: inspect checkout weather types,
    /// add a 2-zombie (hidden) and 4-zombie (visible) horde on a Wave 17 world,
    /// check `overmap_hordes`, and confirm snapshot round-trip preserves them.
    #[test]
    fn weather_display_and_overmap_hordes_match_bn_rules() -> Result<()> {
        let (data, maps) = checkout();
        assert_eq!(
            data.weather_map_display("clear"),
            Some((' ', "c_yellow_cyan"))
        );
        assert_eq!(
            data.weather_map_display("rain"),
            Some(('o', "h_light_cyan"))
        );
        assert_eq!(
            data.weather_map_display("snowstorm"),
            Some(('%', "i_dark_gray"))
        );
        let (mut world, _) = World::new_scenario(
            data,
            maps,
            ScenarioStart {
                seed: 42,
                location: data
                    .character_catalog()?
                    .start_location("sloc_shelter")
                    .unwrap(),
                bordered: false,
                map_extra: None,
                survivor: Survivor::new(data),
                wave: Wave::CURRENT,
            },
        )?;
        world.enable_senses(Calendar::new(15, 12, 30).unwrap())?;
        assert!(world.overmap_hordes(0).is_empty());
        world.overmap_hordes.push(OvermapHorde {
            at: [1, 2, 0],
            size: 2,
        });
        assert!(world.overmap_hordes(0).is_empty());
        world.overmap_hordes.push(OvermapHorde {
            at: [3, 4, 0],
            size: 7,
        });
        let found = world.overmap_hordes(0);
        assert_eq!(
            found,
            vec![OvermapHorde {
                at: [3, 4, 0],
                size: 7,
            }]
        );
        let snap = world.snapshot()?;
        let (mut restored, _) = World::new_scenario(
            data,
            maps,
            ScenarioStart {
                seed: 42,
                location: data
                    .character_catalog()?
                    .start_location("sloc_shelter")
                    .unwrap(),
                bordered: false,
                map_extra: None,
                survivor: Survivor::new(data),
                wave: Wave::CURRENT,
            },
        )?;
        restored.enable_senses(Calendar::new(15, 12, 30).unwrap())?;
        restored.redraw_native_areas(&snap, maps)?;
        restored.restore_snapshot(&snap, |_| unreachable!())?;
        assert_eq!(restored.overmap_hordes(0), found);
        Ok(())
    }
}
