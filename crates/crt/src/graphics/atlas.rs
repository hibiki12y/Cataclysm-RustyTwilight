//! BN tilesets share one sprite index space across sheets with different
//! dimensions. Pick weighted art deterministically, independent of zoom.

use anyhow::{ensure, Context, Result};
use sdl2::{
    image::LoadTexture,
    rect::Rect,
    render::{Texture, TextureCreator, WindowCanvas},
    video::WindowContext,
};
use serde_json::Value;
use std::{collections::HashMap, fs, path::Path};

struct Sheet<'a> {
    texture: Texture<'a>,
    first: u32,
    end: u32,
    columns: u32,
    size: [u32; 2],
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
}

// N E S W connections in clockwise order. Four pre-rotated sprites use
// the same zero direction as BN, with a vertical unrotated edge.
fn connection(mask: u8) -> (&'static str, u8) {
    match mask {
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
        ensure!(info["iso"] != true, "isometric tilesets are not supported");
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
            let texture = creator
                .load_texture(folder.join(file))
                .map_err(anyhow::Error::msg)
                .with_context(|| format!("loading sheet {file}"))?;
            let query = texture.query();
            let columns = query.width / size[0];
            let rows = query.height / size[1];
            ensure!(columns > 0 && rows > 0, "empty sprite sheet");
            let end = first
                .checked_add(columns.checked_mul(rows).context("atlas too large")?)
                .context("atlas index overflow")?;
            atlas.sheets.push(Sheet {
                texture,
                first,
                end,
                columns,
                size,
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
            let Some(sheet) = self
                .sheets
                .iter()
                .find(|s| index >= s.first && index < s.end)
            else {
                continue;
            };
            let index = index - sheet.first;
            let [w, h] = sheet.size;
            let src = Rect::new(
                ((index % sheet.columns) * w) as i32,
                ((index / sheet.columns) * h) as i32,
                w,
                h,
            );
            let x = dest.x() + sheet.offset[0] * dest.width() as i32 / self.base[0] as i32;
            let y = dest.y() + sheet.offset[1] * dest.height() as i32 / self.base[1] as i32;
            let dst = Rect::new(
                x,
                y,
                w * dest.width() / self.base[0],
                h * dest.height() / self.base[1],
            );
            canvas
                .copy(&sheet.texture, src, dst)
                .map_err(anyhow::Error::msg)?;
            rendered = true;
        }
        Ok(rendered)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
