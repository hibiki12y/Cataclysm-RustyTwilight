//! The map and the mouse share one transform, including camera easing.
//! Terrain memory contains symbols only. Never resolve unseen live objects.

use crate::view::graphical::hazard;
use anyhow::Result;
use crt_core::{Direction, FieldKind, Point, World};
use sdl2::{pixels::Color, rect::Rect};

use super::{
    draw::{Display, AMBER, AQUA, RED, WHITE},
    Client, Session, ZOOMS,
};

pub(super) fn map_rect() -> Rect {
    Rect::new(20, 86, 924, 600)
}

const SIDES: [Direction; 4] = [
    Direction::North,
    Direction::East,
    Direction::South,
    Direction::West,
];

struct Viewport {
    zoom: i32,
    origin: (i32, i32),
    motion: (i32, i32),
}

impl Viewport {
    fn new(focus: Point, zoom: i32, pan: (i32, i32), motion: (i32, i32)) -> Self {
        let center = map_rect().center();
        let x = center.x - zoom / 2 - i32::from(focus.x) * zoom + pan.0 + motion.0;
        let y = center.y - zoom / 2 - i32::from(focus.y) * zoom + pan.1 + motion.1;
        Self {
            zoom,
            origin: (x, y),
            motion,
        }
    }

    fn square(&self, pos: Point) -> Rect {
        Rect::new(
            self.origin.0 + self.zoom * i32::from(pos.x),
            self.origin.1 + self.zoom * i32::from(pos.y),
            self.zoom as u32,
            self.zoom as u32,
        )
    }

    fn pick(&self, pixel: (i32, i32)) -> Option<Point> {
        if !map_rect().contains_point(pixel) {
            return None;
        }
        Some(Point {
            x: u16::try_from((pixel.0 - self.origin.0).div_euclid(self.zoom)).ok()?,
            y: u16::try_from((pixel.1 - self.origin.1).div_euclid(self.zoom)).ok()?,
        })
    }

    // Oversized sprites can overlap the viewport even if their origin is
    // outside it. Restrict the work to the visible area plus a small margin.
    fn range(&self, start: i32, end: i32, origin: i32, limit: u16) -> std::ops::Range<u16> {
        let dimension = |p: i32| p.clamp(0, i32::from(limit)) as u16;
        dimension((start - origin).div_euclid(self.zoom) - 2)
            ..dimension((end - origin).div_euclid(self.zoom) + 3)
    }
}

impl Client {
    fn viewport(&self, game: &Session) -> Viewport {
        let zoom = ZOOMS[self.prefs.zoom] as i32;
        let focus = game
            .aim
            .map_or_else(|| game.mission.world.player(), |aim| aim.target);
        Viewport::new(focus, zoom, self.camera.pan, self.camera.pixels(zoom))
    }

