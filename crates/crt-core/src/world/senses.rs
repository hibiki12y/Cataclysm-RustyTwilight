//! Optional calendar light, local terrain memory and sensory pursuit.
//! Fields are derived from the current map. Only observations and dated
//! stimuli are persistent, so a parked zone never uses another zone's trail.

mod cast;
mod creatures;
mod daylight;
mod edges;
mod field;
mod footfalls;
mod hearing;
mod kinds;
mod kinds_pack;
mod lightmap;
mod memory_rle;
mod notes;
mod openings;
mod overmap;
mod passages;
mod passive;
mod radiance;
mod reach;
mod save;
mod scouted;
mod traits;
mod vehicles;

pub(in crate::world) use edges::{EdgeArea, EdgeCache};
pub use edges::{EdgeCreature, EdgeObjects, EdgeOpening, EdgeSquare, EdgeSubject};
pub use openings::{Opening, OpeningResident};
pub use vehicles::{EdgeVehicleIndex, RememberedVehicle};

use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock},
};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use self::{
    cast::Grid,
    field::{Field, Light, Signal},
    lightmap::{LightCache, LightMap},
    reach::Reach,
};
pub(in crate::world) use self::{
    daylight::Optics,
    field::{FIXED, PORTABLE},
    lightmap::Beacon,
};
use super::{
    environment::{Environment, Glow},
    vehicles::VehicleSight,
    Monster, Outcome, World, MOVES_PER_TURN,
};
use crate::{Calendar, Direction, Distance, Map, Point};
pub use hearing::{HearingProtection, SoundLevel};
pub(super) use kinds::{Kind, Kinds};
pub(super) use notes::Imported;
pub use notes::OvermapNote;
pub(super) use save::SenseSave;

const SECOND: u64 = MOVES_PER_TURN as u64;
/// AMBIENT_VOLUME_ABOVEGROUND and AMBIENT_VOLUME_UNDERGROUND in dB.
const AMBIENT_ABOVE: i32 = 35;
const AMBIENT_BELOW: i32 = 25;
const ACOUSTIC_WINDOW: u64 = SECOND * 3;
const MAX_NOISES: usize = 8;
const SCENT: u8 = 160;
/// How many seconds a trail of any strength can be followed.
const KEEN_TRAIL: u8 = 255;
/// A monster does not follow a scent that is this strong where it stands. BN
/// doubles it for a keen nose.
const TOO_STRONG: u16 = 200;
pub(in crate::world) const VIEW: u16 = 60;
// flashlight_on emits LIGHT_300 and draws 10000 mW. The supplied
// light battery holds 100 kJ. One charge powers a 10 W lamp for 100 s.
const LAMP: u16 = 300;
const CHARGE: u32 = 100 * MOVES_PER_TURN;
const LAMP_CAPACITY: u32 = 100 * CHARGE;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    Unseen,
    Remembered,
    Visible,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Noise {
    position: Point,
    volume: u8,
    at: u64,
    /// The faction of the monster that made it, for the mood of those that
    /// hear it. Only written with those rules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    maker: Option<String>,
    #[serde(skip)]
    field: Arc<Field>,
}

/// A noise as one square heard it.
pub(super) struct Heard {
    pub volume: u8,
    pub emitted: u8,
    pub maker: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Trace {
    memory: BTreeMap<u32, char>,
    #[serde(default, skip_serializing_if = "Kinds::is_empty")]
    kinds: Kinds,
    trail: BTreeMap<u32, u64>,
    sounds: Vec<Noise>,
    /// Steps and doors of monsters that the survivor heard.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    steps: Vec<footfalls::Footfall>,
    /// Stationary vehicles last seen on remembered squares.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    vehicles: BTreeMap<u32, RememberedVehicle>,
}

#[derive(Clone, Debug)]
pub(super) struct Senses {
    pub(super) calendar: Calendar,
    pub(super) layered: bool,
    passages: Vec<passages::Passage>,
    spill: Vec<(Point, u8)>,
    spill_at: Option<(u64, u8)>,
    passive: Option<passive::Lights>,
    /// Precomputed non-timed tool kinds that emit constant passive light.
    pub(in crate::world) fixed_tool_lights: BTreeMap<crate::Item, u16>,
    light_on: bool,
    /// How far a square is for eyes and light, see `World::optics`.
    optics: Optics,
    battery_moves: u32,
    /// The kinds that the memory names. None in games that keep only letters.
    kinds: Option<Arc<Vec<Kind>>>,
    /// The valley supplies a lamp. A BN survivor has only what they carry.
    lamp: bool,
    here: Trace,
    parked: BTreeMap<String, Arc<Trace>>,
    /// Terrain seen before its area could be populated, including rock and open air.
    scouted: BTreeMap<[i32; 3], Arc<Trace>>,
    /// What the survivor wrote on the overmap, kept as BN gave it.
    notes: Vec<OvermapNote>,
    /// An import's memory, which waits for the first observation.
    imported: notes::Imported,
    // Transient, recomputed after loading or changing a door.
    lights: Arc<Vec<Light>>,
    /// Direct rays from sources on adjacent populated maps. Derived on observation.
    edge_light: Arc<Vec<u8>>,
    light_emitters: Arc<Vec<(Point, u16)>>,
    opaque: Option<Arc<crt_kernel::BitGrid256>>,
    // Once seen, the glyph cannot change until the next map rebuild.
    recorded: Vec<bool>,
    scent: Arc<Field>,
    old_scent: Arc<Field>,
    scent_at: u64,
    /// The survivor's own scent, taken again at every observation.
    own_scent: traits::Scent,
    trail_life: u8,
    /// Cached `(player, vis_radius, unrecorded_los_tiles)` from the last
    /// `fov_bresenham_box` pass. Invalidated whenever `opaque` changes or
    /// `recorded` is cleared.
    fov_unrecorded: Option<(Point, u16, Vec<Point>)>,
    /// Shared by all clones, see `lightmap`.
    light_cache: Arc<LightCache>,
    /// What the last observation depended on. Sight can return, and a lamp or
    /// a glowing resident can come closer, without a move of the survivor.
    observed: Option<Observed>,
    /// Loudest sound that reached the survivor during the current action, so
    /// long steps (such as crawling prone) do not lose their own sound to
    /// `ACOUSTIC_WINDOW` pruning before the sidebar reads `sound_level`.
    action_sound: Option<(u64, u8)>,
    /// Map topology epoch at which `here.sounds` fields were last built with
    /// vehicle bulkhead attenuation (`MONSTER_SHIPBOARD`).
    sound_topology: Option<u64>,
}

fn points(map: &Map<'_>) -> impl Iterator<Item = Point> {
    let width = map.width();
    (0..map.height()).flat_map(move |y| (0..width).map(move |x| Point { x, y }))
}

pub(super) fn square(map: &Map<'_>, p: Point, range: u16) -> impl Iterator<Item = Point> {
    let xs = p.x.saturating_sub(range)..=p.x.saturating_add(range).min(map.width() - 1);
    let ys = p.y.saturating_sub(range)..=p.y.saturating_add(range).min(map.height() - 1);
    ys.flat_map(move |y| xs.clone().map(move |x| Point { x, y }))
}

fn distance(a: Point, b: Point) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

fn index(map: &Map<'_>, p: Point) -> u32 {
    u32::from(p.y) * u32::from(map.width()) + u32::from(p.x)
}

fn age(now: u64, then: u64) -> u8 {
    ((now / SECOND).saturating_sub(then / SECOND)).min(255) as u8
}

impl Trace {
    fn record(&mut self, noise: Noise) {
        self.sounds
            .retain(|n| noise.at.saturating_sub(n.at) < ACOUSTIC_WINDOW);
        if self.sounds.len() == MAX_NOISES {
            self.sounds.remove(0);
        }
        self.sounds.push(noise);
    }
}

impl Senses {
    fn new(calendar: Calendar) -> Self {
        Self {
            calendar,
            layered: false,
            passages: Vec::new(),
            spill: Vec::new(),
            spill_at: None,
            passive: None,
            fixed_tool_lights: BTreeMap::new(),
            light_on: false,
            optics: Optics {
                shape: Distance::Square,
                indoors: false,
            },
            battery_moves: LAMP_CAPACITY,
            kinds: None,
            lamp: true,
            here: Trace::default(),
            parked: BTreeMap::new(),
            scouted: BTreeMap::new(),
            notes: Vec::new(),
            imported: notes::Imported::default(),
            lights: Arc::default(),
            edge_light: Arc::default(),
            light_emitters: Arc::default(),
            opaque: None,
            recorded: Vec::new(),
            scent: Arc::default(),
            old_scent: Arc::default(),
            scent_at: 0,
            own_scent: traits::Scent::default(),
            trail_life: SCENT,
            fov_unrecorded: None,
            light_cache: Arc::default(),
            observed: None,
            action_sound: None,
            sound_topology: None,
        }
    }

    fn update_trail(&mut self, map: &Map<'_>, player: Point, now: u64) {
        let width = u32::from(map.width());
        self.scent_at = now;
        let (life, strength) = (self.trail_life, self.own_scent.strength);
        if strength == 0 {
            self.here.trail.clear();
        } else {
            self.here.trail.retain(|_, at| age(now, *at) < life);
        }
        let trail = self.here.trail.iter().map(|(&i, &at)| {
            (
                Point {
                    x: (i % width) as u16,
                    y: (i / width) as u16,
                },
                strength.saturating_sub(age(now, at)),
            )
        });
        self.old_scent = Arc::new(Signal::Scent.spread(map, trail));
        self.scent = Arc::new(Signal::Scent.spread(map, [(player, strength)]));
    }

    fn rebuild(&mut self, map: &Map<'_>, player: Point, now: u64) {
        self.rebuild_with_overlay(map, player, now, None, None);
    }

    fn rebuild_with_overlay(
        &mut self,
        map: &Map<'_>,
        player: Point,
        now: u64,
        overlay: Option<&field::SoundOverlay>,
        topology: Option<u64>,
    ) {
        self.observed = None;
        self.fov_unrecorded = None;
        self.spill_at = None;
        let (lights, emitters) = field::lighting(map, self.optics);
        let opaque = if usize::from(map.width()) <= crt_kernel::BIT_GRID_SIDE
            && usize::from(map.height()) <= crt_kernel::BIT_GRID_SIDE
        {
            let mut grid = crt_kernel::BitGrid256::new(map.width(), map.height());
            let w = map.width();
            for y in 0..map.height() {
                let row = usize::from(y) * usize::from(w);
                for x in 0..w {
                    if !lights[row + usize::from(x)].transparent {
                        grid.set(x, y, true);
                    }
                }
            }
            Some(Arc::new(grid))
        } else {
            None
        };
        self.lights = Arc::new(lights);
        self.light_emitters = Arc::new(emitters);
        self.opaque = opaque;
        self.recorded = vec![false; self.lights.len()];
        self.update_trail(map, player, now);
        self.here
            .sounds
            .retain(|n| now.saturating_sub(n.at) < ACOUSTIC_WINDOW);
        for n in &mut self.here.sounds {
            n.field =
                Arc::new(Signal::Sound.spread_with_loss(map, [(n.position, n.volume)], overlay));
        }
        self.sound_topology = topology;
    }

    fn emitter_changed(&self, map: &Map<'_>, p: Point) -> bool {
        let Some(cell) = map.at(p) else { return false };
        let power = cell
            .terrain
            .light_emitted
            .max(cell.furniture.map_or(0, |f| f.light_emitted));
        let old = self
            .light_emitters
            .iter()
            .find(|(at, _)| *at == p)
            .map_or(0, |&(_, v)| v);
        power != old
    }

    #[cfg(test)]
    fn update_door(&mut self, map: &Map<'_>, door: Point, player: Point, now: u64) {
        self.update_door_with_overlay(map, door, player, now, None, None);
    }

