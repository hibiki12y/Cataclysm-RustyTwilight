//! BN tilesets share one sprite index space across sheets with different
//! dimensions. Pick weighted art deterministically, independent of zoom.

use anyhow::{ensure, Context, Result};
use sdl2::{
    image::LoadSurface,
    pixels::{Color, PixelFormatEnum},
    rect::Rect,
    render::{BlendMode, Texture, TextureCreator, WindowCanvas},
    surface::Surface,
    video::WindowContext,
};
use serde_json::Value;
use std::{collections::HashMap, fs, path::Path};

use super::projection::Projection;

/// Large BN sheets can exceed the GPU's maximum texture height. Split on
/// whole sprite boundaries and preserve BN's global row-major tile numbering.
#[derive(Clone, Copy)]
struct Grid {
    columns: u32,
    size: [u32; 2],
    chunk: [u32; 2],
}

impl Grid {
    fn source(self, index: u32) -> (usize, Rect) {
        let [w, h] = self.size;
        let [cw, ch] = self.chunk;
        let x = index % self.columns;
        let y = index / self.columns;
        let i = y / ch * self.columns.div_ceil(cw) + x / cw;
        (
            i as usize,
            Rect::new(((x % cw) * w) as i32, ((y % ch) * h) as i32, w, h),
        )
    }
}

struct Sheet<'a> {
    textures: Vec<Texture<'a>>,
    grid: Grid,
    first: u32,
    end: u32,
    offset: [i32; 2],
}

#[derive(Default)]
struct Sprites(Vec<(u32, Vec<u32>)>);

impl Sprites {
    fn read(value: &Value) -> Self {
        fn ids(value: &Value) -> Vec<u32> {
            value
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_else(|| std::slice::from_ref(value))
                .iter()
                .filter_map(|v| u32::try_from(v.as_u64()?).ok())
                .collect()
        }
        let mut variants = Vec::new();
        if let Some(entries) = value
            .as_array()
            .filter(|v| v.first().is_some_and(Value::is_object))
        {
            for entry in entries {
                let weight = entry["weight"].as_u64().unwrap_or(1).min(65535) as u32;
                let sprites = ids(&entry["sprite"]);
                if weight > 0 && !sprites.is_empty() {
                    variants.push((weight, sprites));
                }
            }
        } else {
            let sprites = ids(value);
            if !sprites.is_empty() {
                variants.push((1, sprites));
            }
        }
        Self(variants)
    }

    fn pick(&self, seed: u32, rotation: u8) -> Option<u32> {
        let total = self.0.iter().map(|v| u64::from(v.0)).sum::<u64>();
        let mut pick = u64::from(seed).checked_rem(total)?;
        for (weight, ids) in &self.0 {
            if pick < u64::from(*weight) {
                return Some(ids[usize::from(rotation) % ids.len()]);
            }
            pick -= u64::from(*weight);
        }
        None
    }
}

struct Art {
    fg: Sprites,
    bg: Sprites,
    connections: HashMap<String, Art>,
}

impl Art {
    fn parse(tile: &Value) -> Self {
        let connections = tile["additional_tiles"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|sub| Some((sub["id"].as_str()?.to_owned(), Self::parse(sub))))
            .collect();
        Self {
            fg: Sprites::read(&tile["fg"]),
            bg: Sprites::read(&tile["bg"]),
            connections,
        }
    }
}

pub(super) struct Atlas<'a> {
    sheets: Vec<Sheet<'a>>,
    index: HashMap<String, usize>,
    art: Vec<Art>,
    base: [u32; 2],
    pub projection: Projection,
    margin: u32,
    ascii: Option<u32>,
}

// N E S W connections in clockwise order. Four pre-rotated sprites use
// the same zero direction as BN, with a vertical unrotated edge.
fn connection(mask: u8) -> (&'static str, u8) {
    match mask & 0x0f {
        0 => ("unconnected", 0),
        15 => ("center", 0),
        5 => ("edge", 0),
        10 => ("edge", 1),
        4 => ("end_piece", 0),
        2 => ("end_piece", 1),
        1 => ("end_piece", 2),
        8 => ("end_piece", 3),
        6 => ("corner", 0),
        3 => ("corner", 1),
        9 => ("corner", 2),
        12 => ("corner", 3),
        14 => ("t_connection", 0),
        7 => ("t_connection", 1),
        11 => ("t_connection", 2),
        _ => ("t_connection", 3),
    }
}

