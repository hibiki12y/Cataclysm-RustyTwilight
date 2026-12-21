//! The map and the mouse share one transform, including camera easing.
//! Terrain memory contains symbols only. Never resolve unseen live objects.

use crate::view::graphical::{hazard, on_fire};
use anyhow::Result;
use crt_core::{Direction, FieldKind, Point, World};
use sdl2::{pixels::Color, rect::Rect};

use super::{
    draw::{Display, AMBER, AQUA, RED, WHITE},
    map_rect, Client, Projection, Session, Viewport, ZOOMS,
};

const SIDES: [Direction; 4] = [
    Direction::North,
    Direction::East,
    Direction::South,
    Direction::West,
];

impl Client {
    fn viewport(&self, game: &Session, projection: Projection) -> Viewport {
        let zoom = ZOOMS[self.prefs.zoom] as i32;
        let player = game.mission.world.player();
        let focus = if self.prefs.fixed_camera {
            self.camera.anchor.unwrap_or(player)
        } else {
            game.aim.map_or(player, |a| a.target)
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
}

fn hidden(world: &World, pos: Point) -> bool {
    world.senses_enabled() && !world.can_see(pos)
}

fn connections(world: &World, pos: Point, id: &str, furniture: bool) -> u8 {
    let map = world.map();
    let mut mask = 0;
    for (bit, dir) in SIDES.into_iter().enumerate() {
        let Some(next) = pos.neighbor(dir) else {
            continue;
        };
        let Some(cell) = map.at(next) else {
            continue;
        };
        if hidden(world, next) {
            continue;
        }
        let matches = if furniture {
            cell.furniture.is_some_and(|f| f.id == id)
        } else {
            cell.terrain.id == id || map.connects(pos, dir)
        };
        if matches {
            mask |= 1 << bit;
        }
    }
    mask
}

/// A stable per-square variation independent of the simulation RNG.
fn variant(pos: Point) -> u32 {
    let n = u32::from(pos.x) | (u32::from(pos.y) << 16);
    let n = (n ^ (n >> 16)).wrapping_mul(0x7feb_352d);
    let n = (n ^ (n >> 15)).wrapping_mul(0x846c_a68b);
    n ^ (n >> 16)
}

enum Layer<'a> {
    Ground,
    Objects,
    Body(&'a crt_core::Corpse),
    Npc(&'a crt_core::community::Npc),
    Monster { id: &'a str, burning: bool },
    Player,
}

impl Display<'_, '_> {
    /// Use the frame currently on screen, never a later animation timestamp.
    pub(super) fn map_tile(&self, game: &Session, pixel: (i32, i32)) -> Option<Point> {
        let pos = self.view?.pick(pixel)?;
        game.mission.world.map().at(pos).map(|_| pos)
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

    fn player(&mut self, game: &Session, dst: Rect) -> Result<()> {
        let world = &game.mission.world;
        let sex = if game
            .mission
            .character()
            .is_some_and(|profile| profile.female)
        {
            "female"
        } else {
            "male"
        };
        if !self
            .atlas
            .draw(&mut self.canvas, &format!("player_{sex}"), dst, 0, 0)?
        {
            self.center(dst, 1, "@", AMBER)?;
        } else {
            self.underlayers(sex, dst, 0)?;
            let worn = world
                .worn_armor_ids()
                .filter_map(|id| world.instance(id))
                .map(|it| ("worn", it.kind));
            let wielded = world.weapon().map(|it| ("wielded", it));
            for (slot, kind) in worn.chain(wielded) {
                let id = world.item_id(kind);
                if !self.atlas.draw(
                    &mut self.canvas,
                    &format!("overlay_{sex}_{slot}_{id}"),
                    dst,
                    0,
                    0,
                )? {
                    self.atlas.draw(
                        &mut self.canvas,
                        &format!("overlay_{slot}_{id}"),
                        dst,
                        0,
                        0,
                    )?;
                }
            }
        }
        Ok(())
    }

    fn field(&mut self, world: &World, pos: Point, square: Rect) -> Result<()> {
        if let Some(t) = world
            .known_trap(pos)
            .filter(|_| world.can_see(pos) && world.vehicle_at(pos).is_none())
        {
            let color = if world.dangerous_trap(pos) {
                RED
            } else {
                AMBER
            };
            if !self
                .atlas
                .draw(&mut self.canvas, &t.id, square, variant(pos), 0)?
            {
                self.center(square, 1, &t.symbol.to_string(), color)?;
            }
            if world.dangerous_trap(pos) {
                self.brackets(square, RED)?;
            }
        }
        let Some((kind, level)) = hazard(world, pos) else {
            return Ok(());
        };
        let (id, glyph, color) = match kind {
            FieldKind::Fire => ("fd_fire", "▲", RED),
            FieldKind::Smoke => ("fd_smoke", "≋", WHITE),
            FieldKind::ToxicGas => ("fd_toxic_gas", "☠", AQUA),
            FieldKind::NuclearGas => ("fd_nuke_gas", "☢", AMBER),
            FieldKind::Web => ("fd_web", "}", WHITE),
            FieldKind::FungalHaze => ("fd_fungal_haze", "≋", AQUA),
            FieldKind::FungicidalGas => ("fd_fungicidal_gas", "8", WHITE),
            FieldKind::Acid => ("fd_acid", "5", AQUA),
            FieldKind::Electricity => ("fd_electricity", "9", AMBER),
            FieldKind::Water => ("fd_water", "~", AQUA),
            FieldKind::Bile => ("fd_bile", "%", AMBER),
            FieldKind::Milk => ("fd_milk", "~", WHITE),
            FieldKind::ColdAir => ("fd_cold_air2", "&", AQUA),
            FieldKind::Fog => ("fd_fog", "~", WHITE),
        };
        let mut mask = 0;
        if self.atlas.connected(id)
            || (kind == FieldKind::FungicidalGas && self.atlas.connected("fd_tear_gas"))
        {
            for (i, dir) in SIDES.into_iter().enumerate() {
                if pos
                    .neighbor(dir)
                    .and_then(|p| hazard(world, p))
                    .is_some_and(|(k, _)| k == kind)
                {
                    mask |= 1 << i;
                }
            }
        }
        let mut drawn = self
            .atlas
            .draw(&mut self.canvas, id, square, variant(pos), mask)?;
        // BN's field definition uses tear gas as the fallback for older tilesets.
        if !drawn && kind == FieldKind::FungicidalGas {
            drawn = self
                .atlas
                .draw(&mut self.canvas, "fd_tear_gas", square, variant(pos), mask)?;
        }
        if !drawn {
            self.center(square, 1, glyph, color)?;
        }
        for i in 0..i32::from(level) {
            self.fill(
                Rect::new(square.left() + 2 + i * 5, square.top() + 2, 3, 3),
                color,
            )?;
        }
        Ok(())
    }

    fn vehicle(&mut self, world: &World, pos: Point, dst: Rect) -> Result<()> {
        let Some(v) = world.vehicle_at(pos) else {
            return Ok(());
        };
        // BN vehicle sprite lists are ordered north, west, south, east.
        let rotation = match v.facing {
            Direction::West | Direction::NorthWest => 1,
            Direction::South | Direction::SouthWest => 2,
            Direction::East | Direction::SouthEast => 3,
            Direction::North | Direction::NorthEast => 0,
        };
        let mut drew = false;
        for part in v.parts.iter().filter(|p| v.position(p.offset) == Some(pos)) {
            let id = format!("vp_{}", part.part);
            drew |= self.atlas.oriented(
                &mut self.canvas,
                &id,
                dst,
                variant(pos),
                (if part.hp == 0 { "broken" } else { "" }, rotation),
            )?;
        }
        if !drew {
            self.center(dst, 1, "V", AQUA)?;
        }
        if pos == v.origin {
            self.brackets(dst, AQUA)?;
        }
        Ok(())
    }

    pub(super) fn terrain(
        &mut self,
        game: &Session,
        client: &Client,
        route: &std::collections::HashSet<Point>,
    ) -> Result<()> {
        let mission = &game.mission;
        let world = &mission.world;
        let map = world.map();
        let panel = map_rect();
        let view = client.viewport(game, self.atlas.projection);
        self.view = Some(view);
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
        let mut visible = Vec::new();
        for pos in view.visible(map.width(), map.height(), margin) {
            let dst = view.square(pos);
            layers.push((pos, dst, Layer::Ground));
            if !hidden(world, pos) {
                visible.push((pos, dst, Layer::Objects));
            }
        }
        layers.append(&mut visible);
        for body in world.corpses() {
            let dst = view.square(body.position);
            if bounds.has_intersection(dst) && world.can_see(body.position) {
                layers.push((body.position, dst, Layer::Body(body)));
            }
        }
        for npc in world
            .npcs()
            .filter(|n| n.zone == world.active_zone() && n.alive())
        {
            let dst = view.square(npc.position);
            if bounds.has_intersection(dst) && world.can_see(npc.position) {
                layers.push((npc.position, dst, Layer::Npc(npc)));
            }
        }
        for monster in world.monsters() {
            let dst = view.square(monster.position);
            if bounds.has_intersection(dst) && world.can_see(monster.position) {
                let actor = Layer::Monster {
                    id: monster.kind.id(),
                    burning: on_fire(world, monster),
                };
                layers.push((monster.position, dst, actor));
            }
        }
        let mut player = view.square(world.player());
        player.offset(-view.motion.0, -view.motion.1);
        layers.push((world.player(), player, Layer::Player));
        if view.projection == Projection::Isometric {
            // The stable painter's order is BN's checkerboard row and
            // column. Ground, objects and actors retain their local order.
            layers.sort_by_key(|(_, dst, _)| (dst.bottom(), dst.left()));
        }
        for (pos, dst, layer) in layers {
            let square = dst;
            match layer {
                Layer::Ground => {
                    if hidden(world, pos) {
                        if let Some(ch) = world.remembered(pos) {
                            self.ground_fill(square, Color::RGB(32, 42, 48))?;
                            self.center(square, 0, &ch.to_string(), Color::RGB(112, 133, 143))?;
                        } else if (pos.x ^ pos.y) & 1 == 1 {
                            self.ground_fill(square, Color::RGB(15, 22, 26))?;
                        }
                        continue;
                    }
                    let cell = map.at(pos).expect("clipped to the map");
                    let id = &cell.terrain.id;
                    let mask = if self.atlas.connected(id) {
                        connections(world, pos, id, false)
                    } else {
                        0
                    };
                    let seed = variant(pos);
                    if !self.atlas.draw(&mut self.canvas, id, square, seed, mask)? {
                        self.ground_fill(square, Color::RGB(57, 67, 67))?;
                        if !self
                            .atlas
                            .glyph(&mut self.canvas, cell.terrain.symbol, square)?
                        {
                            self.center(square, 0, &cell.terrain.symbol.to_string(), WHITE)?;
                        }
                    }
                }
                Layer::Objects => {
                    let seed = variant(pos);
                    if let Some(def) = map.at(pos).and_then(|c| c.furniture) {
                        let mask = if self.atlas.connected(&def.id) {
                            connections(world, pos, &def.id, true)
                        } else {
                            0
                        };
                        if !self
                            .atlas
                            .draw(&mut self.canvas, &def.id, square, seed, mask)?
                            && !self.atlas.glyph(&mut self.canvas, def.symbol, square)?
                        {
                            self.center(square, 0, &def.symbol.to_string(), WHITE)?;
                        }
                    }
                    if world.can_see(pos) {
                        self.vehicle(world, pos, square)?;
                        let items = world.items_at(pos);
                        if let Some(&(kind, _)) = items.first() {
                            if !self.atlas.draw(
                                &mut self.canvas,
                                world.item_id(kind),
                                square,
                                seed,
                                0,
                            )? {
                                self.center(square, 1, "*", AQUA)?;
                            }
                            let count = if items.len() > 1 { 9 } else { 5 };
                            self.fill(
                                Rect::new(square.right() - 11, square.bottom() - 6, count, 3),
                                AQUA,
                            )?;
                        }
                        self.field(world, pos, square)?;
                    }
                }
                Layer::Body(body) => {
                    if !self.atlas.draw(
                        &mut self.canvas,
                        &format!("corpse_{}", body.monster),
                        dst,
                        0,
                        0,
                    )? && !self.atlas.draw(&mut self.canvas, "corpse", dst, 0, 0)?
                    {
                        self.center(dst, 1, "%", AMBER)?;
                    }
                    if body.revive_at.is_some() && !body.pulped {
                        self.fill(Rect::new(dst.left() + 2, dst.bottom() - 4, 8, 3), AMBER)?;
                    }
                }
                Layer::Npc(npc) => {
                    let color = if npc.hostile { RED } else { AQUA };
                    if !self
                        .atlas
                        .draw(&mut self.canvas, "npc_male", dst, npc.id, 0)?
                    {
                        self.center(dst, 1, "@", color)?;
                    } else {
                        self.underlayers("male", dst, npc.id)?;
                    }
                    self.brackets(dst, color)?;
                }
                Layer::Monster { id, burning } => {
                    if !self.atlas.draw(&mut self.canvas, id, dst, 0, 0)? {
                        self.center(dst, 1, "Z", RED)?;
                    }
                    self.fill(Rect::new(dst.center().x - 6, dst.bottom() - 3, 12, 3), RED)?;
                    if burning {
                        // Few packs draw the effect itself. A half-size
                        // flame cannot be mistaken for a field on the tile.
                        let half = dst.width() / 2;
                        let corner = Rect::new(dst.right() - half as i32, dst.top(), half, half);
                        let seed = variant(pos);
                        if !self.atlas.draw(
                            &mut self.canvas,
                            "overlay_effect_onfire",
                            dst,
                            seed,
                            0,
                        )? && !self
                            .atlas
                            .draw(&mut self.canvas, "fd_fire", corner, seed, 0)?
                        {
                            self.center(corner, 1, "▲", AMBER)?;
                        }
                    }
                }
                Layer::Player => self.player(game, dst)?,
            }
        }
        self.brackets(player, AMBER)?;
        let selected = game.guide_exit.and_then(|dir| mission.region_exit(dir));
        if let Some(walk) = &client.walk {
            for &(_, pos) in &walk.steps {
                let r = view.square(pos);
                if panel.has_intersection(r) {
                    let center = r.center();
                    self.fill(Rect::new(center.x - 4, center.y - 4, 8, 8), AQUA)?;
                    if pos == walk.target {
                        self.brackets(r, AMBER)?;
                    }
                }
            }
        }
        for &pos in route.iter().filter(|_| client.walk.is_none()) {
            let r = view.square(pos);
            if panel.has_intersection(r) && !hidden(world, pos) {
                let center = r.center();
                self.fill(Rect::new(center.x - 3, center.y - 3, 6, 6), AMBER)?;
            }
        }
        let arrows = if view.projection == Projection::Isometric {
            ["↖", "↗", "↘", "↙"]
        } else {
            ["↑", "→", "↓", "←"]
        };
        for (dir, arrow) in SIDES.into_iter().zip(arrows) {
            if let Some(pos) = mission.region_exit(dir).filter(|&p| !hidden(world, p)) {
                let dst = view.square(pos);
                self.ground_fill(dst, Color::RGBA(10, 36, 42, 160))?;
                self.center(
                    dst,
                    1,
                    arrow,
                    if Some(pos) == selected { AMBER } else { AQUA },
                )?;
            }
        }
        if let Some(pos) = game
            .guide_stair
            .filter(|&p| p != world.player() && !hidden(world, p))
        {
            self.brackets(view.square(pos), AMBER)?;
        }
        for pos in [mission.target(), mission.sector_gate()]
            .into_iter()
            .flatten()
        {
            if !hidden(world, pos) {
                let dst = view.square(pos);
                self.brackets(dst, AQUA)?;
                if pos == mission.relay || Some(pos) == mission.sector_gate() {
                    self.center(dst, 1, ">", AQUA)?;
                }
            }
        }
        for charge in world.active_explosives() {
            if !hidden(world, charge.position) {
                let dst = view.square(charge.position);
                self.brackets(dst, RED)?;
                self.center(dst, 1, "!", RED)?;
            }
        }
        if let Some(aim) = game.aim {
            for pos in world.projectile_path(aim.target) {
                if !hidden(world, pos) {
                    let center = view.square(pos).center();
                    self.fill(Rect::new(center.x - 2, center.y - 2, 4, 4), RED)?;
                }
            }
            self.brackets(view.square(aim.target), RED)?;
        }
        if !client.settings && client.slots.selected.is_none() {
            if let Some(pos) = view
                .pick(client.cursor)
                .filter(|&pos| map.at(pos).is_some())
            {
                self.outline(view.square(pos), WHITE)?;
            }
        }
        self.canvas.set_clip_rect(None);
        Ok(())
    }
}