    fn update_door_with_overlay(
        &mut self,
        map: &Map<'_>,
        door: Point,
        player: Point,
        now: u64,
        overlay: Option<&field::SoundOverlay>,
        topology: Option<u64>,
    ) {
        if self.lights.len() != usize::from(map.width()) * usize::from(map.height())
            || self.emitter_changed(map, door)
        {
            self.rebuild_with_overlay(map, player, now, overlay, topology);
            return;
        }
        self.observed = None;
        self.fov_unrecorded = None;
        self.spill_at = None;
        field::update_door_lighting(
            Arc::make_mut(&mut self.lights).as_mut_slice(),
            &self.light_emitters,
            map,
            door,
            self.optics,
        );
        if let Some(opaque) = self.opaque.as_mut() {
            if let Some(cell) = map.at(door) {
                if door.x < opaque.width && door.y < opaque.height {
                    Arc::make_mut(opaque).set(door.x, door.y, !cell.transparent());
                }
            }
        }
        self.recorded.fill(false);
        self.update_trail(map, player, now);
        self.here
            .sounds
            .retain(|n| now.saturating_sub(n.at) < ACOUSTIC_WINDOW);
        for n in &mut self.here.sounds {
            n.field =
                Arc::new(Signal::Sound.spread_with_loss(map, [(n.position, n.volume)], overlay));
        }
        self.sound_topology = topology;
    }

    fn heard(&self, p: Point, now: u64) -> Option<(u8, Point)> {
        self.here
            .sounds
            .iter()
            .filter(|n| now >= n.at && now - n.at < ACOUSTIC_WINDOW)
            .filter_map(|n| Some((*n.field.get(&p)?, n.position)))
            .max_by_key(|(value, _)| *value)
    }

    fn smell(&self, p: Point, now: u64) -> u8 {
        let old = self
            .old_scent
            .get(&p)
            .copied()
            .unwrap_or(0)
            .saturating_sub(age(now, self.scent_at));
        self.scent.get(&p).copied().unwrap_or(0).max(old)
    }

    // Use the same rasterization and opaque-endpoint rule as Map::sees.
    // The cached bitplane / flag avoids string lookups per intervening square.
    fn unobstructed(&self, map: &Map<'_>, from: Point, to: Point) -> bool {
        if let Some(opaque) = &self.opaque {
            if opaque.width == map.width()
                && opaque.height == map.height()
                && from.x < opaque.width
                && from.y < opaque.height
                && to.x < opaque.width
                && to.y < opaque.height
            {
                return crt_kernel::los_ray(opaque, [from.x, from.y], [to.x, to.y]);
            }
        }
        from.line_to(to)
            .all(|p| p == to || self.lights[index(map, p) as usize].transparent)
    }

    fn light_with(
        &self,
        map: &Map<'_>,
        p: Point,
        env: Option<&Environment>,
        vehicles: Option<&VehicleSight>,
        pass: &SightPass,
    ) -> u8 {
        if let Some(light) = &pass.light {
            return radiance::whole(light.at([p.x, p.y].map(i32::from)));
        }
        let cell = self.lights[index(map, p) as usize];
        let sun = cell.sunlit(pass.sky, pass.sun_up);
        self.light_beside(sun, map, p, env, vehicles, pass)
    }

    /// The light of `p` when `sun` is what the sky gives it.
    fn light_beside(
        &self,
        sun: u8,
        map: &Map<'_>,
        p: Point,
        env: Option<&Environment>,
        vehicles: Option<&VehicleSight>,
        pass: &SightPass,
    ) -> u8 {
        let Sight { player, own, .. } = pass.sight;
        let i = index(map, p) as usize;
        let cell = self.lights[i];
        let mut light = cell.emitted;
        let d = pass.shape.between(player, p);
        if let Some(v) = vehicles {
            light = light.max(v.light(p, |from| self.unobstructed(map, from, p)));
        }
        if let Some(&incoming) = self.edge_light.get(i) {
            light = light.max(incoming);
        }
        let lamp = if self.light_on { own.max(LAMP) } else { own };
        let shine = self.optics.lamp(lamp, d, PORTABLE);
        if shine > light
            && self.unobstructed(map, player, p)
            && vehicles.map_or(true, |v| v.clear(player, p))
        {
            light = shine;
        }
        for (at, power) in self
            .spill
            .iter()
            .map(|&(at, power)| (at, u16::from(power)))
            .chain(pass.sight.passive.ground.iter().copied())
        {
            let range = pass.shape.between(at, p);
            let shine = self.optics.lamp(power, range, PORTABLE);
            if shine > light
                && self.unobstructed(map, at, p)
                && vehicles.map_or(true, |v| v.clear(at, p))
                && env.map_or(true, |e| e.unobscured(map, at, p))
            {
                light = shine;
            }
        }
        let light = env.map_or(light, |e| {
            light.max(e.light_from(map, &pass.glowing_fields, p, self.optics))
        });
        // A lamp adds nothing below `LIGHT_AMBIENT_LOW`. A dark sky may have the
        // same whole number, and a room must not count as open ground.
        if self.optics.indoors && light < daylight::DARKEST {
            sun
        } else {
            sun.max(light)
        }
    }

    fn visible_with(
        &self,
        map: &Map<'_>,
        p: Point,
        env: Option<&Environment>,
        vehicles: Option<&VehicleSight>,
        pass: &SightPass,
    ) -> bool {
        let player = pass.player;
        let d = pass.shape.between(player, p);
        if d > pass.limit.unwrap_or(VIEW) || (pass.shell && d > 2) || (pass.sight.blinded && d > 1)
        {
            return false;
        }
        let Some(cell) = map.at(p) else { return false };
        if let Some(light) = &pass.light {
            // Everybody makes out the next square.
            let shown = |a| d <= 1 || pass.reach.makes_out(a);
            return pass.apparent(light, p).is_some_and(shown);
        }
        let clear = |q| {
            self.unobstructed(map, player, q)
                && vehicles.map_or(true, |v| v.clear(player, q))
                && env.map_or(true, |e| e.unobscured(map, player, q))
        };
        // Even in a storm the survivor can make out the nearest two tiles.
        // Opaque terrain and dense fields still obstruct those short rays.
        if d <= pass.reach.near() {
            return clear(p);
        }
        let penalty = env
            .and_then(|e| e.current.as_ref())
            .map_or(1., |w| w.sight_penalty);
        let lit = |q| {
            let light = self.light_with(map, q, env, vehicles, pass);
            pass.reach.covers(light, f32::from(d) * penalty)
        };
        if !pass.sight.directional_light
            || self.lights[index(map, p) as usize].transparent
            || cell.terrain.light_emitted > 0
            || cell.furniture.is_some_and(|f| f.light_emitted > 0)
        {
            return lit(p) && clear(p);
        }
        // As in BN's apparent_light_helper, only the visible face of a wall
        // can reflect light. Daylight on its far side stays outside the room.
        let dx = i32::from(player.x) - i32::from(p.x);
        let dy = i32::from(player.y) - i32::from(p.y);
        clear(p)
            && square(map, p, 1).any(|q| {
                self.lights[index(map, q) as usize].transparent
                    && (i32::from(q.x) - i32::from(p.x)) * dx
                        + (i32::from(q.y) - i32::from(p.y)) * dy
                        >= 0
                    && lit(q)
                    && clear(q)
            })
    }
}

pub(super) struct Sight {
    passive: passive::Sources,
    pub(super) blinded: bool,
    player: Point,
    /// Older worlds recorded wall visibility using the light on either side.
    directional_light: bool,
    /// Light of the body and of what the survivor carries, without the lamp.
    pub(super) own: u16,
    shell: bool,
    /// The farthest square that weak eyes make out.
    limit: Option<u16>,
    /// Bonus of the eyes in the dark.
    pub(super) night: f32,
    glow: Glow,
}

/// What the last look at the map depended on: the place, the lamp, the sky,
/// blindness, the limit and the reach of the eyes, and the lights.
type Observed = (
    Point,
    bool,
    (u8, bool),
    bool,
    Option<u16>,
    Reach,
    passive::Sources,
    // The number of the light map, which also covers smoke and vehicles.
    u64,
);

/// Precomputed read-only perception snapshot for one LOS/light pass, avoiding
/// per-tile light-source scans and peek-time `World::clone()`.
pub(in crate::world) struct SightPass {
    pub(super) player: Point,
    /// The metric of the range and of every light.
    pub(super) shape: Distance,
    /// The sun is above the horizon and shines into buildings.
    pub(super) sun_up: bool,
    /// The visible part of the active map when the eyes are just outside it.
    pub(super) neighbor_view: Option<Box<crt_kernel::BitGrid256>>,
    pub(super) sky: u8,
    pub(super) blindfold: bool,
    pub(super) clairvoyance: u16,
    pub(super) shell: bool,
    pub(super) limit: Option<u16>,
    pub(super) reach: Reach,
    pub(super) sight: Sight,
    pub(super) glowing_fields: Vec<(Point, u8)>,
    /// The light on every square, in games whose light follows BN.
    pub(super) light: Option<Arc<LightMap>>,
    /// How much of the light of each square reaches the eyes. Only a question
    /// about the view needs it.
    pub(super) seen: OnceLock<Arc<Grid>>,
}

impl SightPass {
    /// The farthest distance from `player` that can possibly be seen. No
    /// square of either metric lies outside the box with this radius.
    pub(super) fn max_range(&self) -> u16 {
        if self.blindfold {
            0
        } else if self.sight.blinded {
            1
        } else if self.shell {
            2
        } else {
            self.limit.unwrap_or(VIEW)
        }
    }
}

impl World<'_> {
    /// Blind for a reason other than bile in the eyes.
    pub(super) fn eyes_fail(&self) -> bool {
        self.conjured_blindness()
            || self.native_blind_moves() > 0
            || self.parasite_blind()
            || self.dazzled()
    }

    pub(super) fn blinded(&self) -> bool {
        self.bile_blinded() || self.eyes_fail()
    }

    pub(super) fn sight(&self) -> Sight {
        self.sight_at(self.player)
    }

    fn sight_at(&self, player: Point) -> Sight {
        let mut passive = self
            .senses
            .as_ref()
            .and_then(|s| s.passive.as_ref())
            .map_or_else(passive::Sources::default, |lights| lights.sources(self));
        passive.ground.extend(self.glowing_residents());
        passive.ground.extend(self.creature_lights());
        let (held, lit) = self.tool_lights();
        passive.carried = passive.carried.max(held);
        passive.ground.extend(lit);
        Sight {
            blinded: self.blinded(),
            player,
            directional_light: self.scenario_origin().is_some()
                || self.in_wave(super::gates::B_DARK_SIGHT),
            own: self
                .implant_light()
                .max(self.mutation_light())
                .max(self.conjured_light())
                .max(self.goo_light())
                .max(self.artifact_light())
                .max(passive.carried),
            passive,
            shell: self.mutation_powered("SHELL2"),
            night: if self.has_spell_effect("dark_sight") {
                f32::from(VIEW)
            } else {
                self.vision_bonus().max(self.goggle_sight())
            },
            limit: self.sight_limit(),
            glow: self.field_glow(),
        }
    }

    /// Build a read-only [`SightPass`] anchored at the survivor's position.
    /// BN measures sight and light with `rl_dist`, so with circular distances
    /// the view and the glow of a lamp are round. Older worlds saw a square.
    pub(in crate::world) fn sight_shape(&self) -> Distance {
        if self.in_wave(super::gates::B_CIRCULAR_SIGHT) {
            self.distance
        } else {
            Distance::Square
        }
    }

    pub(in crate::world) fn optics(&self) -> Optics {
        Optics {
            shape: self.sight_shape(),
            indoors: self.in_wave(super::gates::B_DARK_SIGHT),
        }
    }

