//! The simulation uses unsigned, area-local coordinates. Reserve a sight
//! radius on each side in the web scene so the usual cell delta, clipping,
//! picking and isometric painter all work across the four seams and corners.
use super::{
    Body, Cell, Contents, Creature, Field, Id, Ids, Point, Resident, Scene, Seen, Sprite, Trap,
};
use crate::{
    client::status::Status,
    mission::Mission,
    view::{
        sight::{aligned, aligns, joined, wall},
        weather::field_look,
        Language, View,
    },
};
use crt_core::{Catalog, Definition, EdgeOpening, EdgeSquare, FieldKind};
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct MapWindow {
    /// Absolute map-square position at web coordinate (0, 0), for camera tracking.
    pub origin: [i32; 2],
    pub padding: u16,
    /// LOOK can show a different floor without relocating the survivor.
    #[serde(skip_serializing_if = "on_player_floor")]
    pub look_dz: i8,
}

fn on_player_floor(dz: &i8) -> bool {
    *dz == 0
}

impl MapWindow {
    pub(crate) fn for_mission(mission: &Mission) -> Option<Self> {
        if !mission.scenario_world() {
            return None;
        }
        let map = mission.world.map();
        let [x, y, _] = map.absolute_position(Point { x: 0, y: 0 })?;
        let padding = map.width() / 2;
        Some(Self {
            origin: [x - i32::from(padding), y - i32::from(padding)],
            padding,
            look_dz: 0,
        })
    }

    pub(crate) fn translate(self, at: &mut Point) {
        at.x += self.padding;
        at.y += self.padding;
    }

    /// A visible neighbor can have a negative local column or row.
    pub(crate) fn relative(self, at: Point) -> Option<[i16; 2]> {
        let offset = |v| i16::try_from(i32::from(v) - i32::from(self.padding)).ok();
        Some([offset(at.x)?, offset(at.y)?])
    }

    pub(crate) fn project(self, [x, y]: [i16; 2]) -> Option<Point> {
        Some(Point {
            x: self.padding.checked_add_signed(x)?,
            y: self.padding.checked_add_signed(y)?,
        })
    }

    /// The full web rectangle, including unobserved cells. A cursor may
    /// move over the dark part without asking the world what lies there.
    pub(crate) fn contains(self, at: Point, mission: &Mission) -> bool {
        let map = mission.world.map();
        at.x < map.width() + self.padding * 2 && at.y < map.height() + self.padding * 2
    }

    /// Only a coordinate outside the active map can name an adjacent square.
    pub(crate) fn margin(self, at: [i16; 2], mission: &Mission) -> Option<Point> {
        let point = self.project(at)?;
        (self.contains(point, mission) && self.local(point, mission).is_none()).then_some(point)
    }

    /// Only the active rectangle has a square address in the simulation.
    pub(crate) fn local(self, at: Point, mission: &Mission) -> Option<Point> {
        let at = Point {
            x: at.x.checked_sub(self.padding)?,
            y: at.y.checked_sub(self.padding)?,
        };
        mission.world.map().at(at).map(|_| at)
    }
}

