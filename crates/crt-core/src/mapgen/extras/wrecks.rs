//! BN's crash, roadblock, minefield, roadworks, mayhem, supplydrop, casings,
//! looters and corpses map extras (`src/mapgen/map_extras.cpp`).

use anyhow::{Context, Result};

use super::Site;
use crate::mapgen::annotations::{Crash, Note, VehicleNote, VehicleSource, Writing};
use crate::mapgen::firearms::Loot;
use crate::mapgen::item_state::Layer;
use crate::mapgen::loot;
use crate::mapgen::spawn::SpawnRolls;
use crate::mapgen::spawn_rates::RateRule;
use crate::mapgen::weights::Weighted;
use crate::mapgen::{GunModifier, Spawn, SpawnKind};
use crate::random::Random;
use crate::vehicles::{MountRotation, VehicleCatalog, FACINGS};
use crate::{Cell, FieldKind, FieldPlacement, Point, TrapPlacement};

const SIDE: i32 = 24;
/// Side order in [`super::Surroundings`].
const NORTH: usize = 0;
const EAST: usize = 1;
const SOUTH: usize = 2;
const WEST: usize = 3;

/// Which side of the bridge the guard post lies on (BN `mx_minefield`).
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Post {
    /// Variant 1: bridge_under north, road south.
    South,
    /// Variant 2: bridge_under south, road north.
    North,
    /// Variant 3: bridge_under west, road east.
    East,
    /// Variant 4: bridge_under east, road west.
    West,
}

fn pt(x: i32, y: i32) -> Option<Point> {
    if (0..SIDE).contains(&x) && (0..SIDE).contains(&y) {
        Some(Point {
            x: x as u16,
            y: y as u16,
        })
    } else {
        None
    }
}

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn roll(rng: &mut Random, lo: i32, hi: i32) -> i32 {
    debug_assert!(lo <= hi);
    lo + rng.below((hi - lo) as u64 + 1) as i32
}

fn one_in(rng: &mut Random, n: u64) -> bool {
    n <= 1 || rng.below(n) == 0
}

fn dice(rng: &mut Random, count: u32, sides: u32) -> i32 {
    if count == 0 || sides == 0 {
        return 0;
    }
    (0..count)
        .map(|_| 1 + rng.below(u64::from(sides)) as i32)
        .sum()
}

/// BN `for (i = 0; i < rng(1, 3); i++)`: rolls the bound anew on each test.
fn rounds(rng: &mut Random) -> u32 {
    let mut i = 0;
    while i < roll(rng, 1, 3) {
        i += 1;
    }
    i as u32
}

fn around(center: Point, radius: i32) -> impl Iterator<Item = Point> {
    let (cx, cy) = (i32::from(center.x), i32::from(center.y));
    let x0 = (cx - radius).max(0);
    let x1 = (cx + radius).min(SIDE - 1);
    let y0 = (cy - radius).max(0);
    let y1 = (cy + radius).min(SIDE - 1);
    (x0..=x1).flat_map(move |x| (y0..=y1).map(move |y| p(x as u16, y as u16)))
}

fn both_ends(a: Point, b: Point) -> impl Iterator<Item = Point> {
    std::iter::once(a).chain(if a == b {
        None.into_iter().flatten()
    } else {
        Some(a.line_to(b)).into_iter().flatten()
    })
}

fn dist(a: Point, b: Point) -> f64 {
    let dx = f64::from(a.x) - f64::from(b.x);
    let dy = f64::from(a.y) - f64::from(b.y);
    (dx * dx + dy * dy).sqrt()
}

fn has_flag(cell: Cell<'_>, flag: &str) -> bool {
    cell.terrain.flags.contains(flag) || cell.furniture.is_some_and(|f| f.flags.contains(flag))
}

fn diggable(cell: Cell<'_>) -> bool {
    cell.terrain.diggable
}

fn box_hit(rng: &mut Random, dx: i32, dy: i32, sides: u32) -> bool {
    -dx <= dice(rng, 1, sides)
        && dx <= dice(rng, 1, sides)
        && -dy <= dice(rng, 1, sides)
        && dy <= dice(rng, 1, sides)
}

fn plain_loot(id: &str, count: u32) -> Loot {
    Loot {
        id: id.to_owned(),
        count,
        modifiers: Vec::new(),
        layers: Vec::new(),
    }
}

struct Painter<'s, 'm, 'a> {
    site: &'s mut Site<'m, 'a>,
    spawns: SpawnRolls,
}

impl<'s, 'm, 'a> Painter<'s, 'm, 'a> {
    fn new(site: &'s mut Site<'m, 'a>) -> Self {
        Self {
            site,
            spawns: SpawnRolls::default(),
        }
    }

    fn finish(self) {
        self.site.generated.spawns.extend(self.spawns.spawns);
    }

    fn is_gate(&self, at: Point) -> bool {
        self.site.around.gates.contains(&Some(at))
    }

    fn passable(&self, at: Point) -> bool {
        self.site.generated.map.standing_cost(at).is_some()
    }

    fn random_passable(&mut self) -> Option<Point> {
        let map = &self.site.generated.map;
        let all: Vec<Point> = (0..map.height())
            .flat_map(|y| (0..map.width()).map(move |x| p(x, y)))
            .filter(|&at| map.standing_cost(at).is_some())
            .collect();
        if all.is_empty() {
            return None;
        }
        let pick = self.site.rng.below(all.len() as u64) as usize;
        Some(all[pick])
    }

    fn random_in(&mut self, center: Point, radius: i32, need_passable: bool) -> Option<Point> {
        let list: Vec<Point> = around(center, radius)
            .filter(|&at| !need_passable || self.passable(at))
            .collect();
        if list.is_empty() {
            return None;
        }
        let pick = self.site.rng.below(list.len() as u64) as usize;
        Some(list[pick])
    }

    fn terrain(&mut self, at: Point, id: &str) -> Result<()> {
        let def = self
            .site
            .catalog
            .terrain(id)
            .with_context(|| format!("unknown terrain {id}"))?;
        let Some(old) = self.site.generated.map.at(at) else {
            return Ok(());
        };
        self.site.generated.map.rebuild_tile(
            at,
            Cell {
                terrain: def,
                furniture: old.furniture,
            },
        );
        Ok(())
    }

    fn furniture(&mut self, at: Point, id: Option<&str>) -> Result<()> {
        let furn = match id {
            Some(id) => Some(
                self.site
                    .catalog
                    .furniture(id)
                    .with_context(|| format!("unknown furniture {id}"))?,
            ),
            None => None,
        };
        if self.site.generated.map.at(at).is_some() {
            self.site.generated.map.rebuild_furniture(at, furn);
        }
        Ok(())
    }

    fn destroy(&mut self, at: Point) -> Result<()> {
        let Some(cell) = self.site.generated.map.at(at) else {
            return Ok(());
        };
        if cell.move_cost().is_some() {
            return Ok(());
        }
        if cell.furniture.is_some_and(|f| f.cost < 0) {
            self.furniture(at, None)?;
        }
        let Some(cell) = self.site.generated.map.at(at) else {
            return Ok(());
        };
        if cell.move_cost().is_none() {
            let fallback = self
                .site
                .catalog
                .terrain("t_dirt")
                .context("unknown terrain t_dirt")?;
            let target = cell
                .terrain
                .site
                .bash
                .as_ref()
                .and_then(|b| b.terrain.as_deref())
                .and_then(|id| self.site.catalog.terrain(id))
                .unwrap_or(fallback);
            self.site.generated.map.rebuild_tile(
                at,
                Cell {
                    terrain: target,
                    furniture: None,
                },
            );
        }
        Ok(())
    }

