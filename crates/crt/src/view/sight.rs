//! The only way from the world to the map data of a client. The session is
//! private to this file, so `scene.rs` cannot ask an unfiltered question.
//!
//! Terrain, furniture and marks follow `known`: with senses on, a square has
//! to be in sight. Anything that moves or can be picked up follows `sees`,
//! also in a game without senses, where the whole terrain is known.
use std::collections::BTreeMap;

use crt_core::{
    parallel::{par_map_range, Options, PoolKind},
    vehicles::Vehicle,
    Definition, Direction, DisplayedPart, Gaze, Item, Point, World,
};

use super::{
    campaign::{self, map_colors},
    flames::on_fire,
    marks::{Mark, Shape, Tone},
    scene::{
        Avatar, Body, Cell, Contents, Creature, Field, Ids, Past, Resident, Sprite, TileStyle,
        Trap, VehicleTile,
    },
    weather::field_look,
    Language, View,
};
use crate::controls::Session;

// Thread-pool wakeup on a 120x120 (14,400-cell) map costs more CPU and wall
// time than scanning sequentially (T=8: 4.05 ms CPU vs T=1: 1.25 ms CPU).
const PARALLEL_CELL_THRESHOLD: usize = 65_536;
const STRIP_ROWS: usize = 8;

pub(super) const SIDES: [Direction; 4] = [
    Direction::North,
    Direction::East,
    Direction::South,
    Direction::West,
];

/// Thread-safe tile snapshot holding borrowed BN ids before row-major interning.
pub(super) enum RawCell<'a> {
    Memory {
        at: Point,
        glyph: char,
        kind: u16,
        vehicle: Option<Box<RawVehicleTile<'a>>>,
    },
    Shown {
        at: Point,
        terrain: RawSprite<'a>,
        furniture: Option<RawSprite<'a>>,
        contents: Option<RawContents<'a>>,
        dim: bool,
    },
}

pub(super) struct RawSprite<'a> {
    id: &'a str,
    glyph: char,
    links: u8,
}

/// Whether two equal things, or two of one group such as the counters and the
/// sink of a kitchen, join their pictures. BN lets a group decide alone.
pub(super) fn joined(here: &Definition, next: &Definition) -> bool {
    here.id == next.id || (here.connect_group.is_some() && here.connect_group == next.connect_group)
}

/// What furniture that stands alone puts its back to.
pub(super) fn wall(def: &Definition) -> bool {
    ["WALL", "WINDOW", "DOOR"]
        .iter()
        .any(|&flag| def.flags.contains(flag))
}

/// Whether a seat on this square turns to a workbench.
pub(super) fn aligns((ground, object): (Option<&Definition>, Option<&Definition>)) -> bool {
    [ground, object]
        .into_iter()
        .flatten()
        .any(|def| def.flags.contains("ALIGN_WORKBENCH"))
}

/// The turn of furniture without equal neighbors in bits 4 and 5, from the
/// sides with a workbench, which it faces, or else with a wall behind it.
/// BN cata_tiles::get_tile_values_with_ter.
pub(super) fn aligned(benches: u8, walls: u8) -> u8 {
    let turn = match if benches == 0 { walls } else { benches } {
        4 | 14 => 2,
        2 | 5 | 6 | 7 => 1,
        8 | 12 | 13 => 3,
        _ => 0,
    };
    (if benches == 0 { turn } else { (turn + 2) % 4 }) << 4
}

pub(super) struct RawContents<'a> {
    vehicle: Option<Box<RawVehicleTile<'a>>>,
    item: Option<&'a str>,
    more_items: bool,
    trap: Option<RawTrap<'a>>,
    field: Option<RawField<'a>>,
}

pub(super) struct RawVehicleTile<'a> {
    facing: Direction,
    moving: bool,
    shown: DisplayedPart<'a>,
}

impl RawVehicleTile<'_> {
    fn intern(self, ids: &mut Ids) -> VehicleTile {
        VehicleTile {
            facing: self.facing,
            part: ids.id(self.shown.part),
            looks: self.shown.looks.iter().map(|id| ids.id(id)).collect(),
            glyph: self.shown.glyph,
            color: map_colors(self.shown.color).0,
            seed: self.shown.seed,
            laden: self.shown.laden,
            moving: self.moving,
            broken: self.shown.broken,
            open: self.shown.open,
        }
    }
}

struct RawTrap<'a> {
    id: &'a str,
    glyph: char,
    dangerous: bool,
}