impl Scene {
    pub(in crate::view) fn extend_for_web(
        &mut self,
        seen: &Seen,
        status: &mut Status,
        edges: Vec<EdgeSquare<'_>>,
        lower: &[EdgeOpening<'_>],
    ) {
        let Some(window) = MapWindow::for_mission(seen.mission()) else {
            return;
        };
        self.window = Some(window);
        self.width += window.padding * 2;
        self.height += window.padding * 2;
        let shift = |at: &mut Point| window.translate(at);
        for square in &mut self.cells {
            match square {
                Cell::Memory { at, .. } | Cell::Shown { at, .. } => shift(at),
            }
        }
        for tile in &mut self.below {
            shift(&mut tile.at);
            if let Some(body) = &mut tile.body {
                shift(&mut body.at);
            }
            if let Some(npc) = &mut tile.npc {
                shift(&mut npc.at);
            }
            if let Some(monster) = &mut tile.monster {
                shift(&mut monster.at);
            }
        }
        for body in &mut self.bodies {
            shift(&mut body.at);
        }
        for npc in &mut self.npcs {
            shift(&mut npc.at);
        }
        for monster in &mut self.monsters {
            shift(&mut monster.at);
        }
        for mark in &mut self.marks {
            shift(&mut mark.at);
        }
        shift(&mut self.player.at);
        if let Some(focus) = &mut self.focus {
            shift(focus);
        }
        if let Some(flashes) = &mut self.flashes {
            flashes.shift(shift);
        }
        if let Some(route) = status.route.as_mut().filter(|_| !status.window_route) {
            shift(&mut route.target);
            route.steps.iter_mut().for_each(shift);
        }

        if edges.is_empty() {
            return;
        }
        let mut ids = Ids::default();
        for id in &self.ids {
            ids.id(id);
        }
        let position = |at| window.project(at).expect("view within scene margin");
        let view = View {
            language: Language::default(),
            color: false,
        };
        for square in edges {
            let cell = match square {
                EdgeSquare::Memory { at, glyph } => Cell::Memory {
                    at: position(at),
                    glyph,
                },
                EdgeSquare::Shown {
                    at,
                    cell,
                    objects,
                    dim,
                } => {
                    let at = position(at);
                    let world = seen.world();
                    if let Some(kind) = objects.monster {
                        self.monsters.push(Creature {
                            at,
                            id: ids.id(kind.id()),
                            glyph: view.enemy(seen.mission(), kind).0,
                            burning: objects.burning,
                        });
                    }
                    if let Some((seed, hostile)) = objects.resident {
                        let figure = seen.resident_figure(seed, &mut ids);
                        self.npcs.push(Resident {
                            at,
                            seed,
                            hostile,
                            figure,
                        });
                    }
                    if let Some((kind, rises)) = objects.body {
                        self.bodies.push(Body {
                            at,
                            id: ids.id(kind),
                            rises,
                        });
                    }
                    let vehicle = objects.vehicle.and_then(|(id, p)| {
                        let v = world.vehicle(id)?;
                        seen.vehicle_tile(v, p, false, &mut ids)
                    });
                    let item = objects.item.map(|it| ids.id(world.item_id(it)));
                    let trap = objects.trap.map(|trap| Trap {
                        id: ids.id(&trap.id),
                        glyph: trap.symbol,
                        dangerous: !trap.benign && trap.action != "none",
                    });
                    let field = objects.field.map(|(kind, level)| {
                        let look = field_look(kind);
                        Field {
                            id: ids.id(look.id),
                            fallback: look.fallback.map(|id| ids.id(id)),
                            glyph: look.glyph,
                            tone: look.tone,
                            level,
                            links: 0,
                            covers: look.covers,
                        }
                    });
                    let mut sprite = |obj: &crt_core::Definition| Sprite {
                        id: ids.id(&obj.id),
                        glyph: obj.symbol,
                        links: 0,
                    };
                    Cell::Shown {
                        at,
                        dim,
                        terrain: sprite(cell.terrain),
                        furniture: cell.furniture.map(sprite),
                        contents: Some(Contents {
                            vehicle,
                            item,
                            more_items: objects.more_items,
                            trap,
                            field,
                        }),
                    }
                }
            };
            self.cells.push(cell);
        }
        if !lower.is_empty() {
            let drawn: std::collections::BTreeMap<_, _> = lower
                .iter()
                .map(|o| (o.at, o.opening.cell.terrain.id.as_str()))
                .collect();
            for o in lower {
                // North, east, south and west, as `sight::SIDES`.
                let links = [[0, -1], [1, 0], [0, 1], [-1, 0]]
                    .into_iter()
                    .enumerate()
                    .filter(|(_, [dx, dy])| {
                        drawn.get(&[o.at[0] + dx, o.at[1] + dy])
                            == Some(&o.opening.cell.terrain.id.as_str())
                    })
                    .fold(0, |mask, (bit, _)| mask | 1 << bit);
                let tile = seen.lower_square(&o.opening, position(o.at), links, &mut ids);
                self.below.push(tile);
            }
            self.below
                .sort_unstable_by_key(|tile| (tile.at.y, tile.at.x));
        }
        self.looks = seen.tile_styles(&ids.list);
        self.ids = ids.list;
        self.cells
            .sort_unstable_by_key(|cell| (cell.at().y, cell.at().x));
        self.connect_edges(window.padding, seen.world().map().catalog());
    }

    /// Connect only currently shown sprites. Neither fog nor a remembered
    /// glyph may disclose a wall or join a fence to an unseen neighbor.
    pub(in crate::view) fn connect_edges(&mut self, pad: u16, catalog: &Catalog) {
        let (width, height) = (self.width, self.height);
        let index = |x: u16, y: u16| usize::from(y) * usize::from(width) + usize::from(x);
        // What the ids stand for, once for all squares.
        let kinds: Vec<_> = self
            .ids
            .iter()
            .map(|id| (catalog.terrain(id), catalog.furniture(id)))
            .collect();
        let ground = |id: Id| kinds[usize::from(id.0)].0;
        let object = |id: Id| kinds[usize::from(id.0)].1;
        let bench = |f: &Definition| catalog.is_workbench(&f.id);
        let mut visible = vec![None; usize::from(width) * usize::from(height)];
        for cell in &self.cells {
            if let Cell::Shown {
                at,
                terrain,
                furniture,
                contents,
                ..
            } = cell
            {
                let field = contents.as_ref().and_then(|c| c.field).map(|f| f.id);
                visible[index(at.x, at.y)] = Some((terrain.id, furniture.map(|f| f.id), field));
            }
        }
        for cell in &mut self.cells {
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
            let here = (ground(terrain.id), furniture.and_then(|f| object(f.id)));
            terrain.links = 0;
            let (mut links, mut benches, mut walls) = (0, 0, 0);
            for (i, dir) in super::super::sight::SIDES.into_iter().enumerate() {
                let Some(next) = at.neighbor(dir).filter(|p| p.x < width && p.y < height) else {
                    continue;
                };
                let Some((t, f, field)) = visible[index(next.x, next.y)] else {
                    continue;
                };
                let next = (ground(t), f.and_then(object));
                let bit = |yes: bool| u8::from(yes) << i;
                let both = |a: Option<&Definition>, b| a.zip(b).is_some_and(|(a, b)| joined(a, b));
                terrain.links |= bit(terrain.id == t || both(here.0, next.0));
                links |= bit(both(here.1, next.1));
                benches |= bit(next.1.is_some_and(bench));
                walls |= bit(next.0.is_some_and(wall) || next.1.is_some_and(wall));
                if let Some(here) = contents.as_mut().and_then(|c| c.field.as_mut()) {
                    if Some(here.id) == field {
                        here.links |= 1 << i;
                    }
                }
            }
            if let Some(obj) = furniture {
                obj.links = if links == 0 {
                    aligned(if aligns(here) { benches } else { 0 }, walls)
                } else {
                    links
                };
            }
        }
    }
}

impl View {
    /// Adjacent areas can be inspected from the already filtered snapshot.
    /// A hover never needs to draw a map, reveal a hidden entity or advance time.
    pub(crate) fn inspect_web(&self, mission: &Mission, scene: &Scene, point: Point) -> String {
        let Some(window) = scene.window else {
            return self.inspect(mission, point);
        };
        if let Some(local) = window.local(point, mission).filter(|_| window.look_dz == 0) {
            return self.inspect(mission, local);
        }
        let data = mission.world.map().catalog();
        match scene.cell(point) {
            Some(Cell::Memory { glyph, .. }) => format!(
                "{}  {glyph}",
                self.language.text("기억 속 지형", "Remembered terrain")
            ),
            Some(Cell::Shown {
                terrain,
                furniture,
                contents,
                ..
            }) => {
                if let Some(m) = scene.monsters.iter().find(|m| m.at == point) {
                    return self
                        .language
                        .monster_name_by_id(data, scene.id(m.id))
                        .to_string();
                }
                if let Some(n) = scene.npcs.iter().find(|n| n.at == point) {
                    return if n.hostile {
                        self.language.text("적대적 생존자", "Hostile survivor")
                    } else {
                        self.language.text("생존자", "Survivor")
                    }
                    .into();
                }
                let ground = furniture
                    .and_then(|f| data.furniture(scene.id(f.id)))
                    .or_else(|| data.terrain(scene.id(terrain.id)))
                    .map_or("", |def| self.ground_name(def));
                let Some(contents) = contents else {
                    return ground.into();
                };
                // Only the displayed pile and parts are known here. A local
                // lookup could reveal an unrelated item on the player's floor.
                let tr = |ko, en| self.language.text(ko, en);
                let thing = if let Some(body) = scene.bodies.iter().find(|b| b.at == point) {
                    let name = self.language.monster_name_by_id(data, scene.id(body.id));
                    format!("{}  {name}", tr("시체", "Corpse"))
                } else if let Some(vehicle) = &contents.vehicle {
                    let part = scene.id(vehicle.part);
                    let name = self.language.vehicle_part_name(&mission.world, part);
                    format!("{}  {name}", tr("차량", "Vehicle"))
                } else if let Some(trap) = contents.trap.and_then(|t| data.trap(scene.id(t.id))) {
                    format!("{} / {ground}", self.language.trap_name(trap))
                } else if let Some(item) = contents.item {
                    let name = self.language.item_name_by_id(data, scene.id(item));
                    let more = if contents.more_items {
                        tr(" 외 다른 물품", " and more")
                    } else {
                        ""
                    };
                    format!("{ground} / {name}{more}")
                } else {
                    ground.to_owned()
                };
                if let Some(field) = contents.field {
                    if let Some(kind) = FieldKind::from_id(scene.id(field.id)) {
                        return format!(
                            "{} {} / {thing}",
                            self.language.field_name(kind),
                            field.level
                        );
                    }
                }
                thing
            }
            None => self
                .language
                .text("보이지 않습니다.", "Out of sight")
                .into(),
        }
    }
}