    /// `solar_params::direct_active`: from sunrise until sunset.
    fn sun_up(&self) -> bool {
        self.senses.as_ref().is_some_and(|s| {
            let clock = s.calendar.at(self.elapsed_moves);
            !clock.is_night && !clock.is_dusk
        })
    }

    /// The wave and the option can arrive after the senses. The light of the
    /// map has to follow them.
    pub(in crate::world) fn fit_sight_shape(&mut self) {
        let optics = self.optics();
        if self.senses.as_ref().is_some_and(|s| s.optics != optics) {
            let (overlay, topo) = self.sound_overlay_and_epoch();
            if let Some(s) = self.senses.as_mut() {
                s.optics = optics;
                s.rebuild_with_overlay(
                    &self.map,
                    self.player,
                    self.elapsed_moves,
                    overlay.as_ref(),
                    topo,
                );
            }
            self.bump_sight_epoch();
            // The headlights keep the metric that they were made with.
            self.refresh_vehicle_sight();
        }
    }

    pub(in crate::world) fn sight_pass(&self) -> SightPass {
        self.sight_pass_at(self.player)
    }

    /// Build a read-only [`SightPass`] anchored at `player` (e.g. a peek corner).
    pub(in crate::world) fn sight_pass_at(&self, player: Point) -> SightPass {
        let sight = self.sight_at(player);
        let light = self.radiance(&sight, [player.x, player.y].map(i32::from), &[]);
        let glowing_fields = self
            .environment
            .as_ref()
            .filter(|_| light.is_none())
            .map_or_else(Vec::new, |e| e.glowing_fields(&self.map, sight.glow));
        let mut pass = SightPass {
            player,
            shape: self.sight_shape(),
            sun_up: self.sun_up(),
            neighbor_view: None,
            sky: self.ambient_light(),
            blindfold: self.bionic_active("bio_blindfold"),
            clairvoyance: self.relic_clairvoyance(),
            shell: sight.shell,
            limit: sight.limit,
            reach: self.plain_reach(&sight),
            sight,
            glowing_fields,
            light,
            seen: OnceLock::new(),
        };
        pass.reach = self.eye_reach(&pass);
        pass
    }

    /// Enable perception before the first turn. The same calendar must be
    /// supplied on restoration. This leaves legacy sessions fully unchanged.
    pub fn enable_senses(&mut self, calendar: Calendar) -> Result<()> {
        ensure!(
            self.hp > 0
                && self.elapsed_moves == 0
                && self.zones.parked.is_empty()
                && self.matches_climate(calendar)
                && self.senses.is_none(),
            "perception requires a new world"
        );
        let mut senses = Senses::new(calendar);
        senses.optics = self.optics();
        senses.fixed_tool_lights = super::items::active::fixed_tool_lights(self.map.catalog());
        senses.rebuild(&self.map, self.player, self.elapsed_moves);
        self.senses = Some(senses);
        self.keep_kinds();
        self.observe();
        Ok(())
    }

    /// A scenario may build intermediate maps while placing the survivor.
    /// Only the actual starting tile should reveal its surroundings.
    pub fn finish_start_observation(&mut self) -> Result<()> {
        ensure!(self.elapsed_moves == 0, "start already played");
        self.resolve_start_webs();
        self.cancel_pursuits();
        if let Some(s) = &mut self.senses {
            for trace in s.parked.values_mut() {
                *trace = Arc::default();
            }
            self.initialize_sky();
        }
        self.settle_imported_memory();
        self.settle_imported_traps();
        self.search_traps();
        Ok(())
    }

    pub fn senses_enabled(&self) -> bool {
        self.senses.is_some()
    }

    /// Squares seen at least once on the current map, including those
    /// currently in view. No monster or loose item is stored in memory.
    pub fn known_tiles(&self) -> usize {
        self.senses.as_ref().map_or(0, |s| s.here.memory.len())
    }

    pub fn light_on(&self) -> bool {
        self.senses.as_ref().is_some_and(|s| s.light_on)
    }

    /// Whether a light that the survivor has with them is on.
    pub fn carries_light(&self) -> bool {
        self.light_on() || self.tool_lights().0 > 0
    }

    /// Whether the survivor has the lamp that the valley supplies.
    pub fn has_lamp(&self) -> bool {
        self.senses.as_ref().is_some_and(|s| s.lamp)
    }

    /// Start without the lamp of the valley, as in BN.
    pub fn withhold_lamp(&mut self) -> Result<()> {
        ensure!(self.elapsed_moves == 0, "start already played");
        let s = self.senses.as_mut().context("no senses")?;
        s.lamp = false;
        s.battery_moves = 0;
        Ok(())
    }

    /// Remaining portable light runtime, rounded up to whole seconds.
    pub fn lamp_seconds(&self) -> u32 {
        self.senses
            .as_ref()
            .map_or(0, |s| s.battery_moves.div_ceil(MOVES_PER_TURN))
    }

    /// The supplied lamp uses its own reserve. An explicit attempt to turn
    /// an exhausted lamp back on draws from one compatible carried light cell.
    pub(super) fn toggle_light(&mut self) -> Result<Outcome, Outcome> {
        let s = self.senses.as_ref().filter(|s| s.lamp);
        let s = s.ok_or(Outcome::Blocked)?;
        let mut reserve = s.battery_moves;
        if reserve == 0 {
            let cell = self
                .instances()
                .find(|it| {
                    it.position.is_none()
                        && matches!(
                            self.item_id(it.kind),
                            "light_battery_cell"
                                | "light_minus_battery_cell"
                                | "light_disposable_cell"
                        )
                        && self.battery(it.id).is_some_and(|b| b.charges > 0)
                })
                .ok_or(Outcome::BatteryEmpty)?;
            let Outcome::Discharged(units) =
                self.change_battery(cell.id, LAMP_CAPACITY / CHARGE, false)?
            else {
                unreachable!("discharge returns the spent charges")
            };
            reserve = units * CHARGE;
        }
        let s = self.senses.as_mut().expect("senses enabled");
        s.light_on = !s.light_on;
        s.battery_moves = reserve;
        let light_on = s.light_on;
        self.bump_sight_epoch();
        Ok(if light_on {
            Outcome::LightOn
        } else {
            Outcome::LightOff
        })
    }

    pub(super) fn spend_lamp_power(&mut self, elapsed: u32) {
        let mut turned_off = false;
        if let Some(s) = &mut self.senses {
            if s.light_on {
                s.battery_moves = s.battery_moves.saturating_sub(elapsed);
                s.light_on = s.battery_moves > 0;
                turned_off = !s.light_on;
            }
        }
        if turned_off {
            self.bump_sight_epoch();
        }
    }

    /// Unobstructed ambient light. The BN equinox daylight baseline is 100.
    pub fn ambient_light(&self) -> u8 {
        if self.senses_enabled() && self.elevation() < 0 {
            return 0;
        }
        self.daylight()
    }

    fn daylight(&self) -> u8 {
        self.sky_light().max(1.) as u8
    }

    /// BN `natural_light_level` above ground, before it is cut for sight.
    pub(in crate::world) fn sky_light(&self) -> f32 {
        self.senses.as_ref().map_or(100., |s| {
            let sky = s.calendar.at(self.elapsed_moves).light;
            let sky = self.lightning_glow().map_or(sky, |glow| sky.max(glow));
            let light = sky + self.weather().map_or(0., |w| f32::from(w.light_modifier));
            self.event_light(light)
        })
    }

    /// True when the player's square receives sky light and the calendar's
    /// solar light curve changes before the next minute boundary (dawn/dusk).
    pub(super) fn sky_light_ramps_this_minute(&self) -> bool {
        if self.elevation() < 0 || self.map.at(self.player).is_none() {
            return false;
        }
        let Some(s) = &self.senses else {
            return false;
        };
        let light = s.lights[index(&self.map, self.player) as usize];
        if light.sky == 0 && light.spread == 0 {
            return false;
        }
        let minute = 60 * u64::from(MOVES_PER_TURN);
        let next_min = (self.elapsed_moves / minute + 1) * minute;
        s.calendar.at(self.elapsed_moves).light.to_bits() != s.calendar.at(next_min).light.to_bits()
    }

    pub fn light_at(&self, p: Point) -> u8 {
        if self.map.at(p).is_none() {
            return 0;
        }
        let pass = self.sight_pass();
        self.light_at_with(&pass, p)
    }

    /// The light that the look window names (`map::ambient_light_at`). BN
    /// spreads daylight through clear squares only (`lm_daylight_diffuse`), so
    /// a drawn curtain or a wall below a roof stays as dark as the room. The
    /// rules keep reading `light_at`.
    pub fn ambient_light_at(&self, p: Point) -> u8 {
        let Some(s) = self.senses.as_ref().filter(|_| self.map.at(p).is_some()) else {
            return self.light_at(p);
        };
        if self.casts_light() {
            let pass = self.sight_pass();
            return pass.light.as_ref().map_or(0, |light| pass.face(light, p));
        }
        let cell = s.lights[index(&self.map, p) as usize];
        if cell.transparent || cell.exposed {
            return self.light_at(p);
        }
        s.light_beside(
            0,
            &self.map,
            p,
            self.environment.as_ref(),
            self.fleet.as_ref().map(|f| &f.sight),
            &self.sight_pass(),
        )
    }

    pub(in crate::world) fn light_at_with(&self, pass: &SightPass, p: Point) -> u8 {
        if self.map.at(p).is_none() {
            return 0;
        }
        if self.debug_clairvoyance()
            || (pass.clairvoyance > 0 && pass.shape.between(pass.player, p) <= pass.clairvoyance)
        {
            return 100;
        }
        self.senses.as_ref().map_or(100, |s| {
            s.light_with(
                &self.map,
                p,
                self.environment.as_ref(),
                self.fleet.as_ref().map(|f| &f.sight),
                pass,
            )
        })
    }

    /// Whether BN draws a visible square at `lit_level::LOW`. Light has to
    /// exceed `LIGHT_AMBIENT_LIT` to show colors, and only the face of a wall
    /// that the survivor sees can reflect it.
    pub(in crate::world) fn dim_with(&self, pass: &SightPass, p: Point) -> bool {
        if self.debug_clairvoyance() {
            return false;
        }
        let Some(s) = &self.senses else {
            return false;
        };
        let gap = f32::from(pass.shape.between(pass.player, p))
            * self.weather().map_or(1., |w| w.sight_penalty);
        let lit = |q| pass.reach.colors(self.light_at_with(pass, q), gap);
        let open = |q| s.lights[index(&self.map, q) as usize].transparent;
        let Some(cell) = self.map.at(p) else {
            return false;
        };
        // A lamp is `lit_level::BRIGHT` however weak it is, and only a face
        // that the survivor sees shows its light.
        let eyes = matches!(pass.reach, Reach::Eyes { .. });
        let furniture = cell.furniture.map_or(0, |f| f.light_emitted);
        if eyes && furniture.max(cell.terrain.light_emitted) > 0 {
            return false;
        }
        if let Some(light) = &pass.light {
            let apparent = pass.apparent(light, p);
            return !apparent.is_some_and(|a| a > reach::AMBIENT_LIT);
        }
        if open(p) {
            return !lit(p);
        }
        let dx = i32::from(pass.player.x) - i32::from(p.x);
        let dy = i32::from(pass.player.y) - i32::from(p.y);
        !square(&self.map, p, 1).any(|q| {
            let facing =
                (i32::from(q.x) - i32::from(p.x)) * dx + (i32::from(q.y) - i32::from(p.y)) * dy;
            facing >= 0 && open(q) && lit(q) && (!eyes || s.unobstructed(&self.map, pass.player, q))
        })
    }

    pub fn can_see(&self, p: Point) -> bool {
        let pass = self.sight_pass();
        self.can_see_with(&pass, p)
    }