    fn make_rubble(&mut self, at: Point, furn: &str) -> Result<()> {
        let Some(cell) = self.site.generated.map.at(at) else {
            return Ok(());
        };
        if cell.furniture.is_some() {
            self.furniture(at, None)?;
        }
        if !self.passable(at) {
            self.destroy(at)?;
        }
        if !self.passable(at) {
            self.terrain(at, "t_dirt")?;
        }
        self.furniture(at, Some(furn))
    }

    fn field(&mut self, at: Point, kind: FieldKind, intensity: u8) {
        if self.site.generated.map.at(at).is_none() || intensity == 0 {
            return;
        }
        let fields = &mut self.site.generated.map.initial_fields;
        if let Some(row) = fields
            .iter_mut()
            .find(|row| row.position == at && row.kind == kind)
        {
            row.intensity = row.intensity.saturating_add(intensity).min(3);
        } else {
            fields.push(FieldPlacement {
                position: at,
                kind,
                intensity: intensity.min(3),
                age: 0,
            });
        }
    }

    fn trail(&mut self, a: Point, b: Point, kind: FieldKind) {
        for at in a.line_to(b) {
            self.field(at, kind, 1);
        }
    }

    fn trap(&mut self, at: Point, id: &'static str) {
        let Some(cell) = self.site.generated.map.at(at) else {
            return;
        };
        if cell.terrain.trap.is_some() {
            return;
        }
        let traps = &mut self.site.generated.map.initial_traps;
        traps.retain(|t| t.position != at);
        traps.push(TrapPlacement { position: at, id });
    }

    fn item(&mut self, at: Point, id: &str, count: u32) -> Result<()> {
        if self.site.generated.map.at(at).is_none() || count == 0 {
            return Ok(());
        }
        let copy = self.spawns.spawns.len() as u16;
        loot::place(
            &mut self.spawns,
            at,
            vec![plain_loot(id, count)],
            self.site.catalog,
            &self.site.rng,
            copy,
            RateRule::Loot(Some(100)),
        )
    }

    fn item_damaged(&mut self, at: Point, id: &str, damage: u32) -> Result<()> {
        if self.site.generated.map.at(at).is_none() {
            return Ok(());
        }
        let copy = self.spawns.spawns.len() as u16;
        let rule = GunModifier {
            damage: [damage as i32, damage as i32],
            ..GunModifier::default()
        };
        let row = Loot {
            id: id.to_owned(),
            count: 1,
            modifiers: Vec::new(),
            layers: vec![Layer::modify(&rule)],
        };
        loot::place(
            &mut self.spawns,
            at,
            vec![row],
            self.site.catalog,
            &self.site.rng,
            copy,
            RateRule::Loot(Some(100)),
        )
    }

    fn group(&mut self, at: Point, name: &str, rate: RateRule) -> Result<usize> {
        if self.site.generated.map.at(at).is_none() {
            return Ok(0);
        }
        let items = self.site.catalog.item_groups.loot(
            name,
            &mut self.site.rng,
            &mut self.spawns.group_budget,
        )?;
        let made = items.len();
        if made > 0 {
            let copy = self.spawns.spawns.len() as u16;
            loot::place(
                &mut self.spawns,
                at,
                items,
                self.site.catalog,
                &self.site.rng,
                copy,
                rate,
            )?;
        }
        Ok(made)
    }

    fn group_at(&mut self, at: Point, name: &str) -> Result<usize> {
        self.group(at, name, RateRule::Loot(Some(100)))
    }

    fn placed_group(&mut self, at: Point, name: &str) -> Result<usize> {
        self.group(at, name, RateRule::Item { certain: true })
    }

    fn roll_casings(&mut self) -> Result<Vec<Loot>> {
        self.site.catalog.item_groups.loot(
            "ammo_casings",
            &mut self.site.rng,
            &mut self.spawns.group_budget,
        )
    }

    fn place_loot_copy(&mut self, at: Point, items: &[Loot]) -> Result<()> {
        if items.is_empty() || self.site.generated.map.at(at).is_none() {
            return Ok(());
        }
        let copy = self.spawns.spawns.len() as u16;
        loot::place(
            &mut self.spawns,
            at,
            items.to_vec(),
            self.site.catalog,
            &self.site.rng,
            copy,
            RateRule::Loot(Some(100)),
        )
    }

    fn corpse(&mut self, at: Point) -> Result<()> {
        if self.site.generated.map.at(at).is_none() {
            return Ok(());
        }
        self.group_at(at, "default_zombie_clothes")?;
        if one_in(&mut self.site.rng, 3) {
            self.group_at(at, "default_zombie_items")?;
        }
        self.item(at, "corpse", 1)
    }

    fn monster(&mut self, at: Point, id: &str) {
        if self.site.generated.map.at(at).is_none() {
            return;
        }
        if self.site.catalog.monster_definition(id).is_none() {
            return;
        }
        self.spawns
            .spawns
            .push(Spawn::new(SpawnKind::Monster, id, at, 1));
    }

    fn monster_group(&mut self, at: Point, id: &str) -> Result<()> {
        if self.site.generated.map.at(at).is_none() {
            return Ok(());
        }
        if !self.site.catalog.groups.contains(id) {
            return Ok(());
        }
        let _ = self
            .site
            .catalog
            .groups
            .draw_pack(id, at, &mut self.site.rng, &mut self.spawns)?;
        Ok(())
    }

    fn vehicle(
        &mut self,
        at: Point,
        model: &str,
        heading: i32,
        fuel: i32,
        status: i32,
        crash: Option<Crash>,
    ) {
        let note = Note::Vehicle(VehicleNote {
            vehicle: model.to_owned(),
            source: VehicleSource::Nested,
            chance: 100,
            rotation: heading.rem_euclid(360),
            fuel,
            status,
            locked: None,
            beyond_bounds: false,
            round: 0,
            nested: true,
            extra: false,
            seed: self.site.rng.next(),
            crash,
        });
        self.site.generated.map.add_annotation(at, note);
    }

    fn resident(&mut self, at: Point, template: &'static str) {
        self.site
            .generated
            .map
            .add_annotation(at, Note::Resident { template });
    }

    fn sign(&mut self, at: Point, text: &str) -> Result<()> {
        self.furniture(at, Some("f_sign_warning"))?;
        let seed = self.site.rng.next();
        self.site
            .generated
            .map
            .add_annotation(at, Note::Sign(Writing::new(text, seed)));
        Ok(())
    }

    fn casings(&mut self, center: Point, radius: i32, id: &str, odds: u64) -> Result<()> {
        for at in around(center, radius) {
            if one_in(&mut self.site.rng, odds) {
                self.item(at, id, 1)?;
            }
        }
        Ok(())
    }

    fn line_furn(&mut self, a: Point, b: Point, id: &str) -> Result<()> {
        for at in both_ends(a, b) {
            self.furniture(at, Some(id))?;
        }
        Ok(())
    }

    fn line_ter(&mut self, a: Point, b: Point, id: &str) -> Result<()> {
        for at in both_ends(a, b) {
            self.terrain(at, id)?;
        }
        Ok(())
    }
}

/// Turned mount bounds `(min_x, min_y, max_x, max_y)` for a prototype and facing.
fn mount_bounds(
    vehicles: &VehicleCatalog,
    model: &str,
    facing: crate::Direction,
    rotation: MountRotation,
) -> Option<[i32; 4]> {
    let proto = vehicles.prototypes().get(model)?;
    let mut bounds: Option<[i32; 4]> = None;
    for part in &proto.parts {
        let (dx, dy) = rotation.to_world(part.offset, facing);
        bounds = Some(match bounds {
            None => [dx, dy, dx, dy],
            Some([x0, y0, x1, y1]) => [x0.min(dx), y0.min(dy), x1.max(dx), y1.max(dy)],
        });
    }
    bounds
}

