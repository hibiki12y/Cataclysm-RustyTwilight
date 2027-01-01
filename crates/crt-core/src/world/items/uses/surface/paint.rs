//! A paint tool keeps its layer and color in BN's item variables. Painting
//! one layer leaves the other intact, including on an imported object.

use super::{gates, valid_mark_text, TileMark, World};
use crate::{Point, UseRule};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeMap;

const LAYER: &str = "PAINT_LAYER";
const COLOR: &str = "PAINT_COLOR";
const TINT: &str = "tint_color";
const FOREGROUND: &str = "tint_color_fg";
const BACKGROUND: &str = "tint_color_bg";
const PAINT_MOVES: u32 = 30;

/// The parts of an object that will receive paint in the next stroke.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaintLayer {
    #[default]
    Both,
    Foreground,
    Background,
}

impl PaintLayer {
    fn variable(self) -> &'static str {
        match self {
            Self::Both => "both",
            Self::Foreground => "fg",
            Self::Background => "bg",
        }
    }

    fn already(self, pair: (Option<&str>, Option<&str>), color: Option<&str>) -> bool {
        (self == Self::Background || pair.0 == color)
            && (self == Self::Foreground || pair.1 == color)
    }

    fn charges(self, units: usize) -> usize {
        match self {
            Self::Both => units,
            _ => units.div_ceil(2),
        }
    }

    fn tint(self, vars: &mut BTreeMap<String, String>, color: &str) {
        let key = match self {
            Self::Both => {
                vars.remove(FOREGROUND);
                vars.remove(BACKGROUND);
                TINT
            }
            Self::Foreground => FOREGROUND,
            Self::Background => BACKGROUND,
        };
        if color.is_empty() {
            vars.remove(key);
        } else {
            vars.insert(key.to_owned(), color.to_owned());
        }
    }
}

impl TileMark {
    /// Foreground and background, falling back to a single coat on both.
    pub fn paint_layers(&self) -> (Option<&str>, Option<&str>) {
        let base = self.paint.as_deref();
        (
            self.paint_fg.as_deref().or(base),
            self.paint_bg.as_deref().or(base),
        )
    }

    pub fn has_paint(&self) -> bool {
        self.paint.is_some() || self.paint_fg.is_some() || self.paint_bg.is_some()
    }

    fn apply_paint(&mut self, layer: PaintLayer, color: &str) {
        let paint = (!color.is_empty()).then(|| color.to_owned());
        match layer {
            PaintLayer::Both => {
                self.paint = paint;
                self.paint_fg = None;
                self.paint_bg = None;
            }
            PaintLayer::Foreground => self.paint_fg = paint,
            PaintLayer::Background => self.paint_bg = paint,
        }
    }
}