impl<'a> Atlas<'a> {
    pub fn load(creator: &'a TextureCreator<WindowContext>, folder: &Path) -> Result<Self> {
        let path = folder.join("tile_config.json");
        let file = fs::read(&path).with_context(|| format!("loading {}", path.display()))?;
        let json: Value = serde_json::from_slice(&file)?;
        let info = &json["tile_info"][0];
        let projection = if info["iso"] == true {
            Projection::Isometric
        } else {
            Projection::Square
        };
        let dimension = |v: &Value, default: u32| -> Result<u32> {
            let n = v.as_u64().unwrap_or(u64::from(default));
            ensure!((1..=2048).contains(&n), "invalid tile size");
            Ok(n as u32)
        };
        let base = [
            dimension(&info["width"], 0)?,
            dimension(&info["height"], 0)?,
        ];
        let mut atlas = Self {
            sheets: Vec::new(),
            index: HashMap::new(),
            art: Vec::new(),
            base,
            projection,
            margin: 0,
            ascii: None,
        };
        let mut first = 0_u32;
        for page in json["tiles-new"]
            .as_array()
            .context("missing sprite sheets")?
        {
            let file = page["file"].as_str().context("missing sheet file")?;
            ensure!(
                Path::new(file)
                    .components()
                    .all(|c| matches!(c, std::path::Component::Normal(_))),
                "invalid sheet path"
            );
            let size = [
                dimension(&page["sprite_width"], base[0])?,
                dimension(&page["sprite_height"], base[1])?,
            ];
            let offset = ["sprite_offset_x", "sprite_offset_y"]
                .map(|key| page[key].as_i64().unwrap_or_default().clamp(-2048, 2048) as i32);
            let mut surface = Surface::from_file(folder.join(file))
                .map_err(anyhow::Error::msg)
                .with_context(|| format!("loading sheet {file}"))?;
            if let Some(key) = page.get("transparency") {
                let component = |k: &str| -> Result<u8> {
                    Ok(u8::try_from(
                        key[k].as_u64().context("invalid transparent color")?,
                    )?)
                };
                surface
                    .set_color_key(
                        true,
                        Color::RGB(component("R")?, component("G")?, component("B")?),
                    )
                    .map_err(anyhow::Error::msg)?;
            }
            let columns = surface.width() / size[0];
            let rows = surface.height() / size[1];
            ensure!(columns > 0 && rows > 0, "empty sprite sheet");
            let end = first
                .checked_add(columns.checked_mul(rows).context("atlas too large")?)
                .context("atlas index overflow")?;
            if folder.ends_with("ASCIITileset") {
                for row in page["ascii"].as_array().into_iter().flatten() {
                    if row["color"] == "WHITE" && row["bold"] == true {
                        let n =
                            u32::try_from(row["offset"].as_u64().context("missing ASCII offset")?)?;
                        ensure!(
                            n.checked_add(256).is_some_and(|n| n <= end - first),
                            "invalid ASCII offset"
                        );
                        atlas.ascii = Some(first + n);
                    }
                }
            }
            let chunk = size.map(|s| 2048 / s);
            let mut textures = Vec::new();
            if columns <= chunk[0] && rows <= chunk[1] {
                textures.push(creator.create_texture_from_surface(&surface)?);
            } else {
                surface
                    .set_blend_mode(BlendMode::None)
                    .map_err(anyhow::Error::msg)?;
                for y in (0..rows).step_by(chunk[1] as usize) {
                    for x in (0..columns).step_by(chunk[0] as usize) {
                        let w = (columns - x).min(chunk[0]) * size[0];
                        let h = (rows - y).min(chunk[1]) * size[1];
                        let src = Rect::new((x * size[0]) as i32, (y * size[1]) as i32, w, h);
                        let mut piece = Surface::new(w, h, PixelFormatEnum::RGBA32)
                            .map_err(anyhow::Error::msg)?;
                        surface
                            .blit(src, &mut piece, None)
                            .map_err(anyhow::Error::msg)?;
                        textures.push(creator.create_texture_from_surface(&piece)?);
                    }
                }
            }
            for axis in 0..2 {
                let before = (-offset[axis]).max(0) as u32;
                let after = (offset[axis] + size[axis] as i32 - base[axis] as i32).max(0) as u32;
                atlas.margin = atlas.margin.max(before.max(after).div_ceil(base[axis]));
            }
            atlas.sheets.push(Sheet {
                textures,
                first,
                end,
                grid: Grid {
                    columns,
                    size,
                    chunk,
                },
                offset,
            });
            first = end;
            for tile in page["tiles"].as_array().into_iter().flatten() {
                let index = atlas.art.len();
                let ids = &tile["id"];
                for id in ids
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or_else(|| std::slice::from_ref(ids))
                    .iter()
                    .filter_map(Value::as_str)
                {
                    atlas.index.entry(id.into()).or_insert(index);
                }
                atlas.art.push(Art::parse(tile));
            }
        }
        ensure!(!atlas.index.is_empty(), "empty tileset");
        Ok(atlas)
    }