/// Squares covered by the turned hull placed at `origin`.
pub(super) fn hull_squares(
    vehicles: &VehicleCatalog,
    model: &str,
    origin: Point,
    facing: crate::Direction,
    rotation: MountRotation,
) -> Vec<Point> {
    let Some(proto) = vehicles.prototypes().get(model) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for part in &proto.parts {
        let (dx, dy) = rotation.to_world(part.offset, facing);
        if let Some(at) = pt(i32::from(origin.x) + dx, i32::from(origin.y) + dy) {
            if !out.contains(&at) {
                out.push(at);
            }
        }
    }
    out
}

fn crash_origin(center: Point, bounds: [i32; 4], angle: i32) -> Point {
    let [x0, y0, x1, y1] = bounds;
    let x_len = x1 - x0;
    let y_len = y1 - y0;
    let rad = f64::from(angle).to_radians();
    let x_off = (rad.cos() * f64::from(x_len) / 2.0) as i32;
    let y_off = (rad.sin() * f64::from(y_len) / 2.0) as i32;
    let lo_x = (-x0).max(0);
    let hi_x = (SIDE - 1 - x1).max(lo_x);
    let lo_y = (-y0).max(0);
    let hi_y = (SIDE - 1 - y1).max(lo_y);
    p(
        (i32::from(center.x) + x_off).clamp(lo_x, hi_x) as u16,
        (i32::from(center.y) + y_off).clamp(lo_y, hi_y) as u16,
    )
}

fn crash_builder(site: &mut Site<'_, '_>, group: &str) -> Result<bool> {
    let vehicles = site.vehicles()?;
    let rotation = MountRotation::of(Some(site.wave));
    let Some(entries) = vehicles.groups().get(group) else {
        return Ok(false);
    };
    let Ok(choices) = Weighted::from_counts(entries.iter().map(|(id, n)| (id.as_str(), *n))) else {
        return Ok(false);
    };
    let gates = site.around.gates;
    let mut picked = None;
    for _ in 0..20 {
        let cx = roll(&mut site.rng, 6, 17);
        let cy = roll(&mut site.rng, 6, 17);
        let center = p(cx as u16, cy as u16);
        let face_idx = site.rng.below(8) as usize;
        let facing = FACINGS[face_idx];
        let angle = (face_idx as i32 * 45) % 360;
        let model = (*choices.pick(&mut site.rng)).to_owned();
        let Some(bounds) = mount_bounds(vehicles, &model, facing, rotation) else {
            continue;
        };
        let origin = crash_origin(center, bounds, angle);
        let hull = hull_squares(vehicles, &model, origin, facing, rotation);
        if hull.iter().any(|&at| gates.contains(&Some(at))) {
            continue;
        }
        picked = Some((center, facing, angle, model, origin, hull));
        break;
    }
    let Some((center, facing, angle, model, origin, hull)) = picked else {
        return Ok(false);
    };
    let mut out = Painter::new(site);
    let (cx, cy) = (i32::from(center.x), i32::from(center.y));
    for y in 0..SIDE {
        for x in 0..SIDE {
            let at = p(x as u16, y as u16);
            let (dx, dy) = (x - cx, y - cy);
            if box_hit(&mut out.site.rng, dx, dy, 5)
                && one_in(&mut out.site.rng, 7)
                && out.site.generated.map.at(at).is_some_and(diggable)
            {
                out.terrain(at, "t_dirtmound")?;
            }
            if box_hit(&mut out.site.rng, dx, dy, 6) {
                if !one_in(&mut out.site.rng, 5) {
                    out.make_rubble(at, "f_wreckage")?;
                } else {
                    out.destroy(at)?;
                }
                if out.site.generated.map.at(at).is_some_and(diggable) {
                    out.terrain(at, "t_dirtmound")?;
                }
            } else {
                let odds = 4 + dx.unsigned_abs() as u64 + dy.unsigned_abs() as u64;
                if one_in(&mut out.site.rng, odds) {
                    out.make_rubble(at, "f_wreckage")?;
                    if !one_in(&mut out.site.rng, 3)
                        && out.site.generated.map.at(at).is_some_and(diggable)
                    {
                        out.terrain(at, "t_dirtmound")?;
                    }
                }
            }
        }
    }
    for &at in &hull {
        out.destroy(at)?;
        if out
            .site
            .generated
            .map
            .at(at)
            .is_some_and(|c| has_flag(c, "DEEP_WATER"))
        {
            out.terrain(at, "t_dirtmound")?;
        }
    }
    // Roll crew from `dice(1, 8)` and empty every visited mount.
    let crew_roll = dice(&mut out.site.rng, 1, 8);
    let mut emptied: Vec<[i16; 2]> = Vec::new();
    let mut taken: Vec<Point> = Vec::new();
    let proto = &vehicles.prototypes()[&model];
    let parts = vehicles.parts();
    let mount_has = |offset: [i16; 2], flag: &str| {
        proto
            .parts
            .iter()
            .filter(|part| part.offset == offset)
            .any(|part| {
                parts
                    .get(&part.part)
                    .is_some_and(|d| d.flags.contains(flag))
            })
    };
    let mut place_crew = |out: &mut Painter<'_, '_, '_>, monster: &str| {
        let mut best: Option<(u32, u16, u16, Point)> = None;
        for y in 0..SIDE as u16 {
            for x in 0..SIDE as u16 {
                let at = p(x, y);
                if hull.contains(&at) || taken.contains(&at) || out.is_gate(at) || !out.passable(at)
                {
                    continue;
                }
                let d2 = (i32::from(x) - i32::from(center.x)).pow(2)
                    + (i32::from(y) - i32::from(center.y)).pow(2);
                let key = (d2 as u32, y, x, at);
                if best.map_or(true, |b| {
                    key.0 < b.0 || (key.0 == b.0 && (key.1, key.2) < (b.1, b.2))
                }) {
                    best = Some(key);
                }
            }
        }
        if let Some((.., at)) = best {
            taken.push(at);
            out.monster(at, monster);
        }
    };
    let wanted_flag = match crew_roll {
        1..=5 => Some("SEATBELT"),
        6 => Some("CONTROLS"),
        _ => None,
    };
    if let Some(flag) = wanted_flag {
        for part in &proto.parts {
            let has = parts
                .get(&part.part)
                .is_some_and(|d| d.flags.contains(flag));
            if !has {
                continue;
            }
            if !emptied.contains(&part.offset) {
                emptied.push(part.offset);
            }
            let pilot = crew_roll == 6
                || mount_has(part.offset, "CONTROLS")
                || mount_has(part.offset, "CTRL_ELECTRONIC");
            if pilot {
                place_crew(&mut out, "mon_zombie_military_pilot");
            } else if crew_roll <= 3 {
                let who = if one_in(&mut out.site.rng, 5) {
                    "mon_zombie_bio_op"
                } else if one_in(&mut out.site.rng, 5) {
                    "mon_zombie_scientist"
                } else {
                    "mon_zombie_soldier"
                };
                place_crew(&mut out, who);
            } else if !one_in(&mut out.site.rng, 3) {
                place_crew(&mut out, "mon_zombie_soldier");
            }
        }
    }
    let damage = if one_in(&mut out.site.rng, 4) {
        [10, 90]
    } else {
        [80, 120]
    };
    let crash = Crash {
        damage,
        centre: [
            (dice(&mut out.site.rng, 1, 8) - 5) as i8,
            (dice(&mut out.site.rng, 1, 8) - 5) as i8,
        ],
        radius: (6 + dice(&mut out.site.rng, 1, 10)) as u8,
        emptied,
    };
    let fuel = roll(&mut out.site.rng, 1, 33);
    let _ = facing;
    out.vehicle(origin, &model, angle, fuel, 1, Some(crash));
    out.finish();
    Ok(true)
}

