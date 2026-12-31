//! The map and the mouse share one transform, including camera easing.
//! The scene already lacks everything that the survivor cannot see, so this
//! file draws all of it and decides only how it looks.

use crate::{
    controls::Mode,
    view::{
        marks::{Mark, Shape},
        scene::{
            Avatar, Below, Body, Cell, Contents, Creature, Field, Resident, Scene, Sprite,
            VehicleTile,
        },
        snapshot::Snapshot,
    },
};
use anyhow::Result;
use crt_core::{Direction, Point};
use sdl2::{pixels::Color, rect::Rect};

use super::{
    draw::{map_buttons, Display, AMBER, AQUA, RED, WHITE},
    map_rect, Client, Projection, Viewport, ZOOMS,
};

/// What one picture is about: the camera, which must not move between the map
/// and its text, and the square that the sidebar describes.
pub(super) struct Look {
    pub view: Viewport,
    pub at: Point,
    pub text: String,
}

impl Look {
    /// `describe` is the only question about the game that a picture asks.
    pub fn new(
        client: &Client,
        shown: &Snapshot,
        projection: Projection,
        describe: impl FnOnce(Point) -> String,
    ) -> Self {
        let view = client.viewport(&shown.scene, projection);
        let at = client.described(shown, view);
        Self {
            view,
            at,
            text: describe(at),
        }
    }
}

impl Client {
    fn viewport(&self, scene: &Scene, projection: Projection) -> Viewport {
        let zoom = ZOOMS[self.prefs.zoom] as i32;
        let player = scene.player.at;
        let focus = if self.prefs.fixed_camera {
            self.camera.anchor.unwrap_or(player)
        } else {
            scene.focus.unwrap_or(player)
        };
        Viewport::new(
            projection,
            focus,
            zoom,
            self.camera.pan,
            self.camera.pixels(projection, zoom),
            self.prefs.fixed_camera,
        )
    }

    /// The square under the mouse as long as the map is in front.
    fn hovered(&self, shown: &Snapshot, view: Viewport) -> Option<Point> {
        let covered = self.settings || self.tongue.is_some() || self.menu.is_some();
        let front = shown.map && !covered && shown.status.slots.selected.is_none();
        let (width, height) = (shown.scene.width, shown.scene.height);
        view.pick(self.cursor)
            .filter(|at| front && at.x < width && at.y < height)
    }

    /// The square under the mouse, the cursor of a list or the survivor.
    fn described(&self, shown: &Snapshot, view: Viewport) -> Point {
        let covered = map_buttons().iter().any(|r| r.contains_point(self.cursor));
        let hover = self.hovered(shown, view).filter(|_| !covered);
        // The cursor of a list says what it is on. The reticle has its own text.
        let cursor = shown.scene.focus.filter(|_| shown.mode == Mode::Panel);
        hover.or(cursor).unwrap_or(shown.scene.player.at)
    }
}

/// A stable per-square variation independent of the simulation RNG.
fn variant(pos: Point) -> u32 {
    let n = u32::from(pos.x) | (u32::from(pos.y) << 16);
    let n = (n ^ (n >> 16)).wrapping_mul(0x7feb_352d);
    let n = (n ^ (n >> 15)).wrapping_mul(0x846c_a68b);
    n ^ (n >> 16)
}