    pub fn margin(&self, width: i32) -> i32 {
        (self.margin as i32 + i32::from(self.projection == Projection::Isometric)) * width
    }

    /// The ASCII pack's fallback page is its main artwork. Index the white
    /// CP437 row for printable symbols, using the UI font for Unicode.
    pub fn glyph(&self, canvas: &mut WindowCanvas, ch: char, dst: Rect) -> Result<bool> {
        let Some(base) = self.ascii.filter(|_| ch.is_ascii_graphic()) else {
            return Ok(false);
        };
        self.sprite(canvas, base + u32::from(ch), dst)
    }

    fn sprite(&self, canvas: &mut WindowCanvas, index: u32, dest: Rect) -> Result<bool> {
        let Some(sheet) = self
            .sheets
            .iter()
            .find(|s| index >= s.first && index < s.end)
        else {
            return Ok(false);
        };
        let (chunk, src) = sheet.grid.source(index - sheet.first);
        let [w, h] = sheet.grid.size;
        // The HitButton footprint occupies the bottom 8 rows of a 16x20
        // sprite. A gear icon on the title page instead uses its own box.
        let iso = self.projection == Projection::Isometric && dest.height() * 2 == dest.width();
        let height = if iso {
            dest.width() * self.base[1] / self.base[0]
        } else {
            dest.height()
        };
        let x = dest.x() + sheet.offset[0] * dest.width() as i32 / self.base[0] as i32;
        let y =
            dest.bottom() - height as i32 + sheet.offset[1] * height as i32 / self.base[1] as i32;
        let dst = Rect::new(
            x,
            y,
            w * dest.width() / self.base[0],
            h * height / self.base[1],
        );
        canvas
            .copy(&sheet.textures[chunk], src, dst)
            .map_err(anyhow::Error::msg)?;
        Ok(true)
    }

    pub fn connected(&self, id: &str) -> bool {
        self.index
            .get(id)
            .is_some_and(|&i| !self.art[i].connections.is_empty())
    }

    pub fn draw(
        &self,
        canvas: &mut WindowCanvas,
        id: &str,
        dest: Rect,
        seed: u32,
        mask: u8,
    ) -> Result<bool> {
        self.oriented(canvas, id, dest, seed, connection(mask))
    }

    pub fn oriented(
        &self,
        canvas: &mut WindowCanvas,
        id: &str,
        dest: Rect,
        seed: u32,
        (name, rotation): (&str, u8),
    ) -> Result<bool> {
        let Some(&idx) = self.index.get(id) else {
            return Ok(false);
        };
        let base = &self.art[idx];
        let art = base.connections.get(name).unwrap_or(base);
        let mut rendered = false;
        for index in [art.bg.pick(seed, rotation), art.fg.pick(seed, rotation)]
            .into_iter()
            .flatten()
        {
            rendered |= self.sprite(canvas, index, dest)?;
        }
        Ok(rendered)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A sheet wider and taller than a texture must keep the same indices
    /// in its last partial column, first row of the next block and last row.
    #[test]
    fn large_sheets_keep_global_indices() {
        let grid = Grid {
            columns: 65,
            size: [32, 32],
            chunk: [64, 64],
        };
        for (index, block, x, y) in [
            (0, 0, 0, 0),
            (64, 1, 0, 0),
            (65, 0, 0, 32),
            (65 * 63 + 64, 1, 0, 2016),
            (65 * 64, 2, 0, 0),
            (65 * 65 + 64, 3, 0, 32),
        ] {
            assert_eq!(grid.source(index), (block, Rect::new(x, y, 32, 32)));
        }
    }

    /// A weighted choice is stable when panning. Turning a connected tile
    /// selects only a rotation inside the already chosen variant.
    #[test]
    fn weights_and_rotations_are_independent() {
        let art = Sprites::read(
            &serde_json::json!([{"weight":2,"sprite":[4,5]},{"weight":1,"sprite":9}]),
        );
        assert_eq!(art.pick(0, 1), Some(5));
        assert_eq!(art.pick(1, 2), Some(4));
        assert_eq!(art.pick(2, 3), Some(9));
        assert_eq!(art.pick(3, 1), Some(5));
        assert_eq!(Sprites::read(&Value::Null).pick(0, 0), None);
    }
}