    /// Build a reusable read-only visibility snapshot for batch `can_see`
    /// queries against an unchanged [`World`] (#445).
    pub fn sight_view(&self) -> SightView<'_, '_> {
        SightView {
            world: self,
            pass: self.sight_pass(),
        }
    }

    pub(in crate::world) fn can_see_with(&self, pass: &SightPass, p: Point) -> bool {
        if self.debug_clairvoyance() {
            return self.map.at(p).is_some();
        }
        if let Some(view) = &pass.neighbor_view {
            return self.map.at(p).is_some() && view.get(p.x, p.y);
        }
        if let Some(edge) = &self.zones.edge {
            let (dx, dy) = self.melee_delta(p);
            let distance = i32::from(
                pass.shape
                    .length(dx.unsigned_abs() as u16, dy.unsigned_abs() as u16),
            );
            return distance <= i32::from(pass.max_range())
                && (distance == 1 || edge.visible.as_ref().is_some_and(|grid| grid.get(p.x, p.y)));
        }
        if pass.blindfold && p != pass.player {
            return false;
        }
        if pass.clairvoyance > 0
            && pass.shape.between(pass.player, p) <= pass.clairvoyance
            && self.map.at(p).is_some()
        {
            return true;
        }
        if pass.shell && pass.shape.between(pass.player, p) > 2
            || pass
                .limit
                .is_some_and(|limit| pass.shape.between(pass.player, p) > limit)
        {
            return false;
        }
        self.senses.as_ref().map_or_else(
            || {
                (!pass.sight.blinded || distance(pass.player, p) <= 1)
                    && self.sees(pass.player, p)
                    && self
                        .environment
                        .as_ref()
                        .map_or(true, |e| e.unobscured(&self.map, pass.player, p))
            },
            |s| {
                s.visible_with(
                    &self.map,
                    p,
                    self.environment.as_ref(),
                    self.fleet.as_ref().map(|f| &f.sight),
                    pass,
                )
            },
        )
    }

    /// Only the terrain or furniture glyph is remembered. A creature, item
    /// or projectile on this square never becomes part of map memory.
    pub fn remembered(&self, p: Point) -> Option<char> {
        self.map.at(p)?;
        self.senses
            .as_ref()?
            .here
            .memory
            .get(&index(&self.map, p))
            .copied()
    }

    /// Record a surveyed tile's terrain glyph in map memory (for GPS,
    /// prospecting picks, and sonar scans). Returns `true` if newly added.
    pub(in crate::world) fn reveal_tile(&mut self, p: Point) -> bool {
        let Some(cell) = self.map.at(p) else {
            return false;
        };
        let Some(s) = &mut self.senses else {
            return false;
        };
        let i = index(&self.map, p);
        let symbol = cell
            .furniture
            .map(|f| f.symbol)
            .or_else(|| self.map.terrain_symbol(p))
            .unwrap_or(cell.terrain.symbol);
        let added = !s.here.memory.contains_key(&i);
        let kind = s.kind(cell, 0);
        s.here.learn(i, symbol, kind);
        if (i as usize) < s.recorded.len() {
            s.recorded[i as usize] = true;
        }
        added
    }

    pub fn visibility(&self, p: Point) -> Visibility {
        if self.can_see(p) {
            Visibility::Visible
        } else if self.remembered(p).is_some() {
            Visibility::Remembered
        } else {
            Visibility::Unseen
        }
    }

    pub fn sound_at(&self, p: Point) -> u8 {
        let sound = self
            .senses
            .as_ref()
            .and_then(|s| s.heard(p, self.elapsed_moves))
            .map_or(0, |(v, _)| {
                if p != self.player {
                    v
                } else {
                    self.own_ears(v)
                }
            });
        // A footfall already went through the survivor's ears.
        if p == self.player {
            sound.max(self.loudest_footfall())
        } else {
            sound
        }
    }

    fn scaled_scent(&self, raw: u8) -> u8 {
        #[cfg(feature = "lua")]
        if let Some(modifier) = self
            .selected_rpg_mutations()
            .find_map(|m| m.selection.scent_modifier)
        {
            return (f32::from(raw) * modifier) as u8;
        }
        raw
    }
    pub fn scent_at(&self, p: Point) -> u8 {
        self.senses
            .as_ref()
            .map_or(0, |s| self.scaled_scent(s.smell(p, self.elapsed_moves)))
    }