pub(super) fn helicopter(site: &mut Site<'_, '_>) -> Result<bool> {
    crash_builder(site, "crashed_helicopters")
}

pub(super) fn aircraft(site: &mut Site<'_, '_>) -> Result<bool> {
    crash_builder(site, "crashed_aircraft")
}

fn roadblock_lines(side: usize) -> [(Point, Point); 2] {
    match side {
        NORTH => [(p(4, 3), p(10, 3)), (p(13, 3), p(19, 3))],
        EAST => [(p(21, 4), p(21, 10)), (p(21, 13), p(21, 19))],
        SOUTH => [(p(4, 21), p(10, 21)), (p(13, 21), p(19, 21))],
        _ => [(p(3, 4), p(3, 10)), (p(3, 13), p(3, 19))],
    }
}

pub(super) fn roadblock(site: &mut Site<'_, '_>) -> Result<bool> {
    let roads = site.around.roads;
    let mut out = Painter::new(site);
    if one_in(&mut out.site.rng, 6) {
        // Military roadblock.
        let barbed = one_in(&mut out.site.rng, 2);
        for side in [NORTH, EAST, SOUTH, WEST] {
            // Preserve BN fault: in the sandbag form the west line checks the east road.
            let check = if !barbed && side == WEST { EAST } else { side };
            if !roads[check] {
                continue;
            }
            for (a, b) in roadblock_lines(side) {
                if barbed {
                    out.line_ter(a, b, "t_fence_barbed")?;
                } else {
                    out.line_furn(a, b, "f_sandbag_half")?;
                }
            }
        }
        if one_in(&mut out.site.rng, 2) {
            out.vehicle(p(12, 12), "military_cargo_truck", 0, 70, -1, None);
        } else {
            out.vehicle(p(12, 14), "military_vehicles", 0, 70, -1, None);
        }
        for (side, pos) in [
            (NORTH, p(12, 6)),
            (EAST, p(18, 12)),
            (SOUTH, p(12, 18)),
            (WEST, p(6, 12)),
        ] {
            if !roads[side] {
                continue;
            }
            let turret = if one_in(&mut out.site.rng, 3) {
                "mon_turret_longrange"
            } else if one_in(&mut out.site.rng, 2) {
                "mon_turret_medium"
            } else {
                "mon_turret_riot"
            };
            out.monster(pos, turret);
        }
        out.line_furn(p(12, 7), p(15, 7), "f_sandbag_wall")?;
        out.line_furn(p(12, 9), p(15, 9), "f_sandbag_wall")?;
        out.monster(p(13, 8), "mon_turret_searchlight");
        out.terrain(p(14, 8), "t_plut_generator")?;
        for _ in 0..dice(&mut out.site.rng, 2, 5) {
            if let Some(at) = out.random_passable() {
                out.placed_group(at, "map_extra_military")?;
                let r = roll(&mut out.site.rng, 1, 3);
                for j in 0..=r {
                    if let Some(q) = pt(i32::from(at.x) - j, i32::from(at.y) + j) {
                        out.field(q, FieldKind::Blood, 1);
                    }
                }
            }
        }
    } else {
        // Police roadblock.
        for side in [NORTH, EAST, SOUTH, WEST] {
            if !roads[side] {
                continue;
            }
            for (a, b) in roadblock_lines(side) {
                out.line_furn(a, b, "f_barricade_road")?;
            }
        }
        for (side, mut pos, fallback) in [
            (NORTH, p(12, 1), p(11, 1)),
            (EAST, p(23, 12), p(23, 11)),
            (SOUTH, p(12, 23), p(11, 23)),
            (WEST, p(1, 12), p(1, 11)),
        ] {
            if !roads[side] {
                continue;
            }
            if out.is_gate(pos) {
                pos = fallback;
            }
            out.monster(pos, "mon_turret_riot");
        }
        out.vehicle(p(8, 6), "policecar", 20, -1, -1, None);
        out.vehicle(p(16, 18), "policecar", 145, -1, -1, None);
        out.line_furn(p(6, 10), p(9, 10), "f_sandbag_wall")?;
        out.line_furn(p(6, 12), p(9, 12), "f_sandbag_wall")?;
        out.monster(p(7, 11), "mon_turret_searchlight");
        out.terrain(p(8, 11), "t_plut_generator")?;
        for _ in 0..dice(&mut out.site.rng, 1, 6) {
            if let Some(at) = out.random_passable() {
                out.placed_group(at, "map_extra_police")?;
                let r = roll(&mut out.site.rng, 1, 3);
                for j in 0..=r {
                    if let Some(q) = pt(i32::from(at.x) + j, i32::from(at.y) - j) {
                        out.field(q, FieldKind::Blood, 1);
                    }
                }
            }
        }
    }
    out.finish();
    Ok(true)
}

pub(super) fn bandits_block(site: &mut Site<'_, '_>) -> Result<bool> {
    let roads = site.around.roads;
    let forest = site.around.forest;
    if forest[NORTH] && forest[SOUTH] && roads[WEST] && roads[EAST] {
        let mut out = Painter::new(site);
        for (a, b) in [
            (p(1, 3), p(1, 6)),
            (p(1, 8), p(1, 13)),
            (p(2, 14), p(2, 17)),
            (p(1, 18), p(2, 22)),
        ] {
            out.line_ter(a, b, "t_trunk")?;
        }
        out.terrain(p(1, 2), "t_stump")?;
        out.terrain(p(1, 20), "t_stump")?;
        out.terrain(p(1, 1), "t_improvised_shelter")?;
        out.resident(p(2, 19), "bandit");
        if one_in(&mut out.site.rng, 2) {
            out.resident(p(1, 1), "bandit");
        }
        out.finish();
        return Ok(true);
    }
    if forest[WEST] && forest[EAST] && roads[NORTH] && roads[SOUTH] {
        let mut out = Painter::new(site);
        for (a, b) in [
            (p(1, 1), p(3, 1)),
            (p(5, 1), p(10, 1)),
            (p(11, 3), p(16, 3)),
            (p(17, 2), p(21, 2)),
        ] {
            out.line_ter(a, b, "t_trunk")?;
        }
        out.terrain(p(22, 2), "t_stump")?;
        out.terrain(p(0, 1), "t_improvised_shelter")?;
        out.resident(p(20, 3), "bandit");
        if one_in(&mut out.site.rng, 2) {
            out.resident(p(0, 1), "bandit");
        }
        out.finish();
        return Ok(true);
    }
    Ok(false)
}

pub(super) fn supplydrop(site: &mut Site<'_, '_>) -> Result<bool> {
    let mut out = Painter::new(site);
    let count = roll(&mut out.site.rng, 3, 7);
    for _ in 0..count {
        let Some(at) = out.random_passable() else {
            break;
        };
        out.furniture(at, Some("f_crate_c"))?;
        let mut total = 0;
        for _ in 0..4 {
            total += out.group_at(at, "map_extra_supplydrop")?;
        }
        if total == 0 {
            out.destroy(at)?;
        }
    }
    out.finish();
    Ok(true)
}

