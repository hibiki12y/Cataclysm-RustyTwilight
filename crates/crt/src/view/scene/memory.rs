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

/// Inclusive bounding box in scene coordinates.
#[derive(Clone, Copy)]
struct Bounds {
    min_x: u16,
    min_y: u16,
    max_x: u16,
    max_y: u16,
}

impl Bounds {
    fn include(bounds: &mut Option<Self>, at: Point) {
        match bounds {
            Some(b) => {
                b.min_x = b.min_x.min(at.x);
                b.min_y = b.min_y.min(at.y);
                b.max_x = b.max_x.max(at.x);
                b.max_y = b.max_y.max(at.y);
            }
            None => {
                *bounds = Some(Self {
                    min_x: at.x,
                    min_y: at.y,
                    max_x: at.x,
                    max_y: at.y,
                });
            }
        }
    }

    fn contains(self, at: Point) -> bool {
        (self.min_x..=self.max_x).contains(&at.x) && (self.min_y..=self.max_y).contains(&at.y)
    }

    fn expand(self, radius: u16) -> Self {
        Self {
            min_x: self.min_x.saturating_sub(radius),
            min_y: self.min_y.saturating_sub(radius),
            max_x: self.max_x.saturating_add(radius),
            max_y: self.max_y.saturating_add(radius),
        }
    }
}

/// Which squares of a scene join their pictures.
pub(super) struct Joints<'a> {
    min_x: u16,
    min_y: u16,
    width: usize,
    height: usize,
    /// What the ids stand for, resolved only for ids used as terrain or furniture.
    terrain_kinds: Vec<Option<Option<&'a Definition>>>,
    furniture_kinds: Vec<Option<Option<&'a Definition>>>,
    squares: Vec<Option<Square>>,
    catalog: &'a Catalog,
}

impl<'a> Joints<'a> {
    /// The squares in view, and with `past` the remembered ones too.
    pub(super) fn new(scene: &Scene, catalog: &'a Catalog, past: bool) -> Self {
        Self::within(scene, catalog, past, None)
    }