    /// Seed an imported ground scent value on `p` so chasing reads its
    /// remaining strength and it decays to zero over time.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::world) fn seed_scent(&mut self, p: Point, strength: u8) {
        if !self.in_wave(super::gates::B_MAP_RECORDS) || strength == 0 {
            return;
        }
        let now = self.elapsed_moves;
        if let Some(senses) = self.senses.as_mut() {
            senses.old_scent = Arc::new(Signal::Scent.spread(&self.map, [(p, strength)]));
            senses.scent_at = now;
        }
    }

    /// Introduce a noise at its true source. Hearing monsters investigate
    /// that point even if the survivor is somewhere else.
    pub fn emit_sound(&mut self, p: Point, volume: u8) -> Result<()> {
        ensure!(
            self.senses_enabled() && self.map.at(p).is_some() && volume > 0,
            "invalid sound"
        );
        self.noise(p, volume, self.elapsed_moves);
        Ok(())
    }

    /// The noises that began in this span of moves and reached the square.
    pub(in crate::world) fn has_sounds(&self) -> bool {
        self.senses
            .as_ref()
            .is_some_and(|s| !s.here.sounds.is_empty())
    }

    /// The volume of the last action as BN shows it: the loudest noise since
    /// `since` at the ears of the survivor, or what always surrounds them.
    pub fn sound_level(&self, since: u64) -> hearing::SoundLevel {
        let weather = self.environment.as_ref().and_then(|e| e.current.as_ref());
        let muffled = weather.map_or(0, |w| i32::from(w.sound_attenuation));
        let above = AMBIENT_ABOVE
            + if self.map.outdoors(self.player) {
                muffled + weather.map_or(0, |w| hearing::wind_noise(w.wind_kmh))
            } else {
                2 * muffled
            };
        let around = if self.map.elevation() < 0 {
            AMBIENT_BELOW
        } else {
            above
        };
        let now = self.elapsed_moves;
        // Weather was taken off a noise at its source. BN compares the whole
        // noise with the weather instead.
        let heard = self
            .heard_between(self.player, since, now)
            .iter()
            .map(|h| self.own_ears(h.volume))
            .chain((since < now).then(|| self.loudest_footfall()))
            .chain(
                self.senses
                    .as_ref()
                    .filter(|_| self.in_wave(super::gates::SM_ACTION_SOUND))
                    .and_then(|s| s.action_sound)
                    .filter(|&(at, _)| at >= since && at < now)
                    .map(|(_, volume)| self.own_ears(volume)),
            )
            .filter(|&volume| volume > 0)
            .map(|volume| i32::from(volume) + muffled)
            .max();
        hearing::SoundLevel {
            decibels: heard.map_or(around, |volume| volume.max(around)),
            ambient: above,
        }
    }

    fn own_ears(&self, volume: u8) -> u8 {
        if self.keen_senses() {
            self.heard_volume(volume)
        } else {
            (f32::from(volume) * self.mutation_modifiers().hearing_modifier) as u8
        }
    }

    pub(super) fn heard_between(&self, p: Point, from: u64, to: u64) -> Vec<Heard> {
        let Some(s) = &self.senses else {
            return Vec::new();
        };
        s.here
            .sounds
            .iter()
            .filter(|n| n.at >= from && n.at < to)
            .filter_map(|n| {
                Some(Heard {
                    volume: *n.field.get(&p)?,
                    emitted: n.volume,
                    maker: n.maker.clone(),
                })
            })
            .collect()
    }

    fn weather_sound_attenuation(&self) -> u8 {
        self.environment
            .as_ref()
            .and_then(|e| e.current.as_ref())
            .map_or(0, |w| w.sound_attenuation)
    }

    /// Heard volume of the sound emitted at `origin` with `volume` and `at`,
    /// as perceived at `target`, ignoring unrelated noises and footsteps.
    pub(in crate::world) fn noise_volume_from(
        &self,
        origin: Point,
        target: Point,
        volume: u8,
        at: u64,
    ) -> u8 {
        if self.silenced() {
            return 0;
        }
        let Some(senses) = self.senses.as_ref() else {
            return volume;
        };
        let volume = volume.saturating_sub(self.weather_sound_attenuation());
        if volume == 0 {
            return 0;
        }
        let raw = senses
            .here
            .sounds
            .iter()
            .filter(|n| n.at == at && n.position == origin && n.volume == volume)
            .filter_map(|n| n.field.get(&target).copied())
            .max()
            .unwrap_or(0);
        if target != self.player {
            raw
        } else if self.keen_senses() {
            self.heard_volume(raw)
        } else {
            (f32::from(raw) * self.mutation_modifiers().hearing_modifier) as u8
        }
    }

    pub(in crate::world) fn noise(&mut self, position: Point, volume: u8, at: u64) {
        self.noises(position, volume, at, 1);
    }

    /// Equal noises of one moment, such as the shots of a burst. The world
    /// hears them as one. The ears take each of them.
    fn noises(&mut self, position: Point, volume: u8, at: u64, count: u16) {
        self.record_noise(position, volume, at, count, None);
    }

    /// A noise that a monster of this kind made, for the mood of those that
    /// hear it.
    pub(super) fn monster_noise(
        &mut self,
        kind: crate::ZombieKind<'_>,
        position: Point,
        volume: u8,
        at: u64,
    ) {
        let maker = self
            .mood_enabled()
            .then(|| self.monster_definition(kind))
            .flatten()
            .map(|d| d.default_faction.clone());
        self.record_noise(position, volume, at, 1, maker);
    }

    fn sound_overlay_and_epoch(&self) -> (Option<field::SoundOverlay>, Option<u64>) {
        if !self.in_wave(super::gates::MONSTER_SHIPBOARD) {
            return (None, None);
        }
        let overlay = field::SoundOverlay::from_tiles(self.vehicle_sound_tiles());
        (overlay, Some(self.map_topology_epoch()))
    }

    pub(in crate::world) fn hears_loud_sound(&self, p: Point, now: u64, threshold: u8) -> bool {
        self.senses
            .as_ref()
            .and_then(|s| s.heard(p, now))
            .is_some_and(|(v, _)| v >= threshold)
    }

    pub(in crate::world) fn refresh_stale_sounds(&mut self, now: u64) {
        if !self.in_wave(super::gates::MONSTER_SHIPBOARD) {
            return;
        }
        let topo = self.map_topology_epoch();
        if self
            .senses
            .as_ref()
            .is_some_and(|s| !s.here.sounds.is_empty() && s.sound_topology != Some(topo))
        {
            self.rebuild_sounds(now);
        }
    }

    fn rebuild_sounds(&mut self, now: u64) {
        let (overlay, topo) = self.sound_overlay_and_epoch();
        let Some(s) = &mut self.senses else { return };
        s.sound_topology = topo;
        s.here
            .sounds
            .retain(|n| now.saturating_sub(n.at) < ACOUSTIC_WINDOW);
        for n in &mut s.here.sounds {
            n.field = Arc::new(Signal::Sound.spread_with_loss(
                &self.map,
                [(n.position, n.volume)],
                overlay.as_ref(),
            ));
        }
    }

    fn record_noise(
        &mut self,
        position: Point,
        volume: u8,
        at: u64,
        count: u16,
        maker: Option<String>,
    ) {
        if self.silenced() {
            return;
        }
        let attenuation = self.weather_sound_attenuation();
        let volume = volume.saturating_sub(attenuation);
        if volume == 0 || self.senses.is_none() {
            return;
        }
        self.refresh_stale_sounds(at);
        let (overlay, _) = self.sound_overlay_and_epoch();
        let field = Arc::new(Signal::Sound.spread_with_loss(
            &self.map,
            [(position, volume)],
            overlay.as_ref(),
        ));
        let noise = Noise {
            position,
            volume,
            at,
            maker,
            field,
        };
        if let Some(edge) = self.zones.edge.as_ref() {
            let projected = edge.project(position);
            self.edge_noise(noise, projected, count, attenuation);
        } else {
            self.local_noise(noise, count, attenuation, true);
        }
    }

    /// Keep the actual source on its own map. A survivor on the opposite
    /// bank hears the signal where it crosses the boundary. A saved trace
    /// stores the origin and intensity so it can rebuild the same field.
    fn edge_noise(&mut self, noise: Noise, projected: [i32; 2], count: u16, attenuation: u8) {
        let zone = self.active_zone().to_owned();
        let Some(s) = &mut self.senses else { return };
        let Noise {
            position,
            volume,
            at,
            maker,
            field,
        } = noise;
        Arc::make_mut(s.parked.entry(zone).or_default()).record(Noise {
            position,
            volume,
            at,
            maker: maker.clone(),
            field: Arc::default(),
        });
        if volume >= 110 {
            self.signal_hordes(position, volume, at);
        }
        if volume >= 95 && self.advanced_tactics_enabled() {
            self.rally_packs(position, at, |p| field.get(&p).copied().unwrap_or(0));
        }
        self.wake_sleepers_by_noise(|p| field.get(&p).copied().unwrap_or(0), at);
        self.with_survivor_area(|world| {
            let [x, y] = projected;
            let entry = Point {
                x: x.clamp(0, i32::from(world.map.width() - 1)) as u16,
                y: y.clamp(0, i32::from(world.map.height() - 1)) as u16,
            };
            let dx = i32::from(entry.x) - x;
            let dy = i32::from(entry.y) - y;
            let exit = Point {
                x: (i32::from(position.x) + dx - dx.signum()) as u16,
                y: (i32::from(position.y) + dy - dy.signum()) as u16,
            };
            let cost = field::sound_obstacle(world.map.at(entry).expect("clamped entry"))
                + if dx != 0 && dy != 0 { 4 } else { 3 };
            let volume = field.get(&exit).copied().unwrap_or(0).saturating_sub(cost);
            if volume > 0 {
                let (overlay, _) = world.sound_overlay_and_epoch();
                let field = Arc::new(Signal::Sound.spread_with_loss(
                    &world.map,
                    [(entry, volume)],
                    overlay.as_ref(),
                ));
                let crossing = Noise {
                    position: entry,
                    volume,
                    at,
                    maker,
                    field,
                };
                world.local_noise(crossing, count, attenuation, false);
            }
        });
    }

    pub(super) fn begin_action_sound(&mut self) {
        if self.in_wave(super::gates::SM_ACTION_SOUND) {
            if let Some(s) = &mut self.senses {
                s.action_sound = None;
            }
        }
    }

    fn local_noise(&mut self, noise: Noise, count: u16, attenuation: u8, original: bool) {
        let keep_action = self.in_wave(super::gates::SM_ACTION_SOUND);
        let Some(s) = &mut self.senses else { return };
        let Noise {
            position,
            volume,
            at,
            maker,
            field,
        } = noise;
        let earlier = s.here.sounds.iter().filter(|n| n.at == at).count();
        let arrived = field.get(&self.player).copied();
        let bedside = arrived.unwrap_or(0);
        if keep_action {
            if let Some(v) = arrived.filter(|&v| v > 0) {
                if s.action_sound.map_or(true, |(_, prev)| v >= prev) {
                    s.action_sound = Some((at, v));
                }
            }
        }
        s.here.record(Noise {
            position,
            volume,
            at,
            maker: maker.clone(),
            field: Arc::clone(&field),
        });
        let layered = s.layered;
        self.bump_sound_epoch();
        if layered && volume > passages::STAIR_LOSS {
            self.pass_sound(&field, at, maker.as_deref());
        }
        if original && volume >= 110 {
            self.signal_hordes(position, volume, at);
        }
        if volume >= 95 && self.advanced_tactics_enabled() {
            self.rally_packs(position, at, |p| field.get(&p).copied().unwrap_or(0));
        }
        if let Some(arrived) = arrived {
            // The weather does not protect the ears.
            self.ring_ears(arrived.saturating_add(attenuation), at, count, earlier);
        }
        self.noise_at_bed(bedside, at);
        self.wake_sleepers_by_noise(|p| field.get(&p).copied().unwrap_or(0), at);
    }

    pub(super) fn leave_scent(&mut self) {
        if let Some(s) = &mut self.senses {
            s.here
                .trail
                .insert(index(&self.map, self.player), self.elapsed_moves);
        }
    }

    /// Riding moves the survivor without generating footstep noise or
    /// walking fatigue. A zone transition already rebuilds the new field.
    pub(super) fn rider_scent(&mut self, departure: Point) {
        if let Some(s) = &mut self.senses {
            s.here
                .trail
                .insert(index(&self.map, departure), self.elapsed_moves);
            s.update_trail(&self.map, self.player, self.elapsed_moves);
        }
    }

    pub(super) fn action_stimulus(&mut self, result: Outcome) {
        let now = self.elapsed_moves;
        let mut source = self.player;
        let mut shots = 1;
        let shot = (result == Outcome::Fired && self.keen_senses()).then(|| self.shot_volume());
        let (overlay, topo) = if matches!(result, Outcome::Opened | Outcome::Closed) {
            self.sound_overlay_and_epoch()
        } else {
            (None, None)
        };
        let Some(s) = &mut self.senses else { return };
        let volume = match result {
            Outcome::Moved => {
                s.update_trail(&self.map, self.player, now);
                if self.running {
                    70
                } else {
                    self.posture().footsteps()
                }
            }
            Outcome::Opened | Outcome::Closed => {
                let mut changed = Vec::new();
                let mut emitter_changed = false;
                // A passable curtain can also open under the survivor.
                for p in square(&self.map, self.player, 1) {
                    let Some(cell) = self.map.at(p) else { continue };
                    if s.emitter_changed(&self.map, p) {
                        emitter_changed = true;
                        break;
                    }
                    let idx = index(&self.map, p) as usize;
                    if s.lights.get(idx).is_some_and(|l| {
                        l.transparent != cell.transparent()
                            || l.exposed != s.optics.exposed(&self.map, p)
                    }) {
                        changed.push(p);
                    }
                }
                if emitter_changed {
                    s.rebuild_with_overlay(&self.map, self.player, now, overlay.as_ref(), topo);
                } else if changed.is_empty() {
                    s.observed = None;
                    s.fov_unrecorded = None;
                    s.spill_at = None;
                    s.recorded.fill(false);
                    s.update_trail(&self.map, self.player, now);
                    s.here
                        .sounds
                        .retain(|n| now.saturating_sub(n.at) < ACOUSTIC_WINDOW);
                    for n in &mut s.here.sounds {
                        n.field = Arc::new(Signal::Sound.spread_with_loss(
                            &self.map,
                            [(n.position, n.volume)],
                            overlay.as_ref(),
                        ));
                    }
                    s.sound_topology = topo;
                } else {
                    for door in changed {
                        s.update_door_with_overlay(
                            &self.map,
                            door,
                            self.player,
                            now,
                            overlay.as_ref(),
                            topo,
                        );
                    }
                }
                65
            }
            Outcome::Hit | Outcome::Killed | Outcome::Missed => 75,
            Outcome::Shouted => self.shout_volume(),
            Outcome::Fired if shot.is_some() => {
                let (volume, fired) = shot.unwrap_or_default();
                shots = fired;
                volume
            }
            Outcome::Fired => self
                .weapon_instance()
                .and_then(|id| self.fitted_gun_stats(id))
                .map_or(130, |gun| {
                    let base: i32 = if gun.str_draw { 45 } else { 130 };
                    base.saturating_add(gun.mounts.loudness).clamp(0, 255) as u8
                }),
            Outcome::Thrown => {
                let Some(report) = self.ranged_report() else {
                    return;
                };
                source = report.impact;
                55
            }
            _ => return,
        };
        let buffs = self.current_bonuses();
        if (result == Outcome::Moved && buffs.stealthy)
            || (matches!(result, Outcome::Hit | Outcome::Killed | Outcome::Missed) && buffs.quiet)
        {
            return;
        }
        let volume = if result == Outcome::Moved {
            let Some(volume) = self.artifact_step(volume, now) else {
                return;
            };
            let extra: i32 = self
                .installed_bionics()
                .map(|(b, _)| i32::from(b.noise))
                .sum();
            ((f32::from(volume) * self.mutation_effects().noise_modifier) + extra as f32).max(0.)
                as u8
        } else {
            volume
        };
        self.noises(source, volume, now, shots);
    }

    /// The loudness of the shots just fired and their number.
    fn shot_volume(&self) -> (u8, u16) {
        let report = self.ranged_report();
        let fired = report.and_then(|r| r.burst.as_ref()).map_or(1, |b| b.fired);
        let ammo = report.and_then(|r| {
            let data = self.map.catalog();
            data.ammo_stats(data.item_kind(&r.projectile)?)
        });
        let volume = self
            .firing_weapon_id()
            .and_then(|id| self.firing_gun(id))
            .map_or(130, |gun| gun.volume(ammo));
        (volume, fired.max(1))
    }

    /// `avatar::clear_memorized_overlay`: what stood here went away in the
    /// hands of the survivor, who knows that.
    pub(in crate::world) fn forget_tile(&mut self, p: Point) {
        let i = index(&self.map, p);
        if let Some(s) = &mut self.senses {
            s.here.forget(i);
            if let Some(recorded) = s.recorded.get_mut(i as usize) {
                *recorded = false;
            }
        }
    }

    /// Take a changed tile into account before the survivor looks around from
    /// another square.
    pub(in crate::world) fn rebuild_senses(&mut self) {
        self.invalidate_visibility();
        let (overlay, topo) = self.sound_overlay_and_epoch();
        if let Some(s) = &mut self.senses {
            s.rebuild_with_overlay(
                &self.map,
                self.player,
                self.elapsed_moves,
                overlay.as_ref(),
                topo,
            );
            self.bump_sight_epoch();
        }
    }

    pub(super) fn refresh_senses(&mut self) {
        // The light grid, scent and active sound paths still belong to the
        // survivor's map, even if an adjacent blast has destroyed a wall.
        if self.zones.edge.is_some() {
            self.invalidate_visibility();
            return;
        }
        let (overlay, topo) = self.sound_overlay_and_epoch();
        if let Some(s) = &mut self.senses {
            s.rebuild_with_overlay(
                &self.map,
                self.player,
                self.elapsed_moves,
                overlay.as_ref(),
                topo,
            );
            self.bump_sight_epoch();
            self.observe();
        }
    }

    pub(super) fn refresh_door_senses(&mut self, door: Point) {
        if self.zones.edge.is_some() {
            self.invalidate_visibility();
            return;
        }
        let (overlay, topo) = self.sound_overlay_and_epoch();
        if let Some(s) = &mut self.senses {
            s.update_door_with_overlay(
                &self.map,
                door,
                self.player,
                self.elapsed_moves,
                overlay.as_ref(),
                topo,
            );
            self.bump_sight_epoch();
            self.observe();
        }
    }

    pub(in crate::world) fn register_bare_senses(&mut self, id: &str) {
        if let Some(s) = &mut self.senses {
            s.parked.entry(id.to_owned()).or_default();
        }
    }

    /// Forget memorized overlay on an area that the survivor is not in.
    pub(in crate::world) fn forget_parked_tile(&mut self, zone: &str, square: u32) {
        if let Some(trace) = self.senses.as_mut().and_then(|s| s.parked.get_mut(zone)) {
            std::sync::Arc::make_mut(trace).forget(square);
        }
    }

    /// Whether a flight of stairs or a ramp that somebody took leads here.
    pub(in crate::world) fn passage_from(&self, id: &str) -> bool {
        self.senses
            .as_ref()
            .is_some_and(|s| s.passages.iter().any(|p| p.leads_to(id)))
    }

    pub(in crate::world) fn forget_senses(&mut self, id: &str) {
        if let Some(s) = &mut self.senses {
            s.parked.remove(id);
        }
        self.prune_orphaned_scouted();
    }

    pub(super) fn change_senses_zone(&mut self, old: &str, new: &str) {
        let (overlay, topo) = self.sound_overlay_and_epoch();
        let Some(s) = &mut self.senses else { return };
        let mut past = std::mem::take(&mut s.here);
        for n in &mut past.sounds {
            n.field = Arc::default();
        }
        s.parked.insert(old.to_owned(), Arc::new(past));
        if let Some(previous) = s.parked.remove(new) {
            s.here = Arc::try_unwrap(previous).unwrap_or_else(|shared| (*shared).clone());
        }
        s.rebuild_with_overlay(
            &self.map,
            self.player,
            self.elapsed_moves,
            overlay.as_ref(),
            topo,
        );
        self.bump_sight_epoch();
        self.observe();
    }

    /// Swap the live sense trace with a parked floor's trace without rebuilding
    /// visibility yet. Used when driving from an upper deck crosses a floor or
    /// region border.
    pub(in crate::world) fn swap_parked_senses(&mut self, next: &str, home: &str) {
        let Some(s) = &mut self.senses else { return };
        let mut past = std::mem::take(&mut s.here);
        for n in &mut past.sounds {
            n.field = Arc::default();
        }
        s.parked.insert(home.to_owned(), Arc::new(past));
        if let Some(previous) = s.parked.remove(next) {
            s.here = Arc::try_unwrap(previous).unwrap_or_else(|shared| (*shared).clone());
        }
    }

    /// A day-long wait should see the same daylight as shorter waits. Hour
    /// boundaries include full daylight even on the shortest winter day.
    pub(super) fn until_light_tick(&self, moves: u32) -> u32 {
        let Some(s) = &self.senses else { return moves };
        // If a lamp runs out later in a long wait, remember what became
        // visible as soon as the imported blindness expired.
        let blind = self.native_blind_moves().max(self.dazzled_moves());
        let moves = if blind > 0 {
            u64::from(moves).min(blind) as u32
        } else {
            moves
        };
        let moves = if s.light_on {
            moves.min(s.battery_moves)
        } else {
            moves
        };
        if u64::from(moves) <= SECOND - self.elapsed_moves % SECOND {
            return moves;
        }
        let until = s.calendar.next_tick(self.elapsed_moves, 3600);
        until.map_or(moves, |tick| {
            (tick - self.elapsed_moves).min(u64::from(moves)) as u32
        })
    }

    pub(super) fn initialize_sky(&mut self) {
        if let Some(s) = &mut self.senses {
            s.here.memory.clear();
            s.here.kinds = Kinds::default();
            s.recorded.fill(false);
            s.fov_unrecorded = None;
            s.observed = None;
        }
        self.bump_sight_epoch();
        self.observe();
    }
    pub(in crate::world) fn invalidate_visibility(&mut self) {
        self.bump_sight_epoch();
        if let Some(s) = &mut self.senses {
            s.observed = None;
        }
    }

    /// Record a map tile's terrain/furniture symbol into map memory without
    /// requiring line of sight. Returns `true` when the tile was newly learned.
    pub(in crate::world) fn remember_tile(&mut self, p: Point) -> bool {
        let Some(cell) = self.map.at(p) else {
            return false;
        };
        let Some(symbol) = cell
            .furniture
            .map(|f| f.symbol)
            .or_else(|| self.map.terrain_symbol(p))
        else {
            return false;
        };
        let Some(s) = &mut self.senses else {
            return false;
        };
        let i = index(&self.map, p);
        if s.recorded[i as usize] {
            return false;
        }
        let kind = s.kind(cell, 0);
        s.here.learn(i, symbol, kind);
        s.recorded[i as usize] = true;
        true
    }

    pub(in crate::world) fn observe(&mut self) {
        self.observe_inner(true);
    }

    /// Rebuild transient sight caches during snapshot restore without mutating
    /// persisted vehicle memory that was absent from the loaded snapshot.
    pub(in crate::world) fn observe_without_vehicles(&mut self) {
        self.observe_inner(false);
    }

    fn observe_inner(&mut self, update_vehicles: bool) {
        // The adjacent map's reserved return square is not an observer.
        // The action will refresh the real sight after restoring the map.
        if self.senses.is_none() || self.zones.edge.is_some() {
            return;
        }
        self.fit_sight_shape();
        self.refresh_stale_sounds(self.elapsed_moves);
        self.update_passage_light();
        self.update_edge_light();
        self.refresh_scent();
        let Some(s) = &mut self.senses else { return };
        let life = s.trail_life;
        s.here
            .sounds
            .retain(|n| self.elapsed_moves.saturating_sub(n.at) < ACOUSTIC_WINDOW);
        s.here
            .trail
            .retain(|_, at| age(self.elapsed_moves, *at) < life);
        if self.needs.as_ref().is_some_and(|n| n.sleeping) {
            return;
        }
        // A closed ocular implant limits sight to the occupied square.
        // Do not cache a normal field of view when crossing or restoring
        // an area blindfolded. Opening the implant will observe it afresh.
        if self.scenario_origin().is_some() && self.bionic_active("bio_blindfold") {
            self.remember_tile(self.player);
            return;
        }
        let Some(s) = &self.senses else { return };
        if !self.casts_light()
            && self.zones.parked.is_empty()
            && s.fov_unrecorded
                .as_ref()
                .is_some_and(|(p, r, u)| *p == self.player && *r == VIEW && u.is_empty())
        {
            if update_vehicles {
                self.update_vehicle_memory(None);
            }
            return;
        }
        let mut pass = self.sight_pass();
        pass.blindfold = false;
        let Some(s) = &mut self.senses else { return };
        let key = Some((
            self.player,
            s.light_on,
            (pass.sky, pass.sun_up),
            pass.sight.blinded,
            pass.limit,
            pass.reach,
            pass.sight.passive.clone(),
            pass.light.as_ref().map_or(0, |light| light.id),
        ));
        if s.observed == key {
            if update_vehicles {
                self.update_vehicle_memory(Some(&pass));
            }
            return;
        }
        s.observed = key;
        let vis_radius = VIEW
            .min(pass.limit.unwrap_or(VIEW))
            .min(if pass.shell { 2 } else { VIEW })
            .min(if pass.sight.blinded { 1 } else { VIEW });
        let env = self.environment.as_ref();
        let fleet_sight = self.fleet.as_ref().map(|f| &f.sight);
        let mark_seen = |s: &mut Senses, p: Point| {
            let i = index(&self.map, p);
            if s.recorded[i as usize] || !s.visible_with(&self.map, p, env, fleet_sight, &pass) {
                return;
            }
            let cell = self.map.at(p).expect("visible tile");
            let symbol = cell
                .furniture
                .map(|f| f.symbol)
                .or_else(|| self.map.terrain_symbol(p))
                .expect("terrain");
            let near = s.here.kinds.at(i.saturating_sub(1));
            let kind = s.kind(cell, near);
            s.here.learn(i, symbol, kind);
            s.recorded[i as usize] = true;
        };
        if pass.light.is_some() {
            for p in square(&self.map, self.player, vis_radius) {
                mark_seen(s, p);
            }
        } else if let Some(opaque) = s.opaque.clone().filter(|o| {
            self.player.x < o.width
                && self.player.y < o.height
                && o.width == self.map.width()
                && o.height == self.map.height()
        }) {
            let cached = s.fov_unrecorded.take();
            if let Some((cp, cr, mut unrec)) =
                cached.filter(|(cp, cr, _)| *cp == self.player && vis_radius <= *cr)
            {
                for &p in &unrec {
                    if distance(self.player, p) <= vis_radius {
                        mark_seen(s, p);
                    }
                }
                unrec.retain(|&p| !s.recorded[index(&self.map, p) as usize]);
                s.fov_unrecorded = Some((cp, cr, unrec));
            } else {
                let mut unrec = Vec::new();
                thread_local! {
                    static VIS_BUF: std::cell::RefCell<Box<crt_kernel::BitGrid256>> =
                        std::cell::RefCell::new(Box::new(crt_kernel::BitGrid256::default()));
                }
                VIS_BUF.with(|buf| {
                    let mut vis = buf.borrow_mut();
                    vis.width = opaque.width;
                    vis.height = opaque.height;
                    crt_kernel::fov_bresenham_box(
                        &opaque,
                        [self.player.x, self.player.y],
                        vis_radius,
                        &mut vis,
                    );
                    for p in square(&self.map, self.player, vis_radius) {
                        if !vis.get(p.x, p.y) {
                            continue;
                        }
                        mark_seen(s, p);
                        if !s.recorded[index(&self.map, p) as usize] {
                            unrec.push(p);
                        }
                    }
                });
                s.fov_unrecorded = Some((self.player, vis_radius, unrec));
            }
        } else {
            for p in square(&self.map, self.player, vis_radius) {
                mark_seen(s, p);
            }
        }
        self.remember_openings();
        if update_vehicles {
            self.update_vehicle_memory(Some(&pass));
        }
    }

    /// Take the scent of the survivor again. BN forgets the old trail when
    /// the type of the scent changes.
    fn refresh_scent(&mut self) {
        let own = self.own_scent();
        let life = if self.keen_senses() {
            KEEN_TRAIL
        } else {
            SCENT
        };
        let Some(s) = &mut self.senses else { return };
        if s.own_scent == own && s.trail_life == life {
            return;
        }
        let masked = s.own_scent.masked && !own.masked;
        if s.own_scent.kind != own.kind {
            s.here.trail.clear();
        }
        s.own_scent = own;
        s.trail_life = life;
        s.update_trail(&self.map, self.player, self.elapsed_moves);
        if masked {
            self.note_use(crate::world::UseNote::OwnScent);
        }
    }

    /// Whether a monster of this type follows a scent of the survivor's type.
    fn smells_type(&self, def: Option<&crate::MonsterDefinition>) -> bool {
        let Some((def, s)) = def.zip(self.senses.as_ref()) else {
            return true;
        };
        let kind = &s.own_scent.kind;
        !def.scents_ignored.contains(kind)
            && (def.scents_tracked.contains(kind)
                || self
                    .map
                    .catalog()
                    .scent_types
                    .get(kind)
                    .is_some_and(|species| !species.is_disjoint(&def.species)))
    }

    pub(super) fn sees_survivor(&self, actor: &Monster<'_>, now: u64) -> bool {
        self.sees_survivor_with(actor, self.player, None, now)
    }

    pub(super) fn sees_survivor_at(
        &self,
        actor: &Monster<'_>,
        target: Point,
        pass: &SightPass,
        now: u64,
    ) -> bool {
        self.sees_survivor_with(actor, target, Some(pass), now)
    }

    fn sees_survivor_with(
        &self,
        actor: &Monster<'_>,
        target: Point,
        pass: Option<&SightPass>,
        now: u64,
    ) -> bool {
        if distance(actor.position, target) <= 1 {
            return true;
        }
        self.native_invisible_at(now) == 0
            && !self.has_spell_effect("invisibility")
            && !self.artifact_invisible()
            && !self.bionic_active("bio_cloak")
            && !self.effect_invisible()
            && self.sees_actor_with(actor, target, self.survivor_visibility(), pass, now)
    }

    /// What a resident sees: a neighbour always, else by the light on the
    /// square, as far as the weather and the view allow. A blinded one sees
    /// only neighbours.
    pub(super) fn resident_sees(&self, id: u32, target: Point) -> bool {
        let Some(npc) = self.npc(id) else {
            return false;
        };
        let pos = npc.position;
        let d = self.sight_shape().between(pos, target);
        if d <= 1 {
            return true;
        }
        if self.blind_resident(npc) || d > VIEW {
            return false;
        }
        let survivor = target == self.player;
        if survivor
            && (self.native_invisible_at(self.elapsed_moves) != 0
                || self.has_spell_effect("invisibility")
                || self.artifact_invisible()
                || self.bionic_active("bio_cloak")
                || self.effect_invisible())
        {
            return false;
        }
        let visibility = if survivor && self.rpg_traits_enabled() {
            self.survivor_visibility()
        } else {
            100
        };
        let penalty = self.weather().map_or(1., |w| w.sight_penalty);
        let max_range = u32::from(VIEW) * visibility / 100;
        if (d > 2 && f32::from(d) * penalty > max_range as f32)
            || !self.sees(pos, target)
            || !self
                .environment
                .as_ref()
                .map_or(true, |e| e.unobscured(&self.map, pos, target))
        {
            return false;
        }
        if d <= 2 {
            return true;
        }
        let pass = self.sight_pass();
        if self.lit_up(&pass, target) {
            return true;
        }
        let light = self.light_at_with(&pass, target).min(100);
        let range = u32::from(2 + u16::from(light) * (VIEW - 2) / 100) * visibility / 100;
        f32::from(d) * penalty <= range as f32
    }

    /// Use the light on the target square. Only the survivor has a
    /// posture or clothing modifier, and adjacent actors sense each other.
    pub(super) fn sees_actor_at(
        &self,
        actor: &Monster<'_>,
        target: Point,
        visibility: u32,
        now: u64,
    ) -> bool {
        self.sees_actor_with(actor, target, visibility, None, now)
    }

    fn sees_actor_with(
        &self,
        actor: &Monster<'_>,
        target: Point,
        visibility: u32,
        pass: Option<&SightPass>,
        now: u64,
    ) -> bool {
        let pos = actor.position;
        let d = self.sight_shape().between(pos, target);
        if d <= 1 {
            return true;
        }
        if actor.blinded(self.map.catalog())
            || actor.native_blind_moves(now) > 0
            || actor.sightless(now)
        {
            return false;
        }
        let Some(s) = &self.senses else {
            return u32::from(d) * 100 <= u32::from(actor.stats.vision_night) * visibility
                && actor
                    .definition
                    .map_or(true, |def| def.flags.contains("SEES"))
                && self.sees(pos, target);
        };
        let def = self.monster_def(actor);
        let has = |flag: &str| def.is_some_and(|d| d.flags.contains(flag));
        if def.is_none() || has("SEES") {
            let day = def.map_or(actor.stats.vision_night, |d| d.vision_day);
            let max_range = u32::from(day.max(actor.stats.vision_night)) * visibility / 100;
            let penalty = self.weather().map_or(1., |w| w.sight_penalty);
            if f32::from(d) * penalty > max_range as f32
                || !self.sees(pos, target)
                || !self
                    .environment
                    .as_ref()
                    .map_or(true, |e| e.unobscured(&self.map, pos, target))
            {
                return false;
            }
            let built;
            let pass = match pass {
                Some(p) => p,
                None => {
                    built = self.sight_pass();
                    &built
                }
            };
            let light = s
                .light_with(
                    &self.map,
                    target,
                    self.environment.as_ref(),
                    self.fleet.as_ref().map(|f| &f.sight),
                    pass,
                )
                .min(100);
            let range = (u32::from(light) * u32::from(day)
                + u32::from(100 - light) * u32::from(actor.stats.vision_night))
                / 100;
            let range = range * visibility / 100;
            if f32::from(d) * penalty <= range as f32 || self.lit_up(pass, target) {
                return true;
            }
        }
        false
    }

    pub(in crate::world) fn scent_timestamp(&self) -> u64 {
        self.senses.as_ref().map_or(0, |s| s.scent_at)
    }

    /// Exact hash of dynamic lighting inputs snapshotted by [`World::sight_pass`].
    /// Keeps speculative `SightKey` valid across moving, dying, or newly ignited
    /// glowing creatures, glowing residents, player `GOO_GLOW`, lit tools, and
    /// passive light sources without allocating in the common dark case.
    pub(in crate::world) fn dynamic_light_hash(&self) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        let mix = |h: &mut u64, v: u64| {
            *h ^= v;
            *h = h.wrapping_mul(0x0000_0100_0000_01b3);
        };
        mix(&mut hash, self.elapsed_moves);
        mix(&mut hash, u64::from(self.ambient_light()));
        mix(&mut hash, u64::from(self.implant_light()));
        mix(&mut hash, u64::from(self.mutation_light()));
        mix(&mut hash, u64::from(self.conjured_light()));
        mix(&mut hash, u64::from(self.goo_light()));
        mix(&mut hash, u64::from(self.artifact_light()));
        mix(&mut hash, self.field_glow() as u64);
        let (held, lit) = self.tool_lights();
        mix(&mut hash, u64::from(held));
        mix(&mut hash, lit.len() as u64);
        for (p, power) in lit {
            mix(
                &mut hash,
                (u64::from(p.y) << 32) | (u64::from(p.x) << 16) | u64::from(power),
            );
        }
        if let Some(passive) = self
            .senses
            .as_ref()
            .and_then(|s| s.passive.as_ref())
            .map(|lights| lights.sources(self))
        {
            mix(&mut hash, u64::from(passive.carried));
            mix(&mut hash, passive.ground.len() as u64);
            for (p, power) in passive.ground {
                mix(
                    &mut hash,
                    (u64::from(p.y) << 32) | (u64::from(p.x) << 16) | u64::from(power),
                );
            }
        }
        for (p, power) in self.glowing_residents() {
            mix(
                &mut hash,
                (u64::from(p.y) << 32) | (u64::from(p.x) << 16) | u64::from(power),
            );
        }
        if self.in_wave(crate::world::gates::COMBAT_STEALTH_AND_GLOW) {
            let data = self.map.catalog();
            let now = self.elapsed_moves;
            for m in &self.zombies {
                if m.hp == 0 {
                    continue;
                }
                let species_glow = m
                    .definition
                    .or_else(|| data.monster_definition(m.kind.id()))
                    .map_or(0, |d| d.traits.glow);
                let fire_glow = if m.burning_until() > now {
                    creatures::BURNING_GLOW
                } else {
                    0
                };
                let power = species_glow.max(fire_glow);
                if power > 0 {
                    mix(
                        &mut hash,
                        (u64::from(m.position.y) << 32)
                            | (u64::from(m.position.x) << 16)
                            | u64::from(power),
                    );
                }
            }
        }
        hash
    }

    pub(super) fn sees_survivor_with_pass(
        &self,
        actor: &Monster<'_>,
        target: Point,
        pass: &SightPass,
        now: u64,
    ) -> bool {
        self.sees_survivor_with(actor, target, Some(pass), now)
    }

    pub(super) fn perceived_target(&self, actor: &Monster<'_>, now: u64) -> Option<Point> {
        self.perceived_target_with_seen(actor, now, self.sees_survivor(actor, now))
    }

    pub(super) fn perceived_target_with_seen(
        &self,
        actor: &Monster<'_>,
        now: u64,
        sees_player: bool,
    ) -> Option<Point> {
        if sees_player {
            return Some(self.player);
        }
        let pos = actor.position;
        let s = self.senses.as_ref()?;
        let def = actor
            .definition
            .or_else(|| self.monster_definition(actor.kind));
        let has = |flag: &str| def.is_some_and(|d| d.flags.contains(flag));
        if has("HEARS") && !actor.deafened(now) {
            if let Some((volume, source)) = s.heard(pos, now) {
                if volume >= if has("GOODHEARING") { 20 } else { 40 } {
                    return Some(source);
                }
            }
        }
        let keen = self.keen_senses();
        if has("SMELLS") && (!keen || self.smells_type(def)) {
            let smell = |p| self.scaled_scent(s.smell(p, now));
            let here = smell(pos);
            let strongest = if has("KEENNOSE") {
                2 * TOO_STRONG
            } else {
                TOO_STRONG
            };
            if here >= if has("KEENNOSE") { 1 } else { 10 }
                && (!keen || u16::from(here) <= strongest)
            {
                return Direction::ALL
                    .into_iter()
                    .filter_map(|dir| pos.neighbor(dir))
                    .filter(|p| {
                        smell(*p) > here && self.map.at(*p).is_some_and(|c| c.move_cost().is_some())
                    })
                    .max_by_key(|p| smell(*p));
            }
        }
        None
    }
}

