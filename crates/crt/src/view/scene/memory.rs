//! What the survivor remembers of squares out of sight: the last ground and
//! furniture there, joined only to neighbors that he knows too.

use crt_core::{Catalog, Definition, Point, World};

use super::super::sight::{aligned, aligns, joined, wall, SIDES};
use super::{Cell, Id, Ids, Scene, Sprite};

/// The pictures of the remembered kinds, named only once a square needs them.
pub(in crate::view) struct Past<'a> {
    kinds: Vec<(&'a Definition, Option<&'a Definition>)>,
    sprites: Vec<Option<(Sprite, Option<Sprite>)>>,
}

impl<'a> Past<'a> {
    pub(in crate::view) fn new(world: &World<'a>) -> Self {
        let kinds = world.remembered_kinds();
        let sprites = vec![None; kinds.len()];
        Self { kinds, sprites }
    }

    /// The square of a kind that `World::remembered_kind` gave.
    pub(in crate::view) fn cell(
        &mut self,
        at: Point,
        glyph: char,
        kind: u16,
        ids: &mut Ids,
    ) -> Cell {
        let known = usize::from(kind).checked_sub(1).map(|kind| {
            *self.sprites[kind].get_or_insert_with(|| {
                let (terrain, furniture) = self.kinds[kind];
                let mut sprite = |d: &Definition| Sprite {
                    id: ids.id(&d.id),
                    glyph: d.symbol,
                    links: 0,
                };
                (sprite(terrain), furniture.map(sprite))
            })
        });
        Cell::Memory {
            at,
            glyph,
            terrain: known.map(|(terrain, _)| terrain),
            furniture: known.and_then(|(_, furniture)| furniture),
            vehicle: None,
        }
    }
}

/// What a square of a scene shows.
#[derive(Clone, Copy)]
pub(super) struct Square {
    terrain: Id,
    furniture: Option<Id>,
    pub(super) field: Option<Id>,
    /// Out of view, and only remembered.
    past: bool,
}

/// Which squares of a scene join their pictures.
pub(super) struct Joints<'a> {
    width: u16,
    height: u16,
    /// What the ids stand for, once for all squares.
    kinds: Vec<(Option<&'a Definition>, Option<&'a Definition>)>,
    squares: Vec<Option<Square>>,
    catalog: &'a Catalog,
}

impl<'a> Joints<'a> {
    /// The squares in view, and with `past` the remembered ones too.
    pub(super) fn new(scene: &Scene, catalog: &'a Catalog, past: bool) -> Self {
        let (width, height) = (scene.width, scene.height);
        let mut squares = vec![None; usize::from(width) * usize::from(height)];
        for cell in &scene.cells {
            let (at, terrain, furniture, field) = match cell {
                Cell::Shown {
                    at,
                    terrain,
                    furniture,
                    contents,
                    ..
                } => {
                    let field = contents.as_ref().and_then(|c| c.field);
                    (at, terrain, furniture, field.map(|f| f.id))
                }
                Cell::Memory {
                    at,
                    terrain: Some(terrain),
                    furniture,
                    ..
                } if past => (at, terrain, furniture, None),
                Cell::Memory { .. } => continue,
            };
            squares[usize::from(at.y) * usize::from(width) + usize::from(at.x)] = Some(Square {
                terrain: terrain.id,
                furniture: furniture.map(|f| f.id),
                field,
                past: matches!(cell, Cell::Memory { .. }),
            });
        }
        let kinds = scene.ids.iter();
        Self {
            width,
            height,
            kinds: kinds
                .map(|id| (catalog.terrain(id), catalog.furniture(id)))
                .collect(),
            squares,
            catalog,
        }
    }

    /// Set the bit of every side whose known neighbor matches.
    pub(super) fn sides(&self, at: Point, matches: impl Fn(Square) -> bool) -> u8 {
        let known = |(_, dir): &(usize, _)| {
            at.neighbor(*dir)
                .filter(|p| p.x < self.width && p.y < self.height)
                .and_then(|p| {
                    self.squares[usize::from(p.y) * usize::from(self.width) + usize::from(p.x)]
                })
                .is_some_and(&matches)
        };
        SIDES
            .into_iter()
            .enumerate()
            .filter(known)
            .fold(0, |mask, (bit, _)| mask | 1 << bit)
    }

    /// Join the ground and the furniture of a square to those beside it.
    pub(super) fn join(&self, at: Point, terrain: &mut Sprite, furniture: Option<&mut Sprite>) {
        let ground = |id: Id| self.kinds[usize::from(id.0)].0;
        let object = |id: Option<Id>| id.and_then(|id| self.kinds[usize::from(id.0)].1);
        let both = |a: Option<&Definition>, b| a.zip(b).is_some_and(|(a, b)| joined(a, b));
        let here = ground(terrain.id);
        terrain.links = self.sides(at, |next| {
            next.terrain == terrain.id || both(here, ground(next.terrain))
        });
        let Some(furniture) = furniture else { return };
        let own = object(Some(furniture.id));
        furniture.links = match self.sides(at, |next| both(own, object(next.furniture))) {
            0 => aligned(
                if aligns((here, own)) {
                    let bench = |f: &Definition| self.catalog.is_workbench(&f.id);
                    self.sides(at, |next| object(next.furniture).is_some_and(bench))
                } else {
                    0
                },
                self.sides(at, |next| {
                    ground(next.terrain).is_some_and(wall)
                        || object(next.furniture).is_some_and(wall)
                }),
            ),
            links => links,
        };
    }
}

impl Scene {
    /// Join the remembered squares to each other and to those in view, and
    /// the edge of the view to what is remembered next to it.
    pub(in crate::view) fn connect_memory(&mut self, catalog: &Catalog) {
        let known = |cell: &Cell| matches!(cell, Cell::Memory { terrain, .. } if terrain.is_some());
        if !self.cells.iter().any(known) {
            return;
        }
        let joints = Joints::new(self, catalog, true);
        for cell in &mut self.cells {
            match cell {
                Cell::Memory {
                    at,
                    terrain: Some(terrain),
                    furniture,
                    ..
                } => joints.join(*at, terrain, furniture.as_mut()),
                Cell::Shown {
                    at,
                    terrain,
                    furniture,
                    ..
                } if joints.sides(*at, |next| next.past) != 0 => {
                    joints.join(*at, terrain, furniture.as_mut());
                }
                _ => {}
            }
        }
    }
}