    /// Bounded to the tight rectangle of included cells (optionally clipped
    /// to `clip`) so sparse or partially explored scenes avoid allocating the
    /// full `width * height` grid.
    fn within(scene: &Scene, catalog: &'a Catalog, past: bool, clip: Option<Bounds>) -> Self {
        let mut bounds = None;
        for cell in &scene.cells {
            let at = match cell {
                Cell::Shown { at, .. } => *at,
                Cell::Memory {
                    at,
                    terrain: Some(_),
                    ..
                } if past => *at,
                Cell::Memory { .. } => continue,
            };
            if let Some(rect) = clip {
                if !rect.contains(at) {
                    continue;
                }
            }
            Bounds::include(&mut bounds, at);
        }
        let Some(bounds) = bounds else {
            return Self {
                min_x: 0,
                min_y: 0,
                width: 0,
                height: 0,
                terrain_kinds: Vec::new(),
                furniture_kinds: Vec::new(),
                squares: Vec::new(),
                catalog,
            };
        };
        let width = usize::from(bounds.max_x) - usize::from(bounds.min_x) + 1;
        let height = usize::from(bounds.max_y) - usize::from(bounds.min_y) + 1;
        let mut squares = vec![None; width * height];
        let mut terrain_kinds: Vec<Option<Option<&'a Definition>>> = vec![None; scene.ids.len()];
        let mut furniture_kinds: Vec<Option<Option<&'a Definition>>> = vec![None; scene.ids.len()];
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
                    (*at, terrain, furniture, field.map(|f| f.id))
                }
                Cell::Memory {
                    at,
                    terrain: Some(terrain),
                    furniture,
                    ..
                } if past => (*at, terrain, furniture, None),
                Cell::Memory { .. } => continue,
            };
            if !bounds.contains(at) {
                continue;
            }
            let t = usize::from(terrain.id.0);
            if terrain_kinds[t].is_none() {
                terrain_kinds[t] = Some(catalog.terrain(&scene.ids[t]));
            }
            if let Some(f) = furniture {
                let fi = usize::from(f.id.0);
                if furniture_kinds[fi].is_none() {
                    furniture_kinds[fi] = Some(catalog.furniture(&scene.ids[fi]));
                }
            }
            let x = usize::from(at.x - bounds.min_x);
            let y = usize::from(at.y - bounds.min_y);
            squares[y * width + x] = Some(Square {
                terrain: terrain.id,
                furniture: furniture.map(|f| f.id),
                field,
                past: matches!(cell, Cell::Memory { .. }),
            });
        }
        Self {
            min_x: bounds.min_x,
            min_y: bounds.min_y,
            width,
            height,
            terrain_kinds,
            furniture_kinds,
            squares,
            catalog,
        }
    }

    /// Set the bit of every side whose known neighbor matches.
    pub(super) fn sides(&self, at: Point, matches: impl Fn(Square) -> bool) -> u8 {
        let known = |(_, dir): &(usize, _)| {
            at.neighbor(*dir)
                .and_then(|p| {
                    let x = usize::from(p.x.checked_sub(self.min_x)?);
                    let y = usize::from(p.y.checked_sub(self.min_y)?);
                    (x < self.width && y < self.height).then(|| self.squares[y * self.width + x])
                })
                .flatten()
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
        let ground = |id: Id| self.terrain_kinds[usize::from(id.0)].flatten();
        let object =
            |id: Option<Id>| id.and_then(|id| self.furniture_kinds[usize::from(id.0)].flatten());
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
        let mut mem_bounds = None;
        for cell in &self.cells {
            if let Cell::Memory {
                at,
                terrain: Some(_),
                ..
            } = cell
            {
                Bounds::include(&mut mem_bounds, *at);
            }
        }
        let Some(mem_bounds) = mem_bounds else {
            return;
        };
        let near_mem = mem_bounds.expand(1);
        let joints = Joints::within(self, catalog, true, Some(mem_bounds.expand(2)));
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
                } if near_mem.contains(*at) && joints.sides(*at, |next| next.past) != 0 => {
                    joints.join(*at, terrain, furniture.as_mut());
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::scene::{Avatar, Contents, Figure};
    use std::collections::BTreeMap;

    /// Reference full-grid implementation matching the original `Joints` logic.
    fn full_grid_connect(scene: &mut Scene, catalog: &Catalog, pad: Option<u16>) {
        let (width, height) = (scene.width, scene.height);
        let build = |past: bool| {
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
                squares[usize::from(at.y) * usize::from(width) + usize::from(at.x)] =
                    Some(Square {
                        terrain: terrain.id,
                        furniture: furniture.map(|f| f.id),
                        field,
                        past: matches!(cell, Cell::Memory { .. }),
                    });
            }
            let kinds: Vec<_> = scene
                .ids
                .iter()
                .map(|id| (catalog.terrain(id), catalog.furniture(id)))
                .collect();
            (squares, kinds)
        };
        let sides = |squares: &[Option<Square>], at: Point, pred: &dyn Fn(Square) -> bool| -> u8 {
            SIDES
                .into_iter()
                .enumerate()
                .filter(|(_, dir)| {
                    at.neighbor(*dir)
                        .filter(|p| p.x < width && p.y < height)
                        .and_then(|p| {
                            squares[usize::from(p.y) * usize::from(width) + usize::from(p.x)]
                        })
                        .is_some_and(pred)
                })
                .fold(0, |mask, (bit, _)| mask | 1 << bit)
        };
        let join = |squares: &[Option<Square>],
                    kinds: &[(Option<&Definition>, Option<&Definition>)],
                    at: Point,
                    terrain: &mut Sprite,
                    furniture: Option<&mut Sprite>| {
            let ground = |id: Id| kinds[usize::from(id.0)].0;
            let object = |id: Option<Id>| id.and_then(|id| kinds[usize::from(id.0)].1);
            let both = |a: Option<&Definition>, b| a.zip(b).is_some_and(|(a, b)| joined(a, b));
            let here = ground(terrain.id);
            terrain.links = sides(squares, at, &|next| {
                next.terrain == terrain.id || both(here, ground(next.terrain))
            });
            let Some(furniture) = furniture else { return };
            let own = object(Some(furniture.id));
            furniture.links = match sides(squares, at, &|next| both(own, object(next.furniture))) {
                0 => aligned(
                    if aligns((here, own)) {
                        let bench = |f: &Definition| catalog.is_workbench(&f.id);
                        sides(squares, at, &|next| {
                            object(next.furniture).is_some_and(bench)
                        })
                    } else {
                        0
                    },
                    sides(squares, at, &|next| {
                        ground(next.terrain).is_some_and(wall)
                            || object(next.furniture).is_some_and(wall)
                    }),
                ),
                links => links,
            };
        };

        if let Some(pad) = pad {
            let (squares, kinds) = build(false);
            for cell in &mut scene.cells {
                let Cell::Shown {
                    at,
                    terrain,
                    furniture,
                    contents,
                    ..
                } = cell
                else {
                    continue;
                };
                if (pad + 1..width - pad - 1).contains(&at.x)
                    && (pad + 1..height - pad - 1).contains(&at.y)
                {
                    continue;
                }
                join(&squares, &kinds, *at, terrain, furniture.as_mut());
                if let Some(field) = contents.as_mut().and_then(|c| c.field.as_mut()) {
                    field.links |= sides(&squares, *at, &|next| next.field == Some(field.id));
                }
            }
        } else {
            let known =
                |cell: &Cell| matches!(cell, Cell::Memory { terrain, .. } if terrain.is_some());
            if !scene.cells.iter().any(known) {
                return;
            }
            let (squares, kinds) = build(true);
            for cell in &mut scene.cells {
                match cell {
                    Cell::Memory {
                        at,
                        terrain: Some(terrain),
                        furniture,
                        ..
                    } => join(&squares, &kinds, *at, terrain, furniture.as_mut()),
                    Cell::Shown {
                        at,
                        terrain,
                        furniture,
                        ..
                    } if sides(&squares, *at, &|next| next.past) != 0 => {
                        join(&squares, &kinds, *at, terrain, furniture.as_mut());
                    }
                    _ => {}
                }
            }
        }
    }

    fn base_scene(width: u16, height: u16, cells: Vec<Cell>, ids: Vec<String>) -> Scene {
        Scene {
            gen: 0,
            zone: "test".into(),
            floor: 0,
            width,
            height,
            window: None,
            ids,
            looks: BTreeMap::new(),
            cells,
            bodies: Vec::new(),
            npcs: Vec::new(),
            below: Vec::new(),
            monsters: Vec::new(),
            player: Avatar {
                at: Point { x: 0, y: 0 },
                facing: None,
                face_left: false,
                figure: Figure {
                    female: false,
                    overlays: Vec::new(),
                    worn: Vec::new(),
                    wielded: None,
                    pace: None,
                },
            },
            marks: Vec::new(),
            guided: 0,
            focus: None,
            flashes: None,
        }
    }

    /// Verify bounded `Joints` produces bit-for-bit identical `terrain.links`,
    /// `furniture.links`, and `field.links` across partially explored,
    /// multi-zone seam, corner, glyph-only memory, and empty scenes.
    #[test]
    fn bounded_joints_match_full_grid_links() {
        let catalog = crate::tests::catalog();
        let mut ids = Ids::default();
        let sprite = |ids: &mut Ids, name: &str| Sprite {
            id: ids.id(name),
            glyph: catalog
                .terrain(name)
                .or_else(|| catalog.furniture(name))
                .map_or('?', |d| d.symbol),
            links: 0,
        };
        let wall_t = sprite(&mut ids, "t_wall");
        let floor_t = sprite(&mut ids, "t_floor");
        let fence_t = sprite(&mut ids, "t_chainfence");
        let counter_f = sprite(&mut ids, "f_counter");
        let chair_f = sprite(&mut ids, "f_chair");
        let table_f = sprite(&mut ids, "f_table");
        // Include an unrelated non-terrain/non-furniture id to exercise lazy lookup.
        let _item_id = ids.id("water");
        let shown = |x, y, terrain, furniture| Cell::Shown {
            at: Point { x, y },
            terrain,
            furniture,
            contents: Some(Contents::default()),
            dim: false,
        };
        let mem = |x, y, terrain, furniture| Cell::Memory {
            at: Point { x, y },
            glyph: '#',
            terrain,
            furniture,
            vehicle: None,
        };

        // Partially explored cluster far from (0, 0) plus multi-zone seam and edges.
        let cells = vec![
            // Scene outer border (x=0, y=0) and far corner (239, 239).
            shown(0, 0, wall_t, None),
            shown(1, 0, wall_t, None),
            mem(0, 1, Some(wall_t), None),
            mem(239, 239, Some(fence_t), None),
            shown(238, 239, fence_t, None),
            // Glyph-only memory must never participate in links.
            mem(1, 1, None, None),
            // Multi-zone seam around padding=60 (x=59,60,61, y=59,60,61).
            shown(59, 60, wall_t, None),
            shown(60, 60, wall_t, None),
            shown(61, 60, floor_t, Some(counter_f)),
            mem(60, 59, Some(wall_t), None),
            mem(61, 61, Some(floor_t), Some(counter_f)),
            // Furniture alignment against a workbench and wall.
            shown(119, 120, floor_t, Some(chair_f)),
            shown(118, 120, floor_t, Some(table_f)),
            mem(119, 119, Some(wall_t), None),
            // Interior Shown cell far from memory must not be disturbed.
            shown(140, 140, wall_t, None),
            shown(141, 140, wall_t, None),
            // Disconnected memory cluster with no adjacent Shown cells.
            mem(190, 180, Some(wall_t), None),
            mem(191, 180, Some(wall_t), None),
            mem(190, 181, Some(floor_t), Some(counter_f)),
        ];
        let mut actual = base_scene(240, 240, cells, ids.list);
        let mut expected = actual.clone();

        // Confirm bounded Joints shrinks dramatically for a small cluster.
        let small = base_scene(
            240,
            240,
            vec![shown(120, 120, wall_t, None), shown(122, 121, wall_t, None)],
            actual.ids.clone(),
        );
        let joints = Joints::new(&small, catalog, false);
        assert_eq!((joints.width, joints.height), (3, 2));
        assert_eq!(joints.squares.len(), 6);

        actual.connect_edges(60, catalog);
        full_grid_connect(&mut expected, catalog, Some(60));
        assert_eq!(actual.cells, expected.cells);

        actual.connect_memory(catalog);
        full_grid_connect(&mut expected, catalog, None);
        assert_eq!(actual.cells, expected.cells);

        // Empty scene and memory-free scene remain no-ops without panics.
        let mut empty = base_scene(240, 240, Vec::new(), Vec::new());
        let empty_joints = Joints::new(&empty, catalog, true);
        assert_eq!(empty_joints.squares.len(), 0);
        assert_eq!(empty_joints.sides(Point { x: 0, y: 0 }, |_| true), 0);
        empty.connect_edges(60, catalog);
        empty.connect_memory(catalog);
    }
}