impl World<'_> {
    /// Whether a carried painter offers color selection, or no configuration at all.
    pub fn painter_config(&self, id: u64) -> Option<bool> {
        if !self.in_wave(gates::PAINTER_SETTINGS) {
            return None;
        }
        let item = self.instance(id).filter(|item| item.position.is_none())?;
        self.uses_of(item.kind)?
            .values()
            .find_map(|action| match action.rule {
                UseRule::ConfigurePaint { color_swap } => Some(color_swap),
                UseRule::Untyped if action.action == "paint_stuff_cfg" => Some(false),
                _ => None,
            })
    }

    /// The saved setting is inert for earlier campaigns.
    pub fn painter_layer(&self, id: u64) -> PaintLayer {
        let stored = self
            .painter_config(id)
            .and_then(|_| self.item_state(id))
            .and_then(|s| s.vars.get(LAYER));
        match stored.map(String::as_str) {
            Some("fg" | "1") => PaintLayer::Foreground,
            Some("bg" | "2") => PaintLayer::Background,
            _ => PaintLayer::Both,
        }
    }

    /// The color chosen for this can, including a color set in BN.
    pub fn painter_color(&self, id: u64) -> Option<&str> {
        self.painter_config(id)?;
        let color = self.item_state(id)?.vars.get(COLOR)?;
        self.map
            .catalog()
            .paint_color_name(color)
            .map(|_| color.as_str())
    }

    /// Configure a tool even when empty. BN charges neither time nor paint.
    pub fn configure_paint_layer(&mut self, id: u64, layer: PaintLayer) -> Result<()> {
        ensure!(
            self.painter_config(id).is_some(),
            "this tool has no paint settings"
        );
        self.update_item_state(id, |state| {
            state
                .vars
                .insert(LAYER.to_owned(), layer.variable().to_owned());
        })
    }

    /// The color picker identifies swatches by value, never by translated label.
    pub fn configure_paint_color(&mut self, id: u64, rgba: u32) -> Result<()> {
        ensure!(
            self.painter_config(id) == Some(true),
            "this painter cannot change color"
        );
        ensure!(
            self.map.catalog().paint_colors().contains_key(&rgba),
            "unknown paint color"
        );
        let color = format!("#{rgba:08x}");
        self.update_item_state(id, |state| {
            PaintLayer::Both.tint(&mut state.vars, &color);
            state.vars.insert(COLOR.to_owned(), color);
        })
    }

    /// Paint an adjacent square. An empty color is the solvent in a brush.
    pub fn paint_tile(&mut self, tool_id: u64, at: Point, color: &str) -> Result<()> {
        self.check_surface_wave()?;
        self.check_adjacent_tile(at)?;
        ensure!(
            self.has_carried_tool_action(tool_id, "paint_stuff"),
            "item cannot be used to paint"
        );
        let color = color.trim();
        let layer = self.painter_layer(tool_id);
        if self.paint_strips_only(tool_id) {
            ensure!(color.is_empty(), "a brush has no paint");
            ensure!(
                self.tile_mark(at).is_some_and(TileMark::has_paint),
                "there is no paint to remove"
            );
        } else {
            ensure!(
                valid_mark_text(color),
                "paint color must be non-empty, bounded and free of control characters"
            );
            if self.in_wave(gates::PAINTER_SETTINGS) {
                ensure!(
                    !self
                        .tile_mark(at)
                        .is_some_and(|mark| layer.already(mark.paint_layers(), Some(color))),
                    "this layer is already that color"
                );
            }
        }
        self.pay_mark(tool_id)?;
        let zone = self.active_zone().to_owned();
        self.items
            .surface_marks
            .change(&zone, at, |mark| mark.apply_paint(layer, color));
        self.mark_time(PAINT_MOVES)
    }

    /// The original uniform coat of paint on an item.
    pub fn item_tint(&self, id: u64) -> Option<&str> {
        self.item_state(id)?.vars.get(TINT).map(String::as_str)
    }

    /// Resolve the two coats separately, as in BN's color_from_vars.
    pub fn item_paint_layers(&self, id: u64) -> (Option<&str>, Option<&str>) {
        let base = self.item_tint(id);
        if !self.in_wave(gates::PAINTER_SETTINGS) {
            return (base, base);
        }
        let read = |key| self.item_state(id)?.vars.get(key).map(String::as_str);
        (read(FOREGROUND).or(base), read(BACKGROUND).or(base))
    }

    /// Solid objects on the square, excluding food and NO_PAINT items.
    pub fn paintable_items(&self, at: Point) -> Vec<u64> {
        self.instances()
            .filter(|it| it.position == Some(at))
            .filter(|it| {
                self.item_definition(it.kind).is_some_and(|def| {
                    !def.liquid && def.kind != "COMESTIBLE" && !def.flags.contains("NO_PAINT")
                })
            })
            .map(|it| it.id)
            .collect()
    }

    /// Paint as much of a stack as the tool can cover. A single layer takes
    /// half the paint, rounded up once per use rather than once per object.
    pub fn paint_items(&mut self, tool_id: u64, at: Point, color: &str) -> Result<usize> {
        self.check_surface_wave()?;
        self.check_adjacent_tile(at)?;
        ensure!(
            self.has_carried_tool_action(tool_id, "paint_stuff"),
            "item cannot be used to paint"
        );
        let color = color.trim();
        ensure!(
            color.is_empty() == self.paint_strips_only(tool_id),
            "this tool cannot do that"
        );
        ensure!(
            color.is_empty() || valid_mark_text(color),
            "invalid paint color"
        );
        let layer = self.painter_layer(tool_id);
        let mut next = self.clone();
        let mut changed = 0usize;
        for id in next.paintable_items(at) {
            if layer.already(
                next.item_paint_layers(id),
                (!color.is_empty()).then_some(color),
            ) {
                continue;
            }
            let units = next.instance(id).map_or(1, |it| it.count);
            let total = changed
                .checked_add(usize::from(units))
                .context("too many painted items")?;
            let mut paid = next.clone();
            if (layer.charges(changed)..layer.charges(total))
                .any(|_| paid.pay_mark(tool_id).is_err())
            {
                break;
            }
            paid.update_item_state(id, |state| layer.tint(&mut state.vars, color))?;
            next = paid;
            changed = total;
        }
        ensure!(changed > 0, "there is nothing to paint");
        let moves = u32::try_from(changed)?
            .checked_mul(PAINT_MOVES)
            .context("too many painted items")?;
        next.mark_time(moves)?;
        *self = next;
        Ok(changed)
    }
}