struct RawField<'a> {
    id: &'a str,
    fallback: Option<&'a str>,
    glyph: char,
    tone: Tone,
    level: u8,
    links: u8,
    covers: bool,
}

impl RawCell<'_> {
    /// Intern ids in the exact declaration order of `Scene`/`Contents`.
    pub(super) fn intern(self, ids: &mut Ids, past: &mut Past) -> Cell {
        match self {
            Self::Memory {
                at,
                glyph,
                kind,
                vehicle,
            } => {
                let mut cell = past.cell(at, glyph, kind, ids);
                if let (Cell::Memory { vehicle: slot, .. }, Some(v)) = (&mut cell, vehicle) {
                    *slot = Some(v.intern(ids));
                }
                cell
            }
            Self::Shown {
                at,
                terrain,
                furniture,
                contents,
                dim,
            } => Cell::Shown {
                at,
                dim,
                terrain: Sprite {
                    id: ids.id(terrain.id),
                    glyph: terrain.glyph,
                    links: terrain.links,
                },
                furniture: furniture.map(|f| Sprite {
                    id: ids.id(f.id),
                    glyph: f.glyph,
                    links: f.links,
                }),
                contents: contents.map(|c| {
                    // Intern the vehicle before the item, the trap and the field.
                    let vehicle = c.vehicle.map(|v| v.intern(ids));
                    Contents {
                        item: c.item.map(|id| ids.id(id)),
                        more_items: c.more_items,
                        trap: c.trap.map(|t| Trap {
                            id: ids.id(t.id),
                            glyph: t.glyph,
                            dangerous: t.dangerous,
                        }),
                        field: c.field.map(|f| Field {
                            id: ids.id(f.id),
                            fallback: f.fallback.map(|id| ids.id(id)),
                            glyph: f.glyph,
                            tone: f.tone,
                            level: f.level,
                            links: f.links,
                            covers: f.covers,
                        }),
                        vehicle,
                    }
                }),
            },
        }
    }
}

pub(super) struct Seen<'s, 'a> {
    game: &'s Session<'a>,
    /// One answer of `World::can_see` per square, row by row. Links ask for
    /// each square several times, and one answer can cost a line of sight.
    sight: Vec<bool>,
    /// Active-zone vehicle tile index built once per frame (first vehicle wins).
    vehicles: BTreeMap<(u16, u16), &'s Vehicle>,
    /// The eyes, at the corner after a peek.
    gaze: Gaze<'s, 'a>,
}

impl<'s, 'a> Seen<'s, 'a> {
    pub fn new(game: &'s Session<'a>) -> Self {
        Self::new_with_options(game, Options::new(PoolKind::Turn))
    }

    pub(super) fn new_with_options(game: &'s Session<'a>, opts: Options) -> Self {
        let world = &game.mission.world;
        let (width, height) = (world.map().width(), world.map().height());
        let gaze = world.gaze();
        let total = usize::from(width) * usize::from(height);
        let sight = if world.senses_enabled() && !world.debug_clairvoyance() {
            let mut grid = vec![false; total];
            if width > 0 && height > 0 {
                let from = gaze.from();
                let radius = gaze.max_sight_range();
                let min_x = from.x.saturating_sub(radius);
                let max_x = from.x.saturating_add(radius).min(width - 1);
                let min_y = from.y.saturating_sub(radius);
                let max_y = from.y.saturating_add(radius).min(height - 1);
                let span_y = usize::from(max_y - min_y) + 1;
                if total >= PARALLEL_CELL_THRESHOLD && opts.threads > 1 {
                    let rows = par_map_range(span_y, opts.with_grain(STRIP_ROWS), |offset| {
                        let y = min_y + offset as u16;
                        (min_x..=max_x)
                            .map(|x| gaze.sees(Point { x, y }))
                            .collect::<Vec<_>>()
                    });
                    for (offset, row_vals) in rows.into_iter().enumerate() {
                        let row = usize::from(min_y + offset as u16) * usize::from(width);
                        for (dx, seen) in row_vals.into_iter().enumerate() {
                            grid[row + usize::from(min_x) + dx] = seen;
                        }
                    }
                } else {
                    for y in min_y..=max_y {
                        let row = usize::from(y) * usize::from(width);
                        for x in min_x..=max_x {
                            grid[row + usize::from(x)] = gaze.sees(Point { x, y });
                        }
                    }
                }
            }
            grid
        } else if total >= PARALLEL_CELL_THRESHOLD && opts.threads > 1 {
            par_map_range(usize::from(height), opts.with_grain(STRIP_ROWS), |y| {
                let y = y as u16;
                (0..width)
                    .map(|x| gaze.sees(Point { x, y }))
                    .collect::<Vec<_>>()
            })
            .into_iter()
            .flatten()
            .collect()
        } else {
            (0..height)
                .flat_map(|y| (0..width).map(move |x| Point { x, y }))
                .map(|at| gaze.sees(at))
                .collect()
        };
        let zone = world.active_zone();
        let mut vehicles: BTreeMap<(u16, u16), &'s Vehicle> = BTreeMap::new();
        for v in world.vehicles().filter(|v| v.zone == zone) {
            for at in v.parts.iter().filter_map(|part| v.position(part.offset)) {
                vehicles.entry((at.y, at.x)).or_insert(v);
            }
        }
        Self {
            game,
            sight,
            vehicles,
            gaze,
        }
    }