/// Apply one guard post variant to the road tile bordering a `bridgehead_ground`.
#[allow(dead_code)]
pub(crate) fn guard_post(site: &mut Site<'_, '_>, post: Post) -> Result<()> {
    let mut out = Painter::new(site);
    let (x0, x1, y0, y1, sign_edge, horizontal) = match post {
        Post::South => (3, 20, 12, 22, 23, true),
        Post::North => (3, 20, 1, 12, 0, true),
        Post::East => (13, 22, 3, 20, 23, false),
        Post::West => (1, 12, 3, 20, 0, false),
    };
    let num_mines = roll(&mut out.site.rng, 6, 20);
    for _ in 0..num_mines {
        let at = p(
            roll(&mut out.site.rng, x0, x1) as u16,
            roll(&mut out.site.rng, y0, y1) as u16,
        );
        let trap = if out.site.generated.map.at(at).is_some_and(diggable) {
            "tr_landmine_buried"
        } else {
            "tr_landmine"
        };
        out.trap(at, trap);
    }
    for _ in 0..num_mines {
        let at = p(
            roll(&mut out.site.rng, x0, x1) as u16,
            roll(&mut out.site.rng, y0, y1) as u16,
        );
        let has_trap = out
            .site
            .generated
            .map
            .initial_traps
            .iter()
            .any(|t| t.position == at);
        if !has_trap {
            let intensity = roll(&mut out.site.rng, 1, 3) as u8;
            out.field(at, FieldKind::Blood, intensity);
            if one_in(&mut out.site.rng, 10) {
                out.corpse(at)?;
                for q in around(at, 1) {
                    if one_in(&mut out.site.rng, 2) {
                        let g = roll(&mut out.site.rng, 1, 3) as u8;
                        out.field(q, FieldKind::GibsFlesh, g);
                    }
                }
            }
        }
    }
    let lane_a = roll(&mut out.site.rng, 3, 12) as u16;
    let lane_b = roll(&mut out.site.rng, 13, 20) as u16;
    let (s1, s2) = if horizontal {
        (p(lane_a, sign_edge), p(lane_b, sign_edge))
    } else {
        (p(sign_edge, lane_a), p(sign_edge, lane_b))
    };
    out.sign(s1, "DANGER!  MINEFIELD!")?;
    out.sign(s2, "DANGER!  MINEFIELD!")?;

    match post {
        Post::South => {
            for (a, b) in [(p(3, 4), p(3, 7)), (p(3, 7), p(9, 7)), (p(9, 4), p(9, 7))] {
                out.line_furn(a, b, "f_sandbag_half")?;
            }
            out.casings(p(6, 4), 3, "762_51_casing", 4)?;
            if one_in(&mut out.site.rng, 2) {
                out.vehicle(p(5, 3), "humvee", 270, 70, -1, None);
            }
            for (a, b) in [
                (p(15, 3), p(15, 6)),
                (p(15, 6), p(20, 6)),
                (p(20, 3), p(20, 6)),
            ] {
                out.line_furn(a, b, "f_sandbag_half")?;
            }
            out.casings(p(17, 4), 2, "223_casing", 4)?;
            if one_in(&mut out.site.rng, 2) {
                out.trail(p(17, 6), p(19, 3), FieldKind::Blood);
                out.group_at(p(17, 5), "mon_zombie_soldier_death_drops")?;
                out.corpse(p(17, 5))?;
            }
            for at in p(15, 5).line_to(p(20, 5)) {
                if one_in(&mut out.site.rng, 3) {
                    out.item(at, "stanag30", 1)?;
                }
            }
            out.line_ter(p(3, 9), p(20, 9), "t_fence_barbed")?;
            for x in 4..=20 {
                if one_in(&mut out.site.rng, 10) {
                    out.corpse(p(x, 9))?;
                    let intensity = roll(&mut out.site.rng, 1, 3) as u8;
                    out.field(p(x, 9), FieldKind::Blood, intensity);
                }
            }
        }
        Post::North => {
            out.line_furn(p(5, 15), p(10, 15), "f_sandbag_half")?;
            out.line_furn(p(13, 15), p(18, 15), "f_sandbag_half")?;
            out.line_ter(p(3, 13), p(20, 13), "t_fence_barbed")?;
            for x in 4..=20 {
                if one_in(&mut out.site.rng, 10) {
                    out.corpse(p(x, 13))?;
                    let intensity = roll(&mut out.site.rng, 1, 3) as u8;
                    out.field(p(x, 13), FieldKind::Blood, intensity);
                }
            }
            if one_in(&mut out.site.rng, 2) {
                out.trail(p(9, 15), p(11, 18), FieldKind::Blood);
                out.trail(p(11, 18), p(11, 21), FieldKind::Blood);
                for q in around(p(11, 21), 1) {
                    if one_in(&mut out.site.rng, 2) {
                        let g = roll(&mut out.site.rng, 1, 3) as u8;
                        out.field(q, FieldKind::GibsFlesh, g);
                    }
                }
                out.group_at(p(11, 21), "mon_zombie_soldier_death_drops")?;
                out.corpse(p(11, 21))?;
            }
            out.casings(p(9, 15), 2, "223_casing", 4)?;
            out.casings(p(15, 15), 2, "223_casing", 4)?;
            for at in p(5, 16).line_to(p(18, 16)) {
                if one_in(&mut out.site.rng, 3) {
                    out.item(at, "stanag30", 1)?;
                }
            }
            if one_in(&mut out.site.rng, 2) {
                out.vehicle(p(7, 19), "humvee", 0, 70, -1, None);
                out.vehicle(p(15, 20), "humvee", 180, 70, -1, None);
            }
        }
        Post::East => {
            for y in 3..=13 {
                out.furniture(p(0, y), Some("f_canvas_wall"))?;
                out.furniture(p(4, y), Some("f_canvas_wall"))?;
            }
            for x in 0..=4 {
                out.furniture(p(x, 3), Some("f_canvas_wall"))?;
                out.furniture(p(x, 13), Some("f_canvas_wall"))?;
            }
            out.furniture(p(4, 5), Some("f_canvas_door"))?;
            out.furniture(p(4, 11), Some("f_canvas_door"))?;
            for y in 4..=12 {
                for x in 1..=3 {
                    out.furniture(p(x, y), Some("f_fema_groundsheet"))?;
                }
            }
            for y in [4, 6, 8, 10, 12] {
                out.furniture(p(1, y), Some("f_makeshift_bed"))?;
            }
            for y in [4, 10, 12] {
                out.group_at(p(1, y), "army_bed")?;
            }
            if one_in(&mut out.site.rng, 3) {
                out.trail(p(1, 6), p(8, 6), FieldKind::Blood);
                out.field(p(1, 6), FieldKind::GibsFlesh, 1);
                out.vehicle(p(7, 7), "car_fbi", 0, 70, 1, None);
                for y in 6..=9 {
                    for x in 0..=8 {
                        out.furniture(p(x, y), None)?;
                    }
                }
                for y in 3..=13 {
                    if y != 7 && y != 8 {
                        out.furniture(p(10, y), Some("f_sandbag_half"))?;
                    }
                }
                for at in [p(11, 8), p(10, 8), p(11, 7)] {
                    let bags = roll(&mut out.site.rng, 5, 13) as u32;
                    let sand = roll(&mut out.site.rng, 3, 8) as u32;
                    out.item(at, "bag_canvas", bags)?;
                    out.item(at, "material_sand", sand)?;
                }
            } else {
                out.group_at(p(1, 6), "army_bed")?;
                out.group_at(p(1, 8), "army_bed")?;
                out.casings(p(9, 8), 2, "223_casing", 4)?;
                for at in p(9, 3).line_to(p(9, 13)) {
                    if one_in(&mut out.site.rng, 3) {
                        out.item(at, "stanag30", 1)?;
                    }
                }
                out.line_furn(p(10, 3), p(10, 13), "f_sandbag_half")?;
            }
            out.line_ter(p(12, 3), p(12, 13), "t_fence_barbed")?;
            out.line_ter(p(12, 16), p(12, 20), "t_fence_barbed")?;
            out.line_furn(p(10, 16), p(10, 20), "f_sandbag_half")?;
            for y in 16..=20 {
                out.furniture(p(0, y), Some("f_canvas_wall"))?;
                out.furniture(p(4, y), Some("f_canvas_wall"))?;
            }
            for x in 0..=4 {
                out.furniture(p(x, 16), Some("f_canvas_wall"))?;
                out.furniture(p(x, 20), Some("f_canvas_wall"))?;
            }
            out.furniture(p(4, 18), Some("f_canvas_door"))?;
            for y in 17..=19 {
                for x in 1..=3 {
                    out.furniture(p(x, y), Some("f_fema_groundsheet"))?;
                }
            }
            out.line_furn(p(1, 17), p(2, 17), "f_desk")?;
            out.furniture(p(1, 18), Some("f_chair"))?;
            out.casings(p(9, 18), 2, "223_casing", 4)?;
            for at in p(9, 16).line_to(p(9, 20)) {
                if one_in(&mut out.site.rng, 3) {
                    out.item(at, "stanag30", 1)?;
                }
            }
            for at in p(12, 3).line_to(p(12, 20)) {
                if one_in(&mut out.site.rng, 10) {
                    out.corpse(at)?;
                }
            }
        }
        Post::West => {
            out.vehicle(p(15, 11), "military_cargo_truck", 270, 70, 1, None);
            out.line_furn(p(14, 3), p(14, 8), "f_sandbag_half")?;
            out.line_furn(p(14, 17), p(14, 20), "f_sandbag_half")?;
            if one_in(&mut out.site.rng, 2) {
                out.trail(p(14, 5), p(17, 5), FieldKind::Blood);
                out.group_at(p(15, 5), "mon_zombie_soldier_death_drops")?;
                out.corpse(p(15, 5))?;
            }
            out.casings(p(15, 5), 2, "223_casing", 4)?;
            for at in p(15, 2).line_to(p(15, 8)) {
                if one_in(&mut out.site.rng, 3) {
                    out.item(at, "stanag30", 1)?;
                }
            }
            for at in [p(16, 18), p(16, 19)] {
                out.furniture(at, Some("f_crate_c"))?;
                let n = roll(&mut out.site.rng, 0, 5) as u32;
                out.item(at, "landmine", n)?;
            }
            out.furniture(p(17, 18), Some("f_crate_o"))?;
            out.furniture(p(20, 12), Some("f_crate_o"))?;
            out.furniture(p(21, 12), Some("f_firering"))?;
            out.furniture(p(22, 12), Some("f_tourist_table"))?;
            out.line_furn(p(23, 11), p(23, 13), "f_bench")?;
            out.line_furn(p(20, 14), p(21, 14), "f_camp_chair")?;
            let splinters = roll(&mut out.site.rng, 5, 10) as u32;
            out.item(p(21, 12), "splinter", splinters)?;
            if one_in(&mut out.site.rng, 3) {
                out.item(p(22, 12), "bottle_glass", 1)?;
                out.item(p(23, 11), "hatchet", 1)?;
                out.group_at(p(23, 12), "mon_zombie_soldier_death_drops")?;
                out.corpse(p(23, 12))?;
                let g = roll(&mut out.site.rng, 1, 3) as u8;
                out.field(p(23, 12), FieldKind::GibsFlesh, g);
                out.furniture(p(23, 13), None)?;
                let splinters = roll(&mut out.site.rng, 5, 10) as u32;
                out.item(p(23, 13), "splinter", splinters)?;
                for q in around(p(23, 12), 1) {
                    if one_in(&mut out.site.rng, 2) {
                        let b = roll(&mut out.site.rng, 1, 3) as u8;
                        out.field(q, FieldKind::Blood, b);
                    }
                }
                for y in 11..=13 {
                    for x in 19..=21 {
                        out.group(p(x, y), "trash_cart", RateRule::Loot(Some(80)))?;
                    }
                }
            } else {
                out.item(p(20, 11), "hatchet", 1)?;
                out.item(p(22, 12), "vodka", 1)?;
                out.item(p(20, 14), "acoustic_guitar", 1)?;
                out.group(p(20, 12), "trash_cart", RateRule::Loot(Some(80)))?;
            }
            for y in 4..=7 {
                out.furniture(p(20, y), Some("f_canvas_wall"))?;
                out.furniture(p(23, y), Some("f_canvas_wall"))?;
            }
            for x in 20..=23 {
                out.furniture(p(x, 4), Some("f_canvas_wall"))?;
                out.furniture(p(x, 7), Some("f_canvas_wall"))?;
            }
            out.furniture(p(21, 7), Some("f_canvas_door"))?;
            for y in 5..=6 {
                for x in 21..=22 {
                    out.furniture(p(x, y), Some("f_fema_groundsheet"))?;
                }
            }
            out.furniture(p(21, 5), Some("f_makeshift_bed"))?;
            out.group_at(p(21, 5), "army_bed")?;
            out.furniture(p(22, 6), Some("f_makeshift_bed"))?;
            out.group_at(p(22, 6), "army_bed")?;
        }
    }
    out.finish();
    Ok(())
}

