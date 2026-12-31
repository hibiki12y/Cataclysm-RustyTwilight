//! Collect what the light of a floor depends on, and answer how bright a square
//! is and whether the survivor makes it out. Games before
//! `gates::SENSES_LIGHT` keep the rays of `field` and `edges`.

use std::{collections::BTreeMap, sync::Arc};

use super::{
    cast::{Grid, LOW},
    daylight::DARKEST,
    lightmap::{LightCache, LightMap, Plan, Scene, Shaft},
    reach::AMBIENT_MINIMAL,
    Sight, SightPass, World, LAMP, VIEW,
};
use crate::{overmap::Vertical, world::gates, Map, Point};

/// Light and sight from the next area matter this close to its border.
const MARGIN: i32 = VIEW as i32 + 12;

fn local(p: Point) -> [i32; 2] {
    [i32::from(p.x), i32::from(p.y)]
}

/// Older rules ask for whole numbers. Zero is a room without any light, and one
/// is the sky of a night without a moon.
pub(super) fn whole(light: f32) -> u8 {
    if light <= LOW {
        0
    } else if light < f32::from(DARKEST) {
        1
    } else {
        light as u8
    }
}

impl World<'_> {
    /// Whether light and sight cross the map as in BN.
    pub(in crate::world) fn casts_light(&self) -> bool {
        self.senses.is_some() && self.in_wave(gates::SENSES_LIGHT)
    }

    /// BN `natural_light_level`.
    pub(super) fn light_of_level(&self, z: i8) -> f32 {
        if z < 0 {
            AMBIENT_MINIMAL
        } else {
            self.sky_light().max(AMBIENT_MINIMAL)
        }
    }

    /// The light around the eyes, with every source of the active floor and of
    /// the visited areas beside it. `previews` are areas that nobody visited.
    pub(super) fn radiance(
        &self,
        sight: &Sight,
        eyes: [i32; 2],
        previews: &[([i32; 2], Arc<Plan>)],
    ) -> Option<Arc<LightMap>> {
        if !self.casts_light() {
            return None;
        }
        let senses = self.senses.as_ref()?;
        let size = [self.map.width(), self.map.height()].map(i32::from);
        let zone = self.active_zone();
        let mut areas = vec![([0, 0], zone, &self.map)];
        let side = |i: usize, area: [i32; 2]| match area[i] {
            0 => true,
            n if n < 0 => eyes[i] < VIEW.into(),
            _ => eyes[i] + i32::from(VIEW) >= size[i],
        };
        if let Some(floor) = self.map.native.as_ref().filter(|_| {
            self.scenario_origin().is_some()
                && (0..2).any(|i| eyes[i] < VIEW.into() || eyes[i] + i32::from(VIEW) >= size[i])
        }) {
            let [x, y, z] = floor.origin;
            areas.extend(self.zones.parked.iter().filter_map(|(id, area)| {
                let [qx, qy, qz] = area.map.native.as_ref()?.origin;
                let at = [qx - x, qy - y];
                let near = z == qz && (0..2).all(|i| at[i].abs() <= size[i] && side(i, at));
                near.then_some((at, id.as_str(), &area.map))
            }));
        }
        let mut scene = self.ground(zone, &areas, previews)?;
        scene.add_fixtures();
        for &(at, id, map) in &areas {
            self.light_sources(id, map, at, sight, &mut scene);
        }
        Some(senses.light_cache.light(scene))
    }

    /// The air of a floor and the light of the sky on it.
    pub(super) fn ground(
        &self,
        zone: &str,
        areas: &[([i32; 2], &str, &Map<'_>)],
        previews: &[([i32; 2], Arc<Plan>)],
    ) -> Option<Scene> {
        let senses = self.senses.as_ref()?;
        let map = areas.first()?.2;
        let size = [map.width(), map.height()].map(i32::from);
        let mut plans: Vec<_> = areas
            .iter()
            .map(|&(at, _, map)| (at, senses.light_cache.plan(map)))
            .collect();
        plans.extend(previews.iter().cloned());
        let (mut corner, mut far) = ([0, 0], size);
        for i in 0..2 {
            if plans.iter().any(|(at, _)| at[i] < 0) {
                corner[i] = -MARGIN;
            }
            if plans.iter().any(|(at, _)| at[i] > 0) {
                far[i] = size[i] + MARGIN;
            }
        }
        let z = map.elevation();
        let weather = self.weather().map_or(1., |w| w.sight_penalty);
        let mut scene = Scene {
            corner,
            size: [far[0] - corner[0], far[1] - corner[1]],
            shape: self.sight_shape(),
            areas: plans,
            weather,
            veils: Vec::new(),
            sky: self.light_of_level(z),
            sun_up: self.sun_up(),
            shafts: Vec::new(),
            lamps: BTreeMap::new(),
            beacons: Vec::new(),
            shades: Vec::new(),
        };
        for &(at, id, map) in areas {
            let place = |p: Point| [at[0] + i32::from(p.x), at[1] + i32::from(p.y)];
            if let Some(env) = &self.environment {
                let fields = env.airs(id, id == self.active_zone(), map);
                let dense = fields.filter(|(_, air)| air.veil != 1.);
                scene
                    .veils
                    .extend(dense.map(|(p, air)| (place(p), air.veil)));
            }
            let panels = self.panels(id).into_iter();
            scene.veils.extend(panels.map(|p| (place(p), 0.)));
        }
        scene.shafts = self.shafts(zone, &scene.areas[0].1);
        Some(scene)
    }

    /// The light that falls from the floor above. Nobody knows an unvisited one,
    /// so nothing falls from there.
    fn shafts(&self, zone: &str, plan: &Plan) -> Vec<Shaft> {
        let above = self.floor_beside(zone, Vertical::Up).and_then(|id| {
            let above = self.zone_map(&id)?;
            let senses = self.senses.as_ref()?;
            let upper = senses.light_cache.plan(above);
            plan.holes(&upper).next()?;
            let scene = self.ground(&id, &[([0, 0], &id, above)], &[])?;
            let weather = scene.weather;
            let sky = scene.shafts.iter().filter(|s| s.sky);
            let sky = sky.map(|s| s.at).collect();
            let light = senses.light_cache.light(scene);
            Some(light.shafts(&upper, plan, weather, &sky))
        });
        above.unwrap_or_default()
    }

    /// Lamps, fires, glowing creatures and the beams of vehicles in one area.
    pub(super) fn light_sources(
        &self,
        zone: &str,
        map: &Map<'_>,
        offset: [i32; 2],
        sight: &Sight,
        scene: &mut Scene,
    ) {
        let Some(senses) = &self.senses else { return };
        let place = |p: Point| [offset[0] + i32::from(p.x), offset[1] + i32::from(p.y)];
        let active = zone == self.active_zone();
        if let Some(env) = &self.environment {
            for (p, air) in env.airs(zone, active, map) {
                if air.glow > 0 {
                    scene.add_lamp(place(p), air.glow.into());
                }
                scene
                    .shades
                    .extend(air.shade.map(|light| (place(p), light)));
            }
        }
        if active {
            for &(p, power) in &sight.passive.ground {
                scene.add_lamp(place(p), power.into());
            }
            let own = if senses.light_on {
                sight.own.max(LAMP)
            } else {
                sight.own
            };
            // `apply_character_light` ignores what is no brighter than a room.
            if f32::from(own) > LOW {
                scene.add_lamp(local(sight.player), own.into());
            }
        } else {
            self.parked_glows(zone, |p, power| scene.add_lamp(place(p), power.into()));
        }
        let turn = senses.calendar.seconds(self.elapsed_moves);
        scene.add_beacons(self.beacons(zone, turn, offset));
    }
}

impl World<'_> {
    /// Whether a lamp of a vehicle on this floor shines on a square, whatever
    /// else lights it.
    pub(in crate::world) fn lit_by_vehicle(&self, p: Point) -> bool {
        let zone = self.active_zone();
        let Some(senses) = &self.senses else {
            return false;
        };
        let turn = senses.calendar.seconds(self.elapsed_moves);
        self.ground(zone, &[([0, 0], zone, &self.map)], &[])
            .is_some_and(|mut scene| {
                (scene.sky, scene.sun_up) = (LOW, false);
                scene.shafts.clear();
                scene.add_beacons(self.beacons(zone, turn, [0, 0]));
                LightCache::default().light(scene).at(local(p)) > LOW
            })
    }

    /// Another light shines than when the pass was made.
    pub(super) fn relight(&self, pass: &mut SightPass) {
        pass.light = self.radiance(&pass.sight, local(pass.player), &[]);
        pass.reach = self.eye_reach(pass);
    }

    /// Whether something on this square stands out against the natural light, so
    /// that others see it as far as by day (`Creature::sees`).
    pub(super) fn lit_up(&self, pass: &SightPass, p: Point) -> bool {
        let light = pass.light.as_ref().map(|l| l.at(local(p)));
        light.is_some_and(|l| l > self.light_of_level(self.elevation()))
    }
}

impl SightPass {
    /// How bright a square of the active map looks to the survivor. `None` for
    /// one behind an obstacle or too much smoke or rain.
    pub(super) fn apparent(&self, map: &LightMap, p: Point) -> Option<f32> {
        map.apparent(
            self.seen(map),
            local(self.player),
            local(p),
            self.reach.bend(),
        )
    }

    fn seen(&self, map: &LightMap) -> &Grid {
        self.seen.get_or_init(|| map.seen_from(local(self.player)))
    }

    /// The light of a square as the look window names it.
    pub(super) fn face(&self, map: &LightMap, p: Point) -> u8 {
        whole(map.face(self.seen(map), local(self.player), local(p)))
    }
}

#[cfg(test)]
mod tests;