    pub(super) fn mission(&self) -> &'s crate::mission::Mission<'a> {
        &self.game.mission
    }

    pub(super) fn gaze(&self) -> &Gaze<'s, 'a> {
        &self.gaze
    }

    /// The kinds of what is remembered, none of them drawn yet.
    pub(super) fn past(&self) -> Past<'a> {
        Past::new(self.world())
    }

    pub(super) fn world(&self) -> &'s World<'a> {
        &self.game.mission.world
    }

    /// How to draw the ids of a scene with a tileset that lacks them. This
    /// is BN's data on the ids alone, nothing about the map.
    pub fn tile_styles(&self, ids: &[String]) -> BTreeMap<String, TileStyle> {
        let catalog = self.world().map().catalog();
        ids.iter()
            .filter_map(|id| {
                if let Some(mutation) = id.strip_prefix("mutation_") {
                    let mutation = mutation.strip_prefix("active_").unwrap_or(mutation);
                    let kinds = catalog.overlay_kinds(mutation);
                    let style = TileStyle {
                        kinds,
                        ..TileStyle::default()
                    };
                    return (!style.kinds.is_empty()).then(|| (id.clone(), style));
                }
                let look = catalog.tile_look(id)?;
                let style = TileStyle {
                    tiles: look.tiles.clone(),
                    glyph: look.symbol,
                    color: map_colors(&look.color).0,
                    walk: crt_core::Map::plain_footing(catalog, id),
                    roof: catalog.terrain(id).is_some_and(|t| t.roof.is_some()),
                    kinds: Vec::new(),
                };
                Some((id.clone(), style))
            })
            .collect()
    }

    fn sees(&self, at: Point) -> bool {
        let (width, _) = self.size();
        at.x < width
            && self
                .sight
                .get(usize::from(at.y) * usize::from(width) + usize::from(at.x))
                .is_some_and(|&seen| seen)
    }

    fn known(&self, at: Point) -> bool {
        !self.world().senses_enabled() || self.sees(at)
    }

    pub fn size(&self) -> (u16, u16) {
        (self.world().map().width(), self.world().map().height())
    }

    pub fn zone(&self) -> &str {
        self.world().active_zone()
    }

    pub fn floor(&self) -> i8 {
        self.world().elevation()
    }

    pub fn focus(&self) -> Option<Point> {
        self.game.aim.map(|aim| aim.target)
    }

    /// Set the bit of every side whose neighbour is known and matches.
    fn links(&self, at: Point, matches: impl Fn(Direction, Point) -> bool) -> u8 {
        SIDES
            .into_iter()
            .enumerate()
            .filter(|&(_, dir)| {
                at.neighbor(dir)
                    .is_some_and(|next| self.known(next) && matches(dir, next))
            })
            .fold(0, |mask, (bit, _)| mask | 1 << bit)
    }

    /// Project all cells row-by-row, optionally across row strips.
    pub(super) fn raw_cells(&self, opts: Options) -> Vec<RawCell<'_>> {
        let (width, height) = self.size();
        let total = usize::from(width) * usize::from(height);
        if total >= PARALLEL_CELL_THRESHOLD && opts.threads > 1 {
            par_map_range(usize::from(height), opts.with_grain(STRIP_ROWS), |y| {
                let y = y as u16;
                (0..width)
                    .filter_map(|x| self.raw_cell(Point { x, y }))
                    .collect::<Vec<_>>()
            })
            .into_iter()
            .flatten()
            .collect()
        } else if self.world().senses_enabled() {
            // Merge visible squares and remembered squares in ascending
            // row-major index order without touching unseen empty tiles.
            let w = usize::from(width);
            let map = self.world().map();
            let mut out = Vec::new();
            let mut mem = self.world().remembered_entries().peekable();
            for (idx, &seen) in self.sight.iter().enumerate() {
                if !seen {
                    continue;
                }
                while let Some(&(mem_idx, glyph, kind)) = mem.peek() {
                    let mem_i = mem_idx as usize;
                    if mem_i > idx {
                        break;
                    }
                    mem.next();
                    if mem_i < idx && mem_i < total {
                        let at = Point {
                            x: (mem_i % w) as u16,
                            y: (mem_i / w) as u16,
                        };
                        if map.at(at).is_some() {
                            out.push(self.raw_memory(at, glyph, kind));
                        }
                    }
                }
                let at = Point {
                    x: (idx % w) as u16,
                    y: (idx / w) as u16,
                };
                if let Some(cell) = self.raw_shown(at) {
                    out.push(cell);
                }
            }
            for (mem_idx, glyph, kind) in mem {
                let mem_i = mem_idx as usize;
                if mem_i >= total {
                    break;
                }
                let at = Point {
                    x: (mem_i % w) as u16,
                    y: (mem_i / w) as u16,
                };
                if map.at(at).is_some() {
                    out.push(self.raw_memory(at, glyph, kind));
                }
            }
            out
        } else {
            (0..height)
                .flat_map(|y| (0..width).map(move |x| Point { x, y }))
                .filter_map(|at| self.raw_shown(at))
                .collect()
        }
    }

    fn raw_memory(&self, at: Point, glyph: char, kind: u16) -> RawCell<'_> {
        let vehicle = self.world().remembered_vehicle(at).and_then(|mem| {
            Some(Box::new(RawVehicleTile {
                facing: mem.facing,
                moving: false,
                shown: self.world().remembered_vehicle_look(mem)?,
            }))
        });
        RawCell::Memory {
            at,
            glyph,
            kind,
            vehicle,
        }
    }

    fn raw_cell(&self, at: Point) -> Option<RawCell<'_>> {
        let map = self.world().map();
        map.at(at)?;
        if !self.known(at) {
            let glyph = self.world().remembered(at)?;
            let kind = self.world().remembered_kind(at);
            return Some(self.raw_memory(at, glyph, kind));
        }
        self.raw_shown(at)
    }

    fn raw_shown(&self, at: Point) -> Option<RawCell<'_>> {
        let map = self.world().map();
        let cell = map.at(at)?;
        let terrain = RawSprite {
            id: &cell.terrain.id,
            glyph: cell.terrain.symbol,
            links: self.links(at, |dir, next| {
                map.at(next)
                    .is_some_and(|c| c.terrain.id == cell.terrain.id || map.connects(at, dir))
            }),
        };
        let furniture = cell.furniture.map(|def| RawSprite {
            id: &def.id,
            glyph: def.symbol,
            links: {
                let near = |next: Point| map.at(next).map(|c| (c.terrain, c.furniture));
                let links = self.links(at, |_, next| {
                    near(next).is_some_and(|(_, f)| f.is_some_and(|f| joined(def, f)))
                });
                let side = |square: &dyn Fn(&Definition, Option<&Definition>) -> bool| {
                    self.links(at, |_, next| near(next).is_some_and(|(t, f)| square(t, f)))
                };
                let bench = |f: &Definition| map.catalog().is_workbench(&f.id);
                match links {
                    0 => aligned(
                        if aligns((Some(cell.terrain), Some(def))) {
                            side(&|_, f| f.is_some_and(bench))
                        } else {
                            0
                        },
                        side(&|t, f| wall(t) || f.is_some_and(wall)),
                    ),
                    _ => links,
                }
            },
        });
        Some(RawCell::Shown {
            at,
            terrain,
            furniture,
            contents: self.sees(at).then(|| self.raw_contents(at)),
            dim: self.sees(at) && self.gaze.dim(at),
        })
    }

    /// Convert a persisted vehicle memory entry into a `VehicleTile`.
    pub(super) fn remembered_vehicle_tile(
        &self,
        mem: &crt_core::RememberedVehicle,
        ids: &mut Ids,
    ) -> Option<VehicleTile> {
        Some(
            RawVehicleTile {
                facing: mem.facing,
                moving: false,
                shown: self.world().remembered_vehicle_look(mem)?,
            }
            .intern(ids),
        )
    }

    /// `above` is for a square that shows through the air of a higher floor.
    pub(super) fn vehicle_tile(
        &self,
        v: &Vehicle,
        at: Point,
        above: bool,
        ids: &mut Ids,
    ) -> Option<VehicleTile> {
        self.raw_vehicle(v, at, above).map(|tile| tile.intern(ids))
    }

    fn raw_vehicle<'v>(
        &'v self,
        v: &'v Vehicle,
        at: Point,
        above: bool,
    ) -> Option<RawVehicleTile<'v>> {
        Some(RawVehicleTile {
            facing: v.facing,
            moving: v.speed != 0,
            shown: self.world().displayed_part(v, at, above)?,
        })
    }

    fn raw_contents(&self, at: Point) -> RawContents<'_> {
        let world = self.world();
        let vehicle = self
            .vehicles
            .get(&(at.y, at.x))
            .and_then(|v| self.raw_vehicle(v, at, false))
            .map(Box::new);
        // The battery that the mission asks for shows also in a container.
        let objective = matches!(world.items_at(at), [(Item::Battery, _), ..])
            && (!super::mapgen_area(&self.game.mission)
                || self.game.mission.sector_battery == Some(at));
        // The battery alone: what else lies there stays unseen.
        let items = if self.gaze.can_look_into(at) {
            world.items_at(at)
        } else if objective {
            &world.items_at(at)[..1]
        } else {
            &[]
        };
        RawContents {
            item: items.first().map(|&(item, _)| world.item_id(item)),
            more_items: items.len() > 1,
            trap: self
                .gaze
                .known_trap(at)
                .filter(|_| vehicle.is_none())
                .map(|trap| RawTrap {
                    id: &trap.id,
                    glyph: trap.symbol,
                    dangerous: self.gaze.dangerous_trap(at),
                }),
            field: self.raw_field(at),
            vehicle,
        }
    }

    fn raw_field(&self, at: Point) -> Option<RawField<'_>> {
        let (kind, level) = self.world().shown_field(at)?;
        let look = field_look(kind);
        Some(RawField {
            id: look.id,
            fallback: look.fallback,
            glyph: look.glyph,
            tone: look.tone,
            level,
            covers: look.covers,
            links: self.links(at, |_, next| {
                self.sees(next)
                    && self
                        .world()
                        .shown_field(next)
                        .is_some_and(|(k, _)| k == kind)
            }),
        })
    }

    pub fn bodies<'b>(&'b self, ids: &'b mut Ids) -> impl Iterator<Item = Body> + 'b {
        let corpses = self.world().corpses();
        let shown =
            corpses.filter(|c| self.sees(c.position) && self.gaze.can_look_into(c.position));
        shown.map(|c| Body {
            at: c.position,
            id: ids.id(&c.monster),
            rises: c.revive_at.is_some() && !c.pulped,
        })
    }

    pub fn npcs<'b>(&'b self, ids: &'b mut Ids) -> impl Iterator<Item = Resident> + 'b {
        self.world()
            .npcs()
            .filter(|n| n.zone == self.zone() && n.alive() && self.sees(n.position))
            .map(move |n| Resident {
                at: n.position,
                seed: n.id,
                hostile: n.hostile,
                figure: self.resident_figure(n.id, ids),
            })
    }

    pub fn monsters<'b>(&'b self, ids: &'b mut Ids) -> impl Iterator<Item = Creature> + 'b {
        let view = View {
            language: Language::default(),
            color: false,
        };
        self.world()
            .monsters()
            .iter()
            .filter(|m| self.gaze.sees_creature(m))
            .map(move |m| Creature {
                at: m.position,
                id: ids.id(m.kind.id()),
                seed: m.visual_seed(),
                glyph: view.enemy(&self.game.mission, m.kind).0,
                burning: on_fire(self.world(), m),
            })
    }

    pub fn avatar(&self, ids: &mut Ids) -> Avatar {
        Avatar {
            at: self.world().player(),
            facing: self.world().facing(),
            face_left: self.world().face_left(),
            figure: self.own_figure(ids),
        }
    }

    /// The suggested route, row by row. The planner also uses squares that
    /// the survivor has never seen. They are dropped here.
    pub fn route(&self) -> Vec<Mark> {
        let exits = campaign::exits(&self.game.mission);
        let mut path: Vec<_> = View::guide(self.game, &exits)
            .into_iter()
            .flat_map(|guide| guide.path)
            .filter(|&at| self.known(at))
            .collect();
        path.sort_unstable_by_key(|at| (at.y, at.x));
        path.into_iter()
            .map(|at| Mark {
                at,
                shape: Shape::Dot { size: 6 },
                tone: Tone::Warn,
                glyph: None,
            })
            .collect()
    }

    /// Every other sign in drawing order. Nonvisual senses and the player's
    /// cursor can mark a square without revealing its terrain.
    pub fn marks(&self) -> Vec<Mark> {
        let mission = &self.game.mission;
        let world = self.world();
        let frame = |at, tone, glyph| Mark {
            at,
            shape: Shape::Frame,
            tone,
            glyph,
        };
        let exits = SIDES
            .into_iter()
            .filter(|_| !mission.scenario_world())
            .filter_map(|to| {
                let chosen = self.game.guide_exit == Some(to);
                Some(Mark {
                    at: mission.region_exit(to)?,
                    shape: Shape::Arrow { to },
                    tone: if chosen { Tone::Warn } else { Tone::Good },
                    glyph: None,
                })
            });
        let stair = self
            .game
            .guide_stair
            .filter(|&at| !mission.scenario_world() && at != world.player())
            .map(|at| frame(at, Tone::Warn, None));
        let gate = mission.sector_gate();
        let goals = [mission.target(), gate].into_iter().flatten().map(|at| {
            let relay = at == mission.relay || Some(at) == gate;
            frame(at, Tone::Good, relay.then_some('>'))
        });
        let charges = world
            .active_explosives()
            .iter()
            .filter(|charge| self.sees(charge.position))
            .map(|charge| frame(charge.position, Tone::Danger, Some('!')));
        let aim = self.focus();
        let line = aim.map(|target| world.shot_line(target));
        // The two walls of a closed corner stand where the flight ends.
        let walls = match line.as_ref().and_then(|line| line.stop) {
            Some(crt_core::ShotStop::Corner { walls, .. }) => Some(walls),
            _ => None,
        };
        let walls = walls
            .into_iter()
            .flatten()
            .map(|at| frame(at, Tone::Danger, Some('×')));
        let path = line
            .into_iter()
            .flat_map(|line| line.reach)
            .map(|at| Mark {
                at,
                shape: Shape::Dot { size: 4 },
                tone: Tone::Danger,
                glyph: None,
            })
            .chain(walls);
        let turrets = self.game.turret_aim().map(|aim| aim.paths(world));
        let mut fire: Vec<_> = turrets.into_iter().flatten().collect();
        fire.sort_unstable_by_key(|at| (at.y, at.x));
        let fire = fire.into_iter().map(|at| Mark {
            at,
            shape: Shape::Dot { size: 4 },
            tone: Tone::Danger,
            glyph: None,
        });
        let mut contacts = world.warmth();
        let electric = world.electrosense();
        if !electric.is_empty() {
            contacts.extend(electric);
            contacts.sort_unstable_by_key(|at| (at.y, at.x));
            contacts.dedup();
        }
        exits
            .chain(stair)
            .chain(goals)
            .chain(charges)
            .chain(path)
            .chain(fire)
            .filter(|mark| self.known(mark.at))
            // Warmth shows through darkness and electric signals through walls.
            .chain(
                contacts
                    .into_iter()
                    .map(|at| frame(at, Tone::Danger, Some('?'))),
            )
            // The survivor hears a step in a square that they cannot see.
            .chain(world.footfalls().map(|at| Mark {
                at,
                shape: Shape::Dot { size: 6 },
                tone: Tone::Warn,
                glyph: Some('?'),
            }))
            .chain(aim.map(|at| frame(at, Tone::Danger, None)))
            .chain(
                sensed(world)
                    .into_iter()
                    .map(|at| frame(at, Tone::Warn, Some('?'))),
            )
            .chain(super::panels::autodrive_mark(self.game))
            .collect()
    }
}

/// The squares out of sight where the antennae feel a creature.
fn sensed(world: &World) -> Vec<Point> {
    let here = world.player();
    (here.y.saturating_sub(5)..=here.y + 5)
        .flat_map(|y| (here.x.saturating_sub(5)..=here.x + 5).map(move |x| Point { x, y }))
        .filter(|&at| world.antennae_sense(at))
        .collect()
}