/// Reusable read-only perception snapshot for batch [`World::can_see`] queries
/// against an unchanged [`World`].
pub struct SightView<'w, 'a> {
    world: &'w World<'a>,
    pass: SightPass,
}

impl SightView<'_, '_> {
    /// Whether `p` is visible in this snapshot, matching [`World::can_see`].
    pub fn can_see(&self, p: Point) -> bool {
        self.world.can_see_with(&self.pass, p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, Cell, Wave};

    /// Compare both faces of the same shelter wall and the legacy view,
    /// then draw back a real curtain to let daylight reach the survivor. The
    /// light that the look window names follows the curtain, as in BN.
    #[test]
    fn shelter_wall_reflects_daylight_only_on_the_visible_side() -> Result<()> {
        let (data, maps) = crate::catalog::checkout::checkout();
        let (mut world, _) = World::new_scenario(
            data,
            maps,
            crate::overmap::ScenarioStart {
                seed: 42,
                location: data
                    .character_catalog()?
                    .start_location("sloc_shelter")
                    .unwrap(),
                bordered: false,
                map_extra: None,
                survivor: crate::Survivor::new(data),
                // The last map before floating cargo ships changed site selection.
                wave: Wave::of_release("0.238.0").unwrap(),
            },
        )?;
        let calendar = Calendar::new(15, 8, 30).unwrap();
        let wall = Point { x: 52, y: 57 };
        let outside = Point { x: 49, y: 57 };
        let window = world.player().neighbor(Direction::East).unwrap();
        let mut legacy = World::new(world.map.clone(), world.player())?;
        legacy.enable_senses(calendar)?;
        assert!(legacy.can_see(wall));

        world.clear_starting_monsters(world.player())?;
        world.enable_senses(calendar)?;
        assert_eq!(world.map.at(window).unwrap().terrain.id, "t_curtains");
        assert_eq!(world.light_at(world.player()), 0);
        assert_eq!(world.ambient_light_at(world.player()), 0);
        // The look window calls the drawn curtain and the wall dark, and the
        // open ground bright. A little light of the console in the corner falls
        // on the wall. The rules still know the daylight on the glass.
        assert_eq!([window, wall].map(|p| world.ambient_light_at(p)), [0, 4]);
        assert!(world.light_at(window) > 0);
        assert!(world.ambient_light_at(outside) > 10);
        assert_eq!(world.visibility(wall), Visibility::Unseen);
        assert!(world.can_see_with(&world.sight_pass_at(outside), wall));

        assert_eq!(world.apply(Action::Open(Direction::East)), Outcome::Opened);
        assert_eq!(
            world.map.at(window).unwrap().terrain.id,
            "t_window_domestic"
        );
        assert!(world.light_at(world.player()) > 0);
        assert!(world.ambient_light_at(window) > 10);
        assert_eq!(world.apply(Action::Close(Direction::East)), Outcome::Closed);
        assert_eq!(world.light_at(world.player()), 0);
        assert_eq!(world.ambient_light_at(window), 0);
        Ok(())
    }

    /// The view on open ground is the circle that BN's `rl_dist` draws with its
    /// default CIRCLEDIST option, and a game from an earlier release keeps the
    /// square it had. Stand in the middle of a bright field that is larger than
    /// the view and compare every square, in sight and in map memory. A monster
    /// looks back with the same measure.
    #[test]
    fn open_ground_is_seen_in_a_circle() -> Result<()> {
        let data = crate::catalog::checkout::data();
        let ground = Cell {
            terrain: data.terrain("t_pavement").unwrap(),
            furniture: None,
        };
        let side = 2 * VIEW + 11;
        let eyes = Point {
            x: side / 2,
            y: side / 2,
        };
        let gap = |p: Point| {
            let square = |a: u16, b: u16| f64::from(a.abs_diff(b)).powi(2);
            (square(p.x, eyes.x) + square(p.y, eyes.y)).sqrt().round()
        };
        let map = Map::from_cells(data, side, side, vec![ground; usize::from(side).pow(2)]);
        for (release, round) in [("0.209.0", false), ("0.210.0", true)] {
            let mut world = World::new(map.clone(), eyes)?;
            world.enable_wave(Wave::of_release(release).unwrap())?;
            world.enable_senses(Calendar::new(0, 12, 30).unwrap())?;
            for p in points(&map) {
                let near = distance(eyes, p) <= VIEW;
                let expected = if round {
                    gap(p) <= f64::from(VIEW)
                } else {
                    near
                };
                assert_eq!(world.can_see(p), expected, "{release} {p:?}");
                assert_eq!(world.remembered(p).is_some(), expected, "{release} {p:?}");
            }
            // A zombie sees 40 squares far by day. 30 squares away on both
            // axes are 42 in a circle.
            world.set_survivor(crate::Survivor::new(data))?;
            world.enable_injuries()?;
            world.enable_combat()?;
            world.spawn_monster(
                Point {
                    x: eyes.x + 30,
                    y: eyes.y + 30,
                },
                "mon_zombie",
            )?;
            let zombie = world.monsters().last().unwrap();
            assert_eq!(
                world.sees_actor_with(zombie, eyes, 100, None, 0),
                !round,
                "{release}"
            );
        }
        Ok(())
    }

    /// A lamp in the dark lights a round patch of floor. Compare two squares
    /// of the same row and column distance, straight ahead and on the diagonal.
    #[test]
    fn a_lamp_lights_a_circle() -> Result<()> {
        let data = crate::catalog::checkout::data();
        let floor = Cell {
            terrain: data.terrain("t_floor").unwrap(),
            furniture: None,
        };
        let lamp = Point { x: 20, y: 20 };
        let mut cells = vec![floor; 41 * 41];
        cells[index_xy(41, lamp.x, lamp.y)].terrain = data.terrain("t_floor_olight").unwrap();
        let mut world = World::new(Map::from_cells(data, 41, 41, cells), Point { x: 1, y: 1 })?;
        let power = world.map.at(lamp).unwrap().terrain.light_emitted;
        world.enable_wave(Wave::CURRENT)?;
        world.enable_senses(Calendar::new(0, 0, 30).unwrap())?;
        let base = world.light_at(Point { x: 40, y: 40 });
        assert_eq!(
            world.light_at(Point { x: 26, y: 20 }),
            world.optics().lamp(power, 6, FIXED).max(base)
        );
        assert_eq!(
            world.light_at(Point { x: 26, y: 26 }),
            world.optics().lamp(power, 8, FIXED).max(base)
        );
        assert_eq!(world.light_at(Point { x: 33, y: 33 }), base);
        Ok(())
    }

    /// Checks: `seed_scent` stores remaining scent strength under `Wave::CURRENT`,
    /// decays by one per second of elapsed moves until zero, and is a no-op
    /// under `0.209.0`. Why: acceptance #2 requires imported scent to affect
    /// tracking with its remaining strength and disappear over time without
    /// changing pre-wave behavior. How: seed scent on a floor row and check
    /// `scent_at` before, midway through, and after decay across both waves.
    #[test]
    fn seed_scent_decays_and_respects_wave_gate() {
        let data = crate::catalog::checkout::data();
        let cells = vec![
            Cell {
                terrain: data.terrain("t_floor").unwrap(),
                furniture: None,
            };
            8
        ];
        let target = Point { x: 5, y: 0 };

        let mut w = World::new(
            Map::from_cells(data, 8, 1, cells.clone()),
            Point { x: 1, y: 0 },
        )
        .unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_senses(Calendar::new(0, 12, 30).unwrap()).unwrap();
        let baseline = w.scent_at(target);
        w.seed_scent(target, 120);
        assert_eq!(w.scent_at(target), 120);
        w.elapsed_moves += 50 * SECOND;
        assert_eq!(w.scent_at(target), 70.max(baseline));
        w.elapsed_moves += 70 * SECOND;
        assert_eq!(w.scent_at(target), baseline);

        let mut old = World::new(Map::from_cells(data, 8, 1, cells), Point { x: 1, y: 0 }).unwrap();
        old.enable_wave(Wave::of_release("0.209.0").unwrap())
            .unwrap();
        old.enable_senses(Calendar::new(0, 12, 30).unwrap())
            .unwrap();
        let old_baseline = old.scent_at(target);
        old.seed_scent(target, 120);
        assert_eq!(old.scent_at(target), old_baseline);
    }

    /// Open a real curtain underfoot. Light and a sight line crossing that
    /// square must update immediately, just as they would on a fresh map.
    #[test]
    fn opening_a_curtain_underfoot_refreshes_light_and_sight() -> Result<()> {
        let data = crate::catalog::checkout::data();
        let floor = Cell {
            terrain: data.terrain("t_floor").unwrap(),
            furniture: None,
        };
        let source = Point { x: 1, y: 0 };
        let here = Point { x: 2, y: 0 };
        let beyond = Point { x: 3, y: 0 };
        let mut cells = vec![floor; 5];
        cells[usize::from(here.x)].furniture = Some(data.furniture("f_beaded_door").unwrap());
        let mut map = Map::from_cells(data, 5, 1, cells);
        map.open_sky(source, true);
        let mut world = World::new(map, here)?;
        world.enable_wave(Wave::CURRENT)?;
        world.enable_senses(Calendar::new(0, 12, 30).unwrap())?;
        assert_eq!(world.light_at(beyond), 0);
        assert!(!world.can_see_with(&world.sight_pass_at(source), beyond));
        assert_eq!(world.remembered(here), Some('+'));

        assert_eq!(world.apply(Action::OpenHere), Outcome::Opened);
        assert_eq!(world.player(), here);
        assert!(world.light_at(beyond) > 0);
        assert!(world.can_see_with(&world.sight_pass_at(source), beyond));
        assert_eq!(world.remembered(here), Some('.'));
        let (lights, emitters) = field::lighting(&world.map, world.optics());
        let senses = world.senses.as_ref().unwrap();
        assert_eq!(*senses.lights, lights);
        assert_eq!(*senses.light_emitters, emitters);
        Ok(())
    }

    /// What: opening and closing a transparent glass door updates `remembered`
    /// immediately, and changing a door's `light_emitted` rebuilds `lights` and
    /// `light_emitters`. Why: `Outcome::Opened | Outcome::Closed` previously
    /// skipped `s.recorded.fill(false)` when transparency and sky were unchanged.
    #[test]
    fn transparent_door_toggle_updates_memory_and_emitter_rebuild() {
        let data = crate::catalog::checkout::data();
        let floor = Cell {
            terrain: data.terrain("t_pavement").unwrap(),
            furniture: None,
        };
        let mut cells = vec![floor; 5];
        let door = Point { x: 2, y: 0 };
        cells[index_xy(5, door.x, door.y)] = Cell {
            terrain: data.terrain("t_door_glass_c").unwrap(),
            furniture: None,
        };
        let mut w = World::new(Map::from_cells(data, 5, 1, cells), Point { x: 1, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_senses(Calendar::new(0, 12, 30).unwrap()).unwrap();
        assert_eq!(w.remembered(door), Some('+'));

        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Opened);
        assert_eq!(w.remembered(door), Some('\''));

        assert_eq!(w.apply(Action::Close(Direction::East)), Outcome::Closed);
        assert_eq!(w.remembered(door), Some('+'));

        let lava = Cell {
            terrain: data.terrain("t_lava").unwrap(),
            furniture: None,
        };
        w.map.rebuild_tile(door, lava);
        let now = w.elapsed_moves;
        let player = w.player;
        let map = &w.map;
        let s = w.senses.as_mut().unwrap();
        s.update_door(map, door, player, now);
        let (want_lights, want_emitters) = field::lighting(map, s.optics);
        assert_eq!(*s.lights, want_lights);
        assert_eq!(*s.light_emitters, want_emitters);
    }

    /// What: debug clairvoyance must not dim dark, distant, or occluded squares
    /// to monochrome in either float-light or legacy paths. Why: reproduces #487.
    #[test]
    fn debug_clairvoyance_clears_dim_in_dark_and_occluded_squares() {
        let data = crate::catalog::checkout::data();
        let floor = Cell {
            terrain: data.terrain("t_pavement").unwrap(),
            furniture: None,
        };
        let wall = Cell {
            terrain: data.terrain("t_wall").unwrap(),
            furniture: None,
        };
        let mut cells = vec![floor; 10];
        let wall_at = Point { x: 2, y: 0 };
        let behind = Point { x: 5, y: 0 };
        cells[index_xy(10, wall_at.x, wall_at.y)] = wall;
        let mut w = World::new(Map::from_cells(data, 10, 1, cells), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_senses(Calendar::new(0, 0, 30).unwrap()).unwrap();
        assert!(!w.debug_clairvoyance());
        let pass = w.sight_pass();
        assert!(w.dim_with(&pass, behind));
        assert!(w.dim_with(&pass, wall_at));

        w.unlock_debug_menu();
        assert!(w.debug_toggle_clairvoyance().unwrap());
        let cv_pass = w.sight_pass();
        assert!(cv_pass.light.is_some());
        assert!(!w.dim_with(&cv_pass, behind));
        assert!(!w.dim_with(&cv_pass, wall_at));
        let mut legacy_pass = cv_pass;
        legacy_pass.light = None;
        assert!(!w.dim_with(&legacy_pass, behind));
        assert!(!w.dim_with(&legacy_pass, wall_at));

        assert!(!w.debug_toggle_clairvoyance().unwrap());
        assert!(w.dim_with(&w.sight_pass(), behind));
    }

    fn index_xy(width: u16, x: u16, y: u16) -> usize {
        usize::from(y) * usize::from(width) + usize::from(x)
    }

    /// `SightView` must match `World::can_see` across visible and blocked
    /// squares while building a single `SightPass` and sharing its `LightMap`.
    #[test]
    fn sight_view_matches_can_see_and_shares_light_pass() {
        let data = crate::catalog::checkout::data();
        let floor = Cell {
            terrain: data.terrain("t_pavement").unwrap(),
            furniture: None,
        };
        let wall = Cell {
            terrain: data.terrain("t_wall").unwrap(),
            furniture: None,
        };
        let mut cells = vec![floor; 15];
        cells[index_xy(5, 2, 1)] = wall;
        let map = Map::from_cells(data, 5, 3, cells);
        let mut w = World::new(map, Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_senses(Calendar::new(0, 0, 30).unwrap()).unwrap();
        let view = w.sight_view();
        let pass_light = view.pass.light.as_ref().expect("light map");
        let fresh_light = w.sight_pass().light.expect("cached light map");
        assert!(Arc::ptr_eq(pass_light, &fresh_light));
        for y in 0..3 {
            for x in 0..5 {
                let p = Point { x, y };
                assert_eq!(view.can_see(p), w.can_see(p), "mismatch at {p:?}");
            }
        }
    }
}
