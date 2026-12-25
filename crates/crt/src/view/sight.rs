//! The only way from the world to the map data of a client. The session is
//! private to this file, so `scene.rs` cannot ask an unfiltered question.
//!
//! Terrain, furniture and marks follow `known`: with senses on, a square has
//! to be in sight. Anything that moves or can be picked up follows `sees`,
//! also in a game without senses, where the whole terrain is known.
use std::{cell::RefCell, collections::BTreeMap};

use crt_core::{vehicles::Vehicle, Direction, Gaze, Item, Point, World};

use super::{
    campaign,
    flames::on_fire,
    marks::{Mark, Shape, Tone},
    scene::{
        Avatar, Body, Cell, Contents, Creature, Field, Id, Ids, Part, Resident, Sprite, Trap,
        VehicleTile,
    },
    weather::field_look,
    Language, View,
};
use crate::controls::Session;

pub(super) const SIDES: [Direction; 4] = [
    Direction::North,
    Direction::East,
    Direction::South,
    Direction::West,
];

pub(super) struct Seen<'s, 'a> {
    game: &'s Session<'a>,
    /// One answer of `World::can_see` per square, row by row. Links ask for
    /// each square several times, and one answer can cost a line of sight.
    sight: Vec<bool>,
    /// Active-zone vehicle tile index built once per frame (first vehicle wins).
    vehicles: BTreeMap<(u16, u16), (&'s Vehicle, Vec<usize>)>,
    /// The eyes, at the corner after a peek.
    gaze: Gaze<'s, 'a>,
    ids: RefCell<Ids>,
}

impl<'s, 'a> Seen<'s, 'a> {
    pub fn new(game: &'s Session<'a>) -> Self {
        let world = &game.mission.world;
        let (width, height) = (world.map().width(), world.map().height());
        let gaze = world.gaze();
        let sight = if world.senses_enabled() {
            let mut grid = vec![false; usize::from(width) * usize::from(height)];
            if width > 0 && height > 0 {
                let from = gaze.from();
                let radius = gaze.max_sight_range();
                let min_x = from.x.saturating_sub(radius);
                let max_x = from.x.saturating_add(radius).min(width - 1);
                let min_y = from.y.saturating_sub(radius);
                let max_y = from.y.saturating_add(radius).min(height - 1);
                for y in min_y..=max_y {
                    let row = usize::from(y) * usize::from(width);
                    for x in min_x..=max_x {
                        grid[row + usize::from(x)] = gaze.sees(Point { x, y });
                    }
                }
            }
            grid
        } else {
            (0..height)
                .flat_map(|y| (0..width).map(move |x| Point { x, y }))
                .map(|at| gaze.sees(at))
                .collect()
        };
        let zone = world.active_zone();
        let mut vehicles: BTreeMap<(u16, u16), (&'s Vehicle, Vec<usize>)> = BTreeMap::new();
        for v in world.vehicles().filter(|v| v.zone == zone) {
            for (idx, part) in v.parts.iter().enumerate() {
                let Some(at) = v.position(part.offset) else {
                    continue;
                };
                let entry = vehicles
                    .entry((at.y, at.x))
                    .or_insert_with(|| (v, Vec::new()));
                if std::ptr::eq(entry.0, v) {
                    entry.1.push(idx);
                }
            }
        }
        Self {
            game,
            sight,
            vehicles,
            gaze,
            ids: RefCell::default(),
        }
    }

    pub(super) fn mission(&self) -> &'s crate::mission::Mission<'a> {
        &self.game.mission
    }

    pub(super) fn gaze(&self) -> &Gaze<'s, 'a> {
        &self.gaze
    }

    pub(super) fn world(&self) -> &'s World<'a> {
        &self.game.mission.world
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

    pub(super) fn id(&self, name: &str) -> Id {
        self.ids.borrow_mut().id(name)
    }

    pub(super) fn item(&self, item: Item) -> Id {
        self.id(self.world().item_id(item))
    }

    pub fn into_ids(self) -> Ids {
        self.ids.into_inner()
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

    pub fn cell(&self, at: Point) -> Option<Cell> {
        let map = self.world().map();
        let cell = map.at(at)?;
        if !self.known(at) {
            let glyph = self.world().remembered(at)?;
            return Some(Cell::Memory { at, glyph });
        }
        let terrain = Sprite {
            id: self.id(&cell.terrain.id),
            glyph: cell.terrain.symbol,
            links: self.links(at, |dir, next| {
                map.at(next)
                    .is_some_and(|c| c.terrain.id == cell.terrain.id || map.connects(at, dir))
            }),
        };
        let furniture = cell.furniture.map(|def| Sprite {
            id: self.id(&def.id),
            glyph: def.symbol,
            links: self.links(at, |_, next| {
                map.at(next)
                    .and_then(|c| c.furniture)
                    .is_some_and(|f| f.id == def.id)
            }),
        });
        Some(Cell::Shown {
            at,
            terrain,
            furniture,
            contents: self.sees(at).then(|| self.contents(at)),
        })
    }

    pub(super) fn vehicle_tile(&self, v: &Vehicle, at: Point) -> VehicleTile {
        VehicleTile {
            facing: v.facing,
            parts: v
                .parts
                .iter()
                .filter(|part| v.position(part.offset) == Some(at))
                .map(|part| Part {
                    id: self.id(&part.part),
                    broken: part.hp == 0,
                    open: part.systems.is_open(),
                })
                .collect(),
            origin: at == v.origin,
        }
    }

    fn contents(&self, at: Point) -> Contents {
        let world = self.world();
        let vehicle = self
            .vehicles
            .get(&(at.y, at.x))
            .map(|(v, indices)| VehicleTile {
                facing: v.facing,
                parts: indices
                    .iter()
                    .map(|&idx| {
                        let part = &v.parts[idx];
                        Part {
                            id: self.id(&part.part),
                            broken: part.hp == 0,
                            open: part.systems.is_open(),
                        }
                    })
                    .collect(),
                origin: at == v.origin,
            });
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
        Contents {
            item: items.first().map(|&(item, _)| self.item(item)),
            more_items: items.len() > 1,
            trap: self
                .gaze
                .known_trap(at)
                .filter(|_| vehicle.is_none())
                .map(|trap| Trap {
                    id: self.id(&trap.id),
                    glyph: trap.symbol,
                    dangerous: self.gaze.dangerous_trap(at),
                }),
            field: self.field(at),
            vehicle,
        }
    }

    fn field(&self, at: Point) -> Option<Field> {
        let (kind, level) = self.world().shown_field(at)?;
        let look = field_look(kind);
        Some(Field {
            id: self.id(look.id),
            fallback: look.fallback.map(|id| self.id(id)),
            glyph: look.glyph,
            tone: look.tone,
            level,
            links: self.links(at, |_, next| {
                self.sees(next)
                    && self
                        .world()
                        .shown_field(next)
                        .is_some_and(|(k, _)| k == kind)
            }),
        })
    }

    pub fn bodies(&self) -> impl Iterator<Item = Body> + '_ {
        let corpses = self.world().corpses();
        let shown =
            corpses.filter(|c| self.sees(c.position) && self.gaze.can_look_into(c.position));
        shown.map(|c| Body {
            at: c.position,
            id: self.id(&c.monster),
            rises: c.revive_at.is_some() && !c.pulped,
        })
    }

    pub fn npcs(&self) -> impl Iterator<Item = Resident> + '_ {
        self.world()
            .npcs()
            .filter(|n| n.zone == self.zone() && n.alive() && self.sees(n.position))
            .map(|n| Resident {
                at: n.position,
                seed: n.id,
                hostile: n.hostile,
            })
    }

    pub fn monsters(&self) -> impl Iterator<Item = Creature> + '_ {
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
                id: self.id(m.kind.id()),
                glyph: view.enemy(&self.game.mission, m.kind).0,
                burning: on_fire(self.world(), m),
            })
    }

    pub fn avatar(&self) -> Avatar {
        let world = self.world();
        Avatar {
            at: world.player(),
            female: self
                .game
                .mission
                .character()
                .is_some_and(|profile| profile.female),
            worn: world
                .worn_armor_ids()
                .filter_map(|id| world.instance(id))
                .map(|it| self.item(it.kind))
                .collect(),
            wielded: world.weapon().map(|item| self.item(item)),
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

    /// Every other sign in drawing order. The player chose the aiming cursor,
    /// so it is the only one that may lie on a hidden square.
    pub fn marks(&self) -> Vec<Mark> {
        let mission = &self.game.mission;
        let world = self.world();
        let frame = |at, tone, glyph| Mark {
            at,
            shape: Shape::Frame,
            tone,
            glyph,
        };
        let exits = SIDES.into_iter().filter_map(|to| {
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
            .filter(|&at| at != world.player())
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
        exits
            .chain(stair)
            .chain(goals)
            .chain(charges)
            .chain(path)
            .filter(|mark| self.known(mark.at))
            // Warmth shows through the dark, on squares that are not in view.
            .chain(
                world
                    .warmth()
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