/// No region map has type `bridgehead_ground`; see [`guard_post`].
pub(super) fn minefield(_site: &mut Site<'_, '_>) -> Result<bool> {
    Ok(false)
}

pub(super) fn roadworks(site: &mut Site<'_, '_>) -> Result<bool> {
    let roads = site.around.roads;
    let ns = roads[NORTH] && roads[SOUTH] && !roads[EAST] && !roads[WEST];
    let ew = roads[EAST] && roads[WEST] && !roads[NORTH] && !roads[SOUTH];
    if !ns && !ew {
        return Ok(false);
    }
    let mut out = Painter::new(site);
    let first = one_in(&mut out.site.rng, 2);
    let (
        lines,
        [bx0, bx1, by0, by1],
        [cx0, cx1, cy0, cy1],
        [vx0, vx1, vy0, vy1],
        [kx0, kx1, ky0, ky1],
    ) = if ns && first {
        (
            [
                (p(4, 0), p(11, 7)),
                (p(11, 8), p(11, 15)),
                (p(11, 16), p(4, 23)),
            ],
            [4, 9, 7, 16],
            [4, 7, 10, 16],
            [4, 6, 8, 10],
            [0, 4, if one_in(&mut out.site.rng, 2) { 1 } else { 21 }, 0],
        )
    } else if ns {
        (
            [
                (p(19, 0), p(12, 7)),
                (p(12, 8), p(12, 15)),
                (p(12, 16), p(19, 23)),
            ],
            [13, 19, 7, 16],
            [15, 18, 10, 14],
            [15, 19, 8, 10],
            [20, 24, if one_in(&mut out.site.rng, 2) { 1 } else { 21 }, 0],
        )
    } else if first {
        (
            [
                (p(0, 4), p(7, 11)),
                (p(8, 11), p(15, 11)),
                (p(16, 11), p(23, 4)),
            ],
            [7, 16, 4, 9],
            [8, 14, 3, 8],
            [6, 8, 4, 8],
            [if one_in(&mut out.site.rng, 2) { 1 } else { 21 }, 0, 0, 4],
        )
    } else {
        (
            [
                (p(0, 19), p(7, 12)),
                (p(8, 12), p(15, 12)),
                (p(16, 12), p(23, 19)),
            ],
            [7, 16, 13, 19],
            [8, 14, 14, 18],
            [6, 8, 14, 18],
            [if one_in(&mut out.site.rng, 2) { 1 } else { 21 }, 0, 20, 24],
        )
    };
    for (a, b) in lines {
        out.line_furn(a, b, "f_barricade_road")?;
    }
    let shape = roll(&mut out.site.rng, 1, 5);
    match shape {
        1 => {
            for x in bx0..=bx1 {
                for y in by0..=by1 {
                    let w = roll(&mut out.site.rng, 0, 99);
                    let id = if w < 15 {
                        "t_pit_shallow"
                    } else if w < 30 {
                        "t_dirt"
                    } else if w < 45 {
                        "t_dirtmound"
                    } else {
                        "t_pavement"
                    };
                    out.terrain(p(x as u16, y as u16), id)?;
                }
            }
        }
        2..=5 => {
            let rough = shape == 2 || shape == 4;
            let ter = if shape <= 3 {
                "t_pit_shallow"
            } else {
                "t_dirtmound"
            };
            let center = p(
                roll(&mut out.site.rng, cx0, cx1) as u16,
                roll(&mut out.site.rng, cy0, cy1) as u16,
            );
            let r = roll(&mut out.site.rng, 2, 4);
            for at in around(center, r) {
                let d = dist(center, at)
                    + if rough {
                        f64::from(roll(&mut out.site.rng, 0, 3))
                    } else {
                        0.0
                    };
                if d <= f64::from(r) {
                    out.terrain(at, ter)?;
                }
            }
        }
        _ => {}
    }
    for _ in 0..10 {
        let at = p(
            roll(&mut out.site.rng, bx0, bx1) as u16,
            roll(&mut out.site.rng, by0, by1) as u16,
        );
        out.item(at, "material_soil", 1)?;
    }
    let machine = roll(&mut out.site.rng, 1, 6);
    if machine == 1 || machine == 2 {
        let model = if machine == 1 {
            "road_roller"
        } else {
            "excavator"
        };
        let at = p(
            roll(&mut out.site.rng, vx0, vx1) as u16,
            roll(&mut out.site.rng, vy0, vy1) as u16,
        );
        let angle = (out.site.rng.below(8) as i32 * 45) % 360;
        out.vehicle(at, model, angle, -1, -1, None);
    }
    if one_in(&mut out.site.rng, 3) {
        let (x, y) = if ns {
            (
                roll(&mut out.site.rng, kx0, kx1),
                roll(&mut out.site.rng, ky0, ky0 + 1),
            )
        } else {
            (
                roll(&mut out.site.rng, kx0, kx0 + 1),
                roll(&mut out.site.rng, ky0, ky1),
            )
        };
        if let Some(at) = pt(x, y) {
            out.furniture(at, Some("f_crate_c"))?;
            out.group(at, "mine_equipment", RateRule::Loot(Some(100)))?;
        }
    }
    out.finish();
    Ok(true)
}

