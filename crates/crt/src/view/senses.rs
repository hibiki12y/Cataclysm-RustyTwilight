//! Keep current observations separate from remembered terrain. In particular,
//! do not redraw furniture, doors or piles from a tile that is now in darkness.

use crt_core::{Point, World};
use unicode_width::UnicodeWidthChar;

use super::{View, AMBER, DANGER, DIM, WATER};

impl View {
    pub(super) fn memory_tile(&self, world: &World, pos: Point) -> String {
        let Some(symbol) = world.remembered(pos) else {
            return " ".into();
        };
        let glyph = match symbol {
            '@' => '†',
            c if c.width() == Some(1) => c,
            _ => '?',
        };
        self.paint(DIM, glyph)
    }

    pub(super) fn senses_hud(&self, world: &World) -> [String; 2] {
        let tr = |ko, en| self.language.text(ko, en);
        let left = world.lamp_seconds();
        let (color, lamp) = if left == 0 {
            (DANGER, tr("소형 전지 필요", "Need light cell"))
        } else if world.light_on() {
            (AMBER, tr("손전등 켬", "Lamp on"))
        } else {
            (DIM, tr("손전등 끔", "Lamp off"))
        };
        let volume = world.sound_at(world.player());
        [
            self.paint(color, format!("[^] {lamp} {left}s")),
            self.paint(
                if volume > 0 { AMBER } else { WATER },
                format!(
                    "[&] {}  {} {volume}",
                    tr("외침", "Shout"),
                    tr("소음", "Noise")
                ),
            ),
        ]
    }

    pub(super) fn senses_summary(&self, world: &World) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let here = world.player();
        format!(
            "{} {}   {} {}   {} {}",
            tr("현 위치 광량", "Local light"),
            world.light_at(here),
            tr("소음", "Noise"),
            world.sound_at(here),
            tr("냄새", "Scent"),
            world.scent_at(here),
        )
    }
}