    pub(super) fn map_tile(&self, game: &Session) -> Option<Point> {
        let pos = self.viewport(game).pick(self.cursor)?;
        game.mission.world.map().at(pos).map(|_| pos)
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

impl Display<'_, '_> {
    fn brackets(&mut self, r: Rect, color: Color) -> Result<()> {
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
            // The base body in UltimateCataclysm is an undressed paper doll.
            // Underlayers are cosmetic and grant no equipment or protection.
            for layer in [
                "worn_undershirt",
                "worn_shorts",
                "mutation_hair_brown_short",
            ] {
                self.atlas.draw(
                    &mut self.canvas,
                    &format!("overlay_{sex}_{layer}"),
                    dst,
                    0,
                    0,
                )?;
            }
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
        self.brackets(dst, AMBER)
    }

    fn field(&mut self, world: &World, pos: Point, square: Rect) -> Result<()> {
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
            FieldKind::Acid => ("fd_acid", "5", AQUA),
            FieldKind::Electricity => ("fd_electricity", "9", AMBER),
            FieldKind::ColdAir => ("fd_cold_air2", "&", AQUA),
            FieldKind::Fog => ("fd_fog", "~", WHITE),
        };
        let mut mask = 0;
        if self.atlas.connected(id) {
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
        if !self
            .atlas
            .draw(&mut self.canvas, id, square, variant(pos), mask)?
        {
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
        let view = client.viewport(game);
        self.canvas.set_clip_rect(panel);
        self.fill(panel, Color::RGB(12, 18, 22))?;
        let xs = view.range(panel.left(), panel.right(), view.origin.0, map.width());
        let ys = view.range(panel.top(), panel.bottom(), view.origin.1, map.height());
        let mut visible = Vec::new();
        for y in ys {
            for x in xs.clone() {
                let pos = Point { x, y };
                let square = view.square(pos);
                if hidden(world, pos) {
                    if let Some(ch) = world.remembered(pos) {
                        self.fill(square, Color::RGB(32, 42, 48))?;
                        self.center(square, 0, &ch.to_string(), Color::RGB(112, 133, 143))?;
                    } else if (x ^ y) & 1 == 1 {
                        self.fill(square, Color::RGB(15, 22, 26))?;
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
                    self.fill(square, Color::RGB(57, 67, 67))?;
                    self.center(square, 0, &cell.terrain.symbol.to_string(), WHITE)?;
                }
                visible.push((pos, square, seed, cell.furniture));
            }
        }
        for (pos, square, seed, furniture) in visible {
            if let Some(def) = furniture {
                let mask = if self.atlas.connected(&def.id) {
                    connections(world, pos, &def.id, true)
                } else {
                    0
                };
                if !self
                    .atlas
                    .draw(&mut self.canvas, &def.id, square, seed, mask)?
                {
                    self.center(square, 0, &def.symbol.to_string(), WHITE)?;
                }
            }
            if world.can_see(pos) {
                self.vehicle(world, pos, square)?;
                let items = world.items_at(pos);
                if let Some(&(kind, _)) = items.first() {
                    if !self
                        .atlas
                        .draw(&mut self.canvas, world.item_id(kind), square, seed, 0)?
                    {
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
        for (dir, arrow) in SIDES.into_iter().zip(["↑", "→", "↓", "←"]) {
            if let Some(pos) = mission.region_exit(dir).filter(|&p| !hidden(world, p)) {
                let dst = view.square(pos);
                self.fill(dst, Color::RGBA(10, 36, 42, 160))?;
                self.center(
                    dst,
                    1,
                    arrow,
                    if Some(pos) == selected { AMBER } else { AQUA },
                )?;
            }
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
        for body in world.corpses() {
            let dst = view.square(body.position);
            if !panel.has_intersection(dst) || !world.can_see(body.position) {
                continue;
            }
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
        for charge in world.active_explosives() {
            if !hidden(world, charge.position) {
                let dst = view.square(charge.position);
                self.brackets(dst, RED)?;
                self.center(dst, 1, "!", RED)?;
            }
        }
        for npc in world
            .npcs()
            .filter(|n| n.zone == world.active_zone() && n.alive())
        {
            let dst = view.square(npc.position);
            if !panel.has_intersection(dst) || !world.can_see(npc.position) {
                continue;
            }
            let color = if npc.hostile { RED } else { AQUA };
            if !self
                .atlas
                .draw(&mut self.canvas, "npc_male", dst, npc.id, 0)?
            {
                self.center(dst, 1, "@", color)?;
            } else {
                for layer in [
                    "overlay_male_worn_shorts",
                    "overlay_male_worn_tshirt",
                    "overlay_male_mutation_hair_brown_short",
                ] {
                    self.atlas.draw(&mut self.canvas, layer, dst, npc.id, 0)?;
                }
            }
            self.brackets(dst, color)?;
        }
        for monster in world.monsters() {
            let dst = view.square(monster.position);
            if !panel.has_intersection(dst) || !world.can_see(monster.position) {
                continue;
            }
            if !self
                .atlas
                .draw(&mut self.canvas, monster.kind.id(), dst, 0, 0)?
            {
                self.center(dst, 1, "Z", RED)?;
            }
            self.fill(Rect::new(dst.center().x - 6, dst.bottom() - 3, 12, 3), RED)?;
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
        let mut dst = view.square(world.player());
        dst.offset(-view.motion.0, -view.motion.1);
        self.player(game, dst)?;
        if !client.settings {
            if let Some(pos) = view
                .pick(client.cursor)
                .filter(|&pos| map.at(pos).is_some())
            {
                self.border(view.square(pos), WHITE)?;
            }
        }
        self.canvas.set_clip_rect(None);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mouse positions on each side of a tile boundary must select the
    /// same map cell that was drawn, including a partly animated camera.
    #[test]
    fn panned_map_round_trips_all_zoom_levels() {
        let focus = Point { x: 16, y: 35 };
        for zoom in ZOOMS {
            let v = Viewport::new(focus, zoom as i32, (13, -8), (-11, 4));
            for dir in Direction::ALL {
                let pos = focus.neighbor(dir).unwrap();
                let r = v.square(pos);
                assert_eq!(v.pick((r.left(), r.top())), Some(pos));
                assert_eq!(v.pick((r.right() - 1, r.bottom() - 1)), Some(pos));
                assert_ne!(v.pick((r.right(), r.bottom())), Some(pos));
            }
        }
    }

    /// A click on the side panel or beyond the northwestern corner must
    /// never get rounded onto the first valid square.
    #[test]
    fn negative_map_space_and_ui_are_not_clickable() {
        let v = Viewport::new(Point { x: 0, y: 0 }, 48, (0, 0), (0, 0));
        assert_eq!(v.pick((v.origin.0 - 1, v.origin.1)), None);
        assert_eq!(v.pick((v.origin.0, v.origin.1 - 1)), None);
        assert_eq!(v.pick((map_rect().right(), map_rect().bottom() - 1)), None);
        assert_eq!(v.range(20, 944, 2000, 64), 0..0);
        assert_eq!(v.range(20, 944, -65536, 64), 64..64);
    }
}