pub(super) fn mayhem(site: &mut Site<'_, '_>) -> Result<bool> {
    let mut out = Painter::new(site);
    match roll(&mut out.site.rng, 1, 3) {
        1 => {
            out.vehicle(p(18, 9), "car", 270, -1, -1, None);
            out.vehicle(p(20, 5), "4x4_car", 0, -1, -1, None);
            out.item(p(16, 10), "shot_hull", 1)?;
            out.corpse(p(16, 9))?;
            let b = roll(&mut out.site.rng, 1, 3) as u8;
            out.field(p(16, 9), FieldKind::Blood, b);
            out.casings(p(16, 3), 1, "9mm_casing", 2)?;
            out.trail(p(16, 3), p(23, 1), FieldKind::Blood);
            out.corpse(p(23, 1))?;
        }
        2 => {
            out.vehicle(p(18, 9), "limousine", 270, -1, -1, None);
            for at in [p(16, 9), p(16, 11), p(16, 12)] {
                out.corpse(at)?;
            }
            out.trail(p(16, 8), p(16, 12), FieldKind::Blood);
            out.casings(p(12, 11), 2, "223_casing", 3)?;
        }
        _ => {
            out.vehicle(p(18, 12), "car", 270, -1, -1, None);
            let b = roll(&mut out.site.rng, 1, 3) as u8;
            out.field(p(16, 15), FieldKind::Blood, b);
            out.item_damaged(p(16, 16), "wheel", 4)?;
            out.item(p(16, 16), "wrench", 1)?;
            if one_in(&mut out.site.rng, 2) {
                out.group_at(p(16, 15), "everyday_corpse")?;
                out.item(p(21, 15), "shot_hull", 1)?;
            } else {
                out.corpse(p(16, 15))?;
                out.trail(p(16, 13), p(16, 16), FieldKind::GibsFlesh);
                let g = roll(&mut out.site.rng, 1, 3) as u8;
                out.field(p(15, 15), FieldKind::GibsFlesh, g);
                out.casings(p(16, 15), 1, "9mm_casing", 2)?;
                let center = if one_in(&mut out.site.rng, 2) {
                    p(12, 12)
                } else {
                    p(12, 18)
                };
                for _ in 0..roll(&mut out.site.rng, 1, 3) {
                    if let Some(at) = out.random_in(center, 3, false) {
                        out.item(at, "corpse", 1)?;
                        let b = roll(&mut out.site.rng, 1, 3) as u8;
                        out.field(at, FieldKind::Blood, b);
                    }
                }
            }
        }
    }
    out.finish();
    Ok(true)
}

fn casings_blood(out: &mut Painter<'_, '_, '_>, loc: Point) -> Result<()> {
    if one_in(&mut out.site.rng, 2) {
        let b = roll(&mut out.site.rng, 1, 3) as u8;
        out.field(loc, FieldKind::Blood, b);
        if one_in(&mut out.site.rng, 2) {
            if let Some(rag) = out.random_in(loc, 3, false) {
                out.item(rag, "rag_bloody", 1)?;
            }
        }
        if one_in(&mut out.site.rng, 2) {
            let r = roll(&mut out.site.rng, 1, 4);
            if let Some(end) = out.random_in(loc, r, false) {
                out.trail(loc, end, FieldKind::Blood);
            }
        }
    }
    Ok(())
}

pub(super) fn casings(site: &mut Site<'_, '_>) -> Result<bool> {
    let mut out = Painter::new(site);
    let shared = out.roll_casings()?;
    let case = roll(&mut out.site.rng, 1, 4);
    let mut locs = Vec::new();
    match case {
        1 => {
            let loc = p(
                roll(&mut out.site.rng, 1, 22) as u16,
                roll(&mut out.site.rng, 1, 22) as u16,
            );
            let r = roll(&mut out.site.rng, 1, 2);
            for at in around(loc, r) {
                if one_in(&mut out.site.rng, 2) {
                    out.place_loot_copy(at, &shared)?;
                }
            }
            locs.push(loc);
        }
        2 => {
            for x in 0..SIDE as u16 {
                for y in 0..SIDE as u16 {
                    if one_in(&mut out.site.rng, 20) {
                        out.place_loot_copy(p(x, y), &shared)?;
                    }
                }
            }
        }
        3 => {
            let from = p(
                roll(&mut out.site.rng, 1, 22) as u16,
                roll(&mut out.site.rng, 1, 22) as u16,
            );
            let to = p(
                roll(&mut out.site.rng, 1, 22) as u16,
                roll(&mut out.site.rng, 1, 22) as u16,
            );
            for at in from.line_to(to) {
                if one_in(&mut out.site.rng, 2) {
                    out.place_loot_copy(at, &shared)?;
                    if one_in(&mut out.site.rng, 2) {
                        let b = roll(&mut out.site.rng, 1, 3) as u8;
                        out.field(at, FieldKind::Blood, b);
                    }
                }
            }
            locs.push(from);
            locs.push(to);
        }
        _ => {
            let first = p(
                roll(&mut out.site.rng, 1, 10) as u16,
                roll(&mut out.site.rng, 1, 10) as u16,
            );
            let second = p(
                roll(&mut out.site.rng, 1, 22) as u16,
                roll(&mut out.site.rng, 1, 22) as u16,
            );
            for loc in [first, second] {
                let items = out.roll_casings()?;
                let r = roll(&mut out.site.rng, 1, 2);
                for at in around(loc, r) {
                    if one_in(&mut out.site.rng, 2) {
                        out.place_loot_copy(at, &items)?;
                    }
                }
                locs.push(loc);
            }
        }
    }
    for _ in 0..rounds(&mut out.site.rng) {
        if let Some(at) = out.random_in(p(12, 12), 10, false) {
            out.group_at(at, "map_extra_casings")?;
        }
    }
    match case {
        1 => casings_blood(&mut out, locs[0])?,
        2 => {
            if one_in(&mut out.site.rng, 2) {
                let r = roll(&mut out.site.rng, 1, 10);
                if let Some(at) = out.random_in(p(12, 12), r, false) {
                    let b = roll(&mut out.site.rng, 1, 3) as u8;
                    out.field(at, FieldKind::Blood, b);
                    if one_in(&mut out.site.rng, 2) {
                        if let Some(rag) = out.random_in(at, 3, false) {
                            out.item(rag, "rag_bloody", 1)?;
                        }
                    }
                }
            }
        }
        3 => {
            if one_in(&mut out.site.rng, 2) {
                let b = roll(&mut out.site.rng, 1, 3) as u8;
                out.field(locs[0], FieldKind::Blood, b);
                if one_in(&mut out.site.rng, 2) {
                    if let Some(rag) = out.random_in(locs[1], 3, false) {
                        out.item(rag, "rag_bloody", 1)?;
                    }
                }
            }
        }
        _ => {
            casings_blood(&mut out, locs[0])?;
            casings_blood(&mut out, locs[1])?;
        }
    }
    out.finish();
    Ok(true)
}