enum Layer<'a> {
    Ground(Option<&'a Cell>),
    Objects(Option<&'a Sprite>, Option<&'a Contents>),
    Below(&'a Below),
    Body(&'a Body),
    Vehicle(&'a VehicleTile),
    Npc(&'a Resident),
    Monster(&'a Creature),
    Player,
    /// The mark of a corpse that can rise.
    Rising,
}

/// The isometric view turns north to the upper left.
fn arrow(to: Direction, projection: Projection) -> &'static str {
    use Direction::*;
    const RING: [&str; 8] = ["↑", "↗", "→", "↘", "↓", "↙", "←", "↖"];
    let step = match to {
        North => 0,
        NorthEast => 1,
        East => 2,
        SouthEast => 3,
        South => 4,
        SouthWest => 5,
        West => 6,
        NorthWest => 7,
    };
    let turn = if projection == Projection::Isometric {
        7
    } else {
        0
    };
    RING[(step + turn) % 8]
}

impl Display<'_, '_> {
    /// Use the frame currently on screen, never a later animation timestamp.
    pub(super) fn map_tile(&self, pixel: (i32, i32)) -> Option<Point> {
        let (width, height) = self.size;
        self.view?
            .pick(pixel)
            .filter(|pos| pos.x < width && pos.y < height)
    }

    fn ground_fill(&mut self, r: Rect, color: Color) -> Result<()> {
        if self.atlas.projection == Projection::Square {
            return self.fill(r, color);
        }
        let c = r.center();
        let half = r.height() as i32 / 2;
        for row in -half..half {
            let n = (half - row.max(-row - 1)) * 2 - 1;
            self.fill(Rect::new(c.x - n, c.y + row, (n * 2) as u32, 1), color)?;
        }
        Ok(())
    }

    fn outline(&mut self, r: Rect, color: Color) -> Result<()> {
        if self.atlas.projection == Projection::Square {
            return self.border(r, color);
        }
        let c = r.center();
        let top = (c.x, r.top());
        let corners: [sdl2::rect::Point; 5] = [
            top,
            (r.right() - 1, c.y),
            (c.x, r.bottom() - 1),
            (r.left(), c.y),
            top,
        ]
        .map(Into::into);
        self.canvas.set_draw_color(color);
        self.canvas
            .draw_lines(&corners[..])
            .map_err(anyhow::Error::msg)
    }

    fn brackets(&mut self, r: Rect, color: Color) -> Result<()> {
        if self.atlas.projection == Projection::Isometric {
            return self.outline(r, color);
        }
        let width = (r.width() / 4).max(5);
        for right in [false, true] {
            for bottom in [false, true] {
                let x = if right { r.right() } else { r.left() };
                let y = if bottom { r.bottom() } else { r.top() };
                self.fill(
                    Rect::new(
                        x - if right { width as i32 } else { 0 },
                        y - if bottom { 2 } else { 0 },
                        width,
                        2,
                    ),
                    color,
                )?;
                self.fill(
                    Rect::new(
                        x - if right { 2 } else { 0 },
                        y - if bottom { width as i32 } else { 0 },
                        2,
                        width,
                    ),
                    color,
                )?;
            }
        }
        Ok(())
    }

    /// The different clothing layers are cosmetic. Some packs provide
    /// gender-neutral overlay ids and others split sprites by body type.
    fn underlayers(&mut self, sex: &str, dst: Rect, seed: u32) -> Result<()> {
        for choices in [
            &["worn_undershirt", "worn_tshirt"][..],
            &["worn_shorts", "worn_pants", "worn_jeans"][..],
            &["mutation_hair_brown_short"][..],
        ] {
            for layer in choices {
                if self.atlas.draw(
                    &mut self.canvas,
                    &format!("overlay_{sex}_{layer}"),
                    dst,
                    seed,
                    0,
                )? || self.atlas.draw(
                    &mut self.canvas,
                    &format!("overlay_{layer}"),
                    dst,
                    seed,
                    0,
                )? {
                    break;
                }
            }
        }
        Ok(())
    }

    fn player(&mut self, scene: &Scene, avatar: &Avatar, dst: Rect) -> Result<()> {
        let sex = if avatar.figure.female {
            "female"
        } else {
            "male"
        };
        if !self
            .atlas
            .draw(&mut self.canvas, &format!("player_{sex}"), dst, 0, 0)?
        {
            return self.center(dst, 1, "@", AMBER);
        }
        self.underlayers(sex, dst, 0)?;
        let worn = avatar.figure.worn.iter().map(|&id| ("worn", id));
        let wielded = avatar.figure.wielded.map(|id| ("wielded", id));
        for (slot, id) in worn.chain(wielded) {
            let id = scene.id(id);
            for overlay in [
                format!("overlay_{sex}_{slot}_{id}"),
                format!("overlay_{slot}_{id}"),
            ] {
                if self.atlas.draw(&mut self.canvas, &overlay, dst, 0, 0)? {
                    break;
                }
            }
        }
        Ok(())
    }

    fn ground(
        &mut self,
        scene: &Scene,
        pos: Point,
        cell: Option<&Cell>,
        square: Rect,
    ) -> Result<()> {
        let terrain = match cell {
            None if (pos.x ^ pos.y) & 1 == 1 => {
                return self.ground_fill(square, Color::RGB(15, 22, 26))
            }
            None => return Ok(()),
            Some(Cell::Memory { glyph, vehicle, .. }) => {
                self.ground_fill(square, Color::RGB(32, 42, 48))?;
                if let Some(vehicle) = vehicle {
                    self.vehicle(scene, vehicle, square)?;
                    return self.ground_fill(square, Color::RGBA(24, 28, 32, 110));
                }
                return self.center(square, 0, &glyph.to_string(), Color::RGB(112, 133, 143));
            }
            Some(Cell::Shown { terrain, .. }) => terrain,
        };
        if !self.sprite(scene, terrain, pos, square)? {
            self.ground_fill(square, Color::RGB(57, 67, 67))?;
            self.symbol(terrain, square)?;
        }
        Ok(())
    }

    /// The floor below in the place of the air, shaded as BN shades it.
    fn below(&mut self, scene: &Scene, below: &Below, square: Rect) -> Result<()> {
        let pos = below.at;
        for sprite in std::iter::once(&below.terrain).chain(&below.furniture) {
            if !self.sprite(scene, sprite, pos, square)? {
                self.symbol(sprite, square)?;
            }
        }
        let contents = Contents {
            item: below.item,
            more_items: below.more_items,
            ..Contents::default()
        };
        self.contents(scene, pos, &contents, square)?;
        if let Some(body) = &below.body {
            self.body(scene, body, square)?;
        }
        if let Some(vehicle) = &below.vehicle {
            self.vehicle(scene, vehicle, square)?;
        }
        if let Some(npc) = &below.npc {
            self.npc(npc, square)?;
        }
        if let Some(monster) = &below.monster {
            self.monster(scene, monster, square)?;
        }
        let shade = 70 + 20 * below.depth.min(4);
        self.ground_fill(square, Color::RGBA(12, 24, 40, shade))
    }

    fn body(&mut self, scene: &Scene, body: &Body, dst: Rect) -> Result<()> {
        let id = format!("corpse_{}", scene.id(body.id));
        if !self.atlas.draw(&mut self.canvas, &id, dst, 0, 0)?
            && !self.atlas.draw(&mut self.canvas, "corpse", dst, 0, 0)?
        {
            self.center(dst, 1, "%", AMBER)?;
        }
        Ok(())
    }

    /// BN marks a creature that sees the survivor with its attitude.
    fn watching(&mut self, shown: &Snapshot, at: Point, dst: Rect) -> Result<()> {
        let here = shown.scene.player.at;
        let offset = |to: u16, from: u16| i32::from(to) - i32::from(from);
        let apart = (offset(at.x, here.x), offset(at.y, here.y));
        let mark = shown
            .nearby
            .iter()
            .find(|other| (other.dx, other.dy) == apart)
            .and_then(|other| other.watches);
        if let Some(mark) = mark {
            let id = format!("overlay_{mark}_sees_player");
            self.atlas.draw(&mut self.canvas, &id, dst, 0, 0)?;
        }
        Ok(())
    }

    fn npc(&mut self, npc: &Resident, dst: Rect) -> Result<()> {
        let color = if npc.hostile { RED } else { AQUA };
        if !self
            .atlas
            .draw(&mut self.canvas, "npc_male", dst, npc.seed, 0)?
        {
            self.center(dst, 1, "@", color)?;
        } else {
            self.underlayers("male", dst, npc.seed)?;
        }
        Ok(())
    }

    fn monster(&mut self, scene: &Scene, monster: &Creature, dst: Rect) -> Result<()> {
        let id = scene.id(monster.id);
        if !self.tile(scene, id, dst, (0, 0))? {
            self.center(dst, 1, "Z", RED)?;
        }
        if monster.burning {
            self.flame(monster.at, dst)?;
        }
        Ok(())
    }

    fn sprite(&mut self, scene: &Scene, sprite: &Sprite, pos: Point, dst: Rect) -> Result<bool> {
        self.tile(
            scene,
            scene.id(sprite.id),
            dst,
            (variant(pos), sprite.links),
        )
    }

    /// Draw the tile of `id`, or the first one that BN puts in its place.
    fn tile(&mut self, scene: &Scene, id: &str, dst: Rect, look: (u32, u8)) -> Result<bool> {
        let (seed, links) = look;
        let others = scene.looks.get(id).map_or(&[][..], |style| &style.tiles);
        for name in std::iter::once(id).chain(others.iter().map(String::as_str)) {
            let links = if self.atlas.connected(name) { links } else { 0 };
            if self.atlas.draw(&mut self.canvas, name, dst, seed, links)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The letter of terrain or furniture that the tileset lacks.
    fn symbol(&mut self, sprite: &Sprite, dst: Rect) -> Result<()> {
        if self.atlas.glyph(&mut self.canvas, sprite.glyph, dst)? {
            return Ok(());
        }
        self.center(dst, 0, &sprite.glyph.to_string(), WHITE)
    }

    /// The trap, the field and the items of a square from the bottom to the
    /// top. A vehicle lies above them and above corpses.
    fn contents(&mut self, scene: &Scene, pos: Point, has: &Contents, square: Rect) -> Result<()> {
        let seed = variant(pos);
        if let Some(trap) = has.trap {
            let color = if trap.dangerous { RED } else { AMBER };
            let id = scene.id(trap.id);
            if !self.tile(scene, id, square, (seed, 0))? {
                self.center(square, 1, &trap.glyph.to_string(), color)?;
            }
        }
        if let Some(field) = &has.field {
            self.field(scene, pos, field, square)?;
        }
        let covered = has.field.is_some_and(|field| field.covers);
        if let Some(item) = has.item.filter(|_| !covered) {
            let id = scene.id(item);
            if !self.tile(scene, id, square, (seed, 0))? {
                let glyph = scene.looks.get(id).and_then(|style| style.glyph);
                self.center(square, 1, &glyph.unwrap_or('*').to_string(), AQUA)?;
            }
            if has.more_items {
                self.item_highlight(square)?;
            }
        }
        Ok(())
    }

    /// BN `draw_item_highlight`, with its blue veil for a tileset without one.
    fn item_highlight(&mut self, square: Rect) -> Result<()> {
        if !self
            .atlas
            .draw(&mut self.canvas, "highlight_item", square, 0, 0)?
        {
            self.ground_fill(square, Color::RGBA(0, 0, 127, 127))?;
        }
        Ok(())
    }

    fn field(&mut self, scene: &Scene, pos: Point, field: &Field, square: Rect) -> Result<()> {
        let color = field.tone.into();
        let ids = [Some(field.id), field.fallback].map(|id| id.map(|id| scene.id(id)));
        let ids = ids.into_iter().flatten();
        let links = if ids.clone().any(|id| self.atlas.connected(id)) {
            field.links
        } else {
            0
        };
        let mut drawn = false;
        for id in ids {
            drawn = drawn
                || self
                    .atlas
                    .draw(&mut self.canvas, id, square, variant(pos), links)?;
        }
        if !drawn {
            self.center(square, 1, &field.glyph.to_string(), color)?;
        }
        Ok(())
    }

    /// The one part that BN shows on a square of a vehicle.
    fn vehicle(&mut self, scene: &Scene, tile: &VehicleTile, dst: Rect) -> Result<()> {
        // BN vehicle sprite lists are ordered north, west, south, east.
        let rotation = match tile.facing {
            Direction::NorthWest | Direction::North | Direction::NorthEast => 0,
            Direction::West => 1,
            Direction::SouthWest | Direction::South | Direction::SouthEast => 2,
            Direction::East => 3,
        };
        let state = match (tile.open, tile.broken) {
            (true, _) => "open",
            (_, true) => "broken",
            _ => "",
        };
        let part = format!("vp_{}", scene.id(tile.part));
        let looks = tile.looks.iter().map(|&id| scene.id(id));
        let mut drew = false;
        for id in std::iter::once(part.as_str()).chain(looks) {
            drew = drew
                || self
                    .atlas
                    .oriented(&mut self.canvas, id, dst, tile.seed, (state, rotation))?;
        }
        if !drew && !self.atlas.glyph(&mut self.canvas, tile.glyph, dst)? {
            self.center(dst, 1, &tile.glyph.to_string(), WHITE)?;
        }
        if tile.laden {
            self.item_highlight(dst)?;
        }
        Ok(())
    }

    /// Draw signs of any kind from their look alone.
    pub(super) fn marks(&mut self, view: Viewport, marks: &[Mark]) -> Result<()> {
        for mark in marks {
            let square = view.square(mark.at);
            if !map_rect().has_intersection(square) {
                continue;
            }
            let color = Color::from(mark.tone);
            let mut glyph = mark.glyph.map(String::from);
            match mark.shape {
                Shape::Dot { size } => {
                    let center = square.center();
                    let half = i32::from(size) / 2;
                    let dot = Rect::new(center.x - half, center.y - half, size.into(), size.into());
                    self.fill(dot, color)?;
                }
                Shape::Frame => self.brackets(square, color)?,
                Shape::Fill => {
                    self.ground_fill(square, Color::RGBA(color.r, color.g, color.b, 70))?;
                }
                Shape::Arrow { to } => {
                    self.ground_fill(square, Color::RGBA(10, 36, 42, 160))?;
                    glyph.get_or_insert_with(|| arrow(to, view.projection).into());
                }
            }
            if let Some(glyph) = glyph {
                self.center(square, 1, &glyph, color)?;
            }
        }
        Ok(())
    }

    pub(super) fn terrain(
        &mut self,
        client: &Client,
        shown: &Snapshot,
        view: Viewport,
    ) -> Result<()> {
        let panel = map_rect();
        let scene = &shown.scene;
        self.view = Some(view);
        self.size = (scene.width, scene.height);
        self.canvas.set_clip_rect(panel);
        self.fill(panel, Color::RGB(12, 18, 22))?;
        let margin = self.atlas.margin(view.width);
        let bounds = Rect::new(
            panel.x() - margin,
            panel.y() - margin,
            panel.width() + 2 * margin as u32,
            panel.height() + 2 * margin as u32,
        );
        let mut layers = Vec::new();
        let mut objects = Vec::new();
        for pos in view.visible(scene.width, scene.height, margin) {
            let dst = view.square(pos);
            let cell = scene.cell(pos);
            layers.push((pos, dst, Layer::Ground(cell)));
            if let Some(below) = scene.below(pos) {
                layers.push((pos, dst, Layer::Below(below)));
            }
            if let Some(Cell::Shown {
                furniture,
                contents,
                ..
            }) = cell
            {
                let layer = Layer::Objects(furniture.as_ref(), contents.as_ref());
                objects.push((pos, dst, layer));
            }
        }
        layers.append(&mut objects);
        let bodies = scene.bodies.iter().map(|b| (b.at, Layer::Body(b)));
        let npcs = scene.npcs.iter().map(|n| (n.at, Layer::Npc(n)));
        let monsters = scene.monsters.iter().map(|m| (m.at, Layer::Monster(m)));
        // BN draws a vehicle over the items, corpses included, and the mark of
        // a corpse that can rise over everything.
        let vehicles = scene.cells.iter().filter_map(|cell| match cell {
            Cell::Shown {
                at,
                contents: Some(contents),
                ..
            } => Some((*at, Layer::Vehicle(contents.vehicle.as_ref()?))),
            _ => None,
        });
        let rising = scene.bodies.iter().filter(|b| b.rises);
        let rising = rising.map(|b| (b.at, Layer::Rising));
        let actors = npcs.chain(monsters).chain(rising);
        for (pos, layer) in bodies.chain(vehicles).chain(actors) {
            let dst = view.square(pos);
            if bounds.has_intersection(dst) {
                layers.push((pos, dst, layer));
            }
        }
        let mut player = view.square(scene.player.at);
        player.offset(-view.motion.0, -view.motion.1);
        layers.push((scene.player.at, player, Layer::Player));
        if view.projection == Projection::Isometric {
            // The stable painter's order is BN's checkerboard row and
            // column. Ground, objects and actors retain their local order.
            layers.sort_by_key(|(_, dst, _)| (dst.bottom(), dst.left()));
        }
        for (pos, dst, layer) in layers {
            match layer {
                Layer::Ground(cell) => self.ground(scene, pos, cell, dst)?,
                Layer::Below(below) => self.below(scene, below, dst)?,
                Layer::Objects(furniture, contents) => {
                    if let Some(sprite) = furniture {
                        if !self.sprite(scene, sprite, pos, dst)? {
                            self.symbol(sprite, dst)?;
                        }
                    }
                    if let Some(contents) = contents {
                        self.contents(scene, pos, contents, dst)?;
                    }
                }
                Layer::Body(body) => self.body(scene, body, dst)?,
                Layer::Vehicle(vehicle) => self.vehicle(scene, vehicle, dst)?,
                Layer::Npc(npc) => {
                    self.npc(npc, dst)?;
                    self.watching(shown, pos, dst)?;
                }
                Layer::Monster(monster) => {
                    self.monster(scene, monster, dst)?;
                    self.watching(shown, pos, dst)?;
                }
                Layer::Rising => {
                    let id = "zombie_revival_indicator";
                    self.atlas.draw(&mut self.canvas, id, dst, 0, 0)?;
                }
                Layer::Player => self.player(scene, &scene.player, dst)?,
            }
        }
        self.brackets(player, AMBER)?;
        let mut marks = scene.marks.as_slice();
        if let Some(route) = &shown.status.route {
            // The previewed walk replaces the suggested route.
            marks = &marks[scene.guided..];
            for &pos in &route.steps {
                let r = view.square(pos);
                if panel.has_intersection(r) {
                    let center = r.center();
                    self.fill(Rect::new(center.x - 4, center.y - 4, 8, 8), AQUA)?;
                    if pos == route.target {
                        self.brackets(r, AMBER)?;
                    }
                }
            }
        }
        self.marks(view, marks)?;
        if let Some(pos) = client.hovered(shown, view) {
            self.outline(view.square(pos), WHITE)?;
        }
        self.canvas.set_clip_rect(None);
        Ok(())
    }

    /// Few packs draw the effect itself. A half-size flame cannot be
    /// mistaken for a field on the tile.
    fn flame(&mut self, pos: Point, dst: Rect) -> Result<()> {
        let half = dst.width() / 2;
        let corner = Rect::new(dst.right() - half as i32, dst.top(), half, half);
        let seed = variant(pos);
        if !self
            .atlas
            .draw(&mut self.canvas, "overlay_effect_onfire", dst, seed, 0)?
            && !self
                .atlas
                .draw(&mut self.canvas, "fd_fire", corner, seed, 0)?
        {
            self.center(corner, 1, "▲", AMBER)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use sdl2::{image::InitFlag, pixels::PixelFormatEnum};

    use super::*;
    use crate::{
        graphics::{asset_root, HEIGHT, WIDTH},
        view::marks::Tone,
    };

    /// A package that adds a sign only adds data. Paint marks that no part
    /// of the game makes, and look for each colour on its own square. SDL
    /// allows one thread per process, so no other test may start it.
    #[test]
    fn the_window_draws_unknown_marks_and_asks_before_a_restart() {
        std::env::set_var("SDL_VIDEODRIVER", "dummy");
        let root = asset_root(Path::new(env!("CARGO_MANIFEST_DIR"))).unwrap();
        let sdl = sdl2::init().unwrap();
        let window = sdl.video().unwrap().window("marks", WIDTH, HEIGHT);
        let _images = sdl2::image::init(InitFlag::PNG).unwrap();
        let ttf = sdl2::ttf::init().unwrap();
        let canvas = window.build().unwrap().into_canvas().software();
        let canvas = canvas.build().unwrap();
        let creator = canvas.texture_creator();
        let mut display = Display::new(canvas, &creator, &ttf, &root, 0).unwrap();
        let home = Point { x: 20, y: 20 };
        let mark = |x, shape, tone, glyph| Mark {
            at: Point { x, y: 20 },
            shape,
            tone,
            glyph,
        };
        let to = Direction::East;
        let signs = [
            mark(18, Shape::Fill, Tone::Muted, Some('Q')),
            mark(19, Shape::Frame, Tone::Warn, None),
            mark(20, Shape::Dot { size: 8 }, Tone::Plain, None),
            mark(21, Shape::Arrow { to }, Tone::Good, None),
            mark(22, Shape::Frame, Tone::Danger, Some('!')),
        ];
        for projection in [Projection::Square, Projection::Isometric] {
            let view = Viewport::new(projection, home, 48, (0, 0), (0, 0), false);
            for sign in signs {
                display.canvas.set_draw_color(Color::RGB(1, 2, 3));
                display.canvas.clear();
                let square = view.square(sign.at);
                let read = |display: &Display, area| {
                    let format = PixelFormatEnum::RGB24;
                    display.canvas.read_pixels(area, format).unwrap()
                };
                let before = read(&display, None);
                // Marks outside the panel cost nothing and draw nothing.
                let far = Mark {
                    at: Point { x: 900, y: 900 },
                    ..sign
                };
                display.marks(view, &[far]).unwrap();
                assert!(before == read(&display, None));
                display.marks(view, &[sign]).unwrap();
                let color = Color::from(sign.tone);
                let painted = read(&display, Some(square)).chunks(3).any(|rgb| {
                    let near = |a: u8, b: u8| a.abs_diff(b) < 8;
                    near(rgb[0], color.r) && near(rgb[1], color.g) && near(rgb[2], color.b)
                });
                assert!(painted, "{sign:?} at {square:?}");
            }
        }
        // This test owns the only SDL window, so the clicks are tried here.
        super::super::keyboard_tests::restart_with_the_mouse(&mut display);
        super::super::keyboard_tests::the_desk_comes_from_the_snapshot(&mut display);
        super::super::keyboard_tests::the_language_page_is_drawn(&mut display);
        super::super::title::tests::a_failed_start_keeps_no_mod_names(&sdl, &mut display, &root);
    }
}