pub(super) fn looters(site: &mut Site<'_, '_>) -> Result<bool> {
    let mut out = Painter::new(site);
    let center = p(
        roll(&mut out.site.rng, 5, 19) as u16,
        roll(&mut out.site.rng, 5, 19) as u16,
    );
    if one_in(&mut out.site.rng, 4) && out.passable(center) {
        out.corpse(center)?;
        for _ in 0..rounds(&mut out.site.rng) {
            if let Some(at) = out.random_in(center, 1, false) {
                let b = roll(&mut out.site.rng, 1, 3) as u8;
                out.field(at, FieldKind::Blood, b);
            }
        }
    }
    let count = roll(&mut out.site.rng, 1, 5);
    for _ in 0..count {
        let r = roll(&mut out.site.rng, 1, 4);
        let list: Vec<Point> = around(center, r)
            .filter(|&at| out.passable(at) && !out.is_gate(at))
            .collect();
        if list.is_empty() {
            continue;
        }
        let at = list[out.site.rng.below(list.len() as u64) as usize];
        let template = if one_in(&mut out.site.rng, 2) {
            "thug"
        } else {
            "bandit"
        };
        out.resident(at, template);
    }
    out.finish();
    Ok(true)
}

pub(super) fn corpses(site: &mut Site<'_, '_>) -> Result<bool> {
    let mut out = Painter::new(site);
    let num = roll(&mut out.site.rng, 1, 5);
    for _ in 0..num {
        let at = p(
            roll(&mut out.site.rng, 1, 23) as u16,
            roll(&mut out.site.rng, 1, 23) as u16,
        );
        if !out.passable(at) {
            continue;
        }
        let b = roll(&mut out.site.rng, 1, 3) as u8;
        out.field(at, FieldKind::Blood, b);
        out.group_at(at, "everyday_corpse")?;
        for q in around(at, 1) {
            if one_in(&mut out.site.rng, 2) {
                let b = roll(&mut out.site.rng, 1, 3) as u8;
                out.field(q, FieldKind::Blood, b);
            }
        }
    }
    if one_in(&mut out.site.rng, 10) && num <= 4 {
        let at = p(
            roll(&mut out.site.rng, 1, 23) as u16,
            roll(&mut out.site.rng, 1, 23) as u16,
        );
        out.group_at(at, "remains_human_generic")?;
        let g = roll(&mut out.site.rng, 1, 3) as u8;
        out.field(at, FieldKind::GibsFlesh, g);
        for q in around(at, 1) {
            if one_in(&mut out.site.rng, 2) {
                let g = roll(&mut out.site.rng, 1, 3) as u8;
                out.field(q, FieldKind::GibsFlesh, g);
            }
        }
        out.monster_group(at, "GROUP_STRAY_DOGS")?;
    }
    out.finish();
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What: `rounds` repeats `rng(1, 3)` on each loop test. Why: BN's
    /// `for (i = 0; i < rng(1, 3); i++)` gives 1/3, 4/9, 2/9. How: draw 9,000
    /// samples and check each bucket within ±200.
    #[test]
    fn the_trash_loop_rolls_its_limit_again() {
        let mut rng = Random(42);
        let mut counts = [0_i32; 4];
        for _ in 0..9000 {
            let n = rounds(&mut rng) as usize;
            assert!((1..=3).contains(&n));
            counts[n] += 1;
        }
        assert!((counts[1] - 3000).abs() <= 200, "{counts:?}");
        assert!((counts[2] - 4000).abs() <= 200, "{counts:?}");
        assert!((counts[3] - 2000).abs() <= 200, "{counts:?}");
    }

    /// What: each `guard_post` variant places mines inside its box (buried on
    /// diggable ground) and two `DANGER!  MINEFIELD!` signs on its rim. Why:
    /// no region map has `bridgehead_ground` yet, so `guard_post` is exercised
    /// directly. How: run all four variants on a 24x24 real-catalog grass map.
    #[test]
    fn a_minefield_has_its_mines_and_signs() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let (catalog, maps) = crate::Catalog::load_with_start_maps(&root).unwrap();
        let base = maps.build_populated(&catalog, "hayfield_end", 1).unwrap();
        for (post, (x0, x1, y0, y1), edge, horizontal) in [
            (Post::South, (3, 20, 12, 22), 23, true),
            (Post::North, (3, 20, 1, 12), 0, true),
            (Post::East, (13, 22, 3, 20), 23, false),
            (Post::West, (1, 12, 3, 20), 0, false),
        ] {
            let mut gen = crate::GeneratedMap {
                map: base.map.clone(),
                spawns: base.spawns.clone(),
            };
            let mut site = Site {
                catalog: &catalog,
                generated: &mut gen,
                rng: Random(7),
                around: super::super::Surroundings::default(),
                wave: crate::Wave::CURRENT,
            };
            guard_post(&mut site, post).unwrap();
            let traps = gen.map.initial_traps();
            assert!((1..=20).contains(&traps.len()), "{post:?}: {}", traps.len());
            for trap in traps {
                assert!(
                    (x0..=x1).contains(&trap.position.x) && (y0..=y1).contains(&trap.position.y),
                    "{post:?}: {:?}",
                    trap.position
                );
                let expected = if gen.map.at(trap.position).is_some_and(diggable) {
                    "tr_landmine_buried"
                } else {
                    "tr_landmine"
                };
                assert_eq!(trap.id, expected, "{post:?}");
            }
            let signs: Vec<_> = gen
                .map
                .annotations()
                .filter_map(|a| match &a.note {
                    Note::Sign(w) if w.source == "DANGER!  MINEFIELD!" => Some(a.position),
                    _ => None,
                })
                .collect();
            assert_eq!(signs.len(), 2, "{post:?}: {signs:?}");
            for pos in signs {
                let on_edge = if horizontal {
                    pos.y == edge
                } else {
                    pos.x == edge
                };
                assert!(on_edge, "{post:?}: {pos:?}");
            }
        }
    }
}
