//! Additional operations used by the security wing. Read all variants into a
//! separate table so older saves keep their original selection and RNG draws.
use super::{index, Canvas, Context, Point, Random, Range, Result, Template, Value};
use unicode_segmentation::UnicodeSegmentation;

pub(super) fn extended(id: &str) -> bool {
    matches!(
        id,
        "1x6_bash"
            | "1x6_bash_v"
            | "lab_security_3x3_EW"
            | "lab_security_prison_6x6_E"
            | "lab_security_prison_6x6_W"
            | "lab_security_10x10_N"
            | "lab_security_10x10_S"
            | "lab_security_14x14_corridor_1"
    )
}

#[derive(Debug)]
pub(super) struct Damage {
    x: Range,
    y: Range,
    repeat: Range,
    blood: Option<u8>,
}

impl Damage {
    pub(super) fn read(row: &Value, blood: Option<u8>) -> Option<Self> {
        Some(Self {
            x: serde_json::from_value(row["x"].clone()).ok()?,
            y: serde_json::from_value(row["y"].clone()).ok()?,
            repeat: serde_json::from_value(
                row.get("repeat").cloned().unwrap_or_else(|| Value::from(1)),
            )
            .ok()?,
            blood,
        })
    }

    pub(super) fn fits(&self, size: (u16, u16)) -> bool {
        self.x.check_axis("x", size.0).is_ok() && self.y.check_axis("y", size.1).is_ok()
    }

    pub(super) fn apply(
        &self,
        canvas: &mut Canvas,
        rng: &mut Random,
        budget: &mut usize,
        inherited: bool,
    ) -> Result<()> {
        let n = self.repeat.pick(rng);
        *budget = budget
            .checked_sub(usize::from(n))
            .context("too many lab impacts")?;
        for _ in 0..n {
            let p = Point {
                x: self.x.pick(rng),
                y: self.y.pick(rng),
            };
            let tile = &mut canvas.tiles[index(p, canvas.size.0)];
            if let Some(level) = self.blood {
                tile.blood = tile.blood.max(level);
                continue;
            }
            let Some(bash) = tile.furniture.or(tile.terrain).and_then(|t| {
                if inherited {
                    t.site.whole.bash.as_ref().or(t.site.bash.as_ref())
                } else {
                    t.site.bash.as_ref()
                }
            }) else {
                continue;
            };
            if tile.furniture.is_some() {
                tile.furniture = bash
                    .furniture
                    .as_deref()
                    .and_then(|id| canvas.catalog.furniture(id));
            } else if let Some(t) = bash
                .terrain
                .as_deref()
                .and_then(|id| canvas.catalog.terrain(id))
                .filter(|t| t.id != "t_null")
            {
                tile.terrain = Some(t);
            }
        }
        Ok(())
    }
}

/// Rubble placements from `place_rubble` gated behind `W_CODEX_MAPGEN_FIXES`.
#[derive(Debug)]
pub(super) struct Rubble {
    x: Range,
    y: Range,
    repeat: Range,
}

impl Rubble {
    pub(super) fn read(row: &Value) -> Option<Self> {
        Some(Self {
            x: serde_json::from_value(row["x"].clone()).ok()?,
            y: serde_json::from_value(row["y"].clone()).ok()?,
            repeat: serde_json::from_value(
                row.get("repeat").cloned().unwrap_or_else(|| Value::from(1)),
            )
            .ok()?,
        })
    }

    pub(super) fn fits(&self, size: (u16, u16)) -> bool {
        self.x.check_axis("x", size.0).is_ok() && self.y.check_axis("y", size.1).is_ok()
    }

    pub(super) fn apply(
        &self,
        canvas: &mut Canvas,
        rng: &mut Random,
        budget: &mut usize,
    ) -> Result<()> {
        let rubble = canvas.catalog.furniture("f_rubble");
        let n = self.repeat.pick(rng);
        *budget = budget
            .checked_sub(usize::from(n))
            .context("too many rubble placements")?;
        for _ in 0..n {
            let p = Point {
                x: self.x.pick(rng),
                y: self.y.pick(rng),
            };
            let tile = &mut canvas.tiles[index(p, canvas.size.0)];
            let passable = tile.terrain.is_some_and(|t| {
                crate::Cell {
                    terrain: t,
                    furniture: None,
                }
                .move_cost()
                .is_some()
            });
            if !passable {
                tile.terrain = canvas
                    .catalog
                    .terrain("t_floor")
                    .or_else(|| canvas.catalog.terrain("t_dirt"))
                    .or(tile.terrain);
            }
            tile.furniture = rubble;
        }
        Ok(())
    }
}

pub(super) fn read(mut body: Value) -> Option<Template> {
    let mut damage = Vec::new();
    if let Some(impacts) = body.as_object_mut()?.remove("set") {
        for row in impacts.as_array()? {
            if row["point"] != "bash" {
                return None;
            }
            damage.push(Damage::read(row, None)?);
        }
    }
    if let Some(fields) = body.as_object_mut()?.remove("place_fields") {
        for row in fields.as_array()? {
            if row["field"] != "fd_blood" {
                return None;
            }
            let level = row["intensity"].as_u64()?;
            if !(1..=3).contains(&level) {
                return None;
            }
            damage.push(Damage::read(row, Some(level as u8))?);
        }
    }
    if let Some(mapping) = body.get_mut("mapping") {
        let fields = mapping.get_mut("A")?.as_object_mut()?.remove("fields")?;
        if fields["field"] != "fd_blood" {
            return None;
        }
        for (y, row) in body["rows"].as_array()?.iter().enumerate() {
            for (x, key) in row.as_str()?.graphemes(true).enumerate() {
                if key == "A" {
                    damage.push(Damage {
                        x: Range::Fixed(x.try_into().ok()?),
                        y: Range::Fixed(y.try_into().ok()?),
                        repeat: Range::Fixed(1),
                        blood: Some(1),
                    });
                }
            }
        }
    }
    let mut template = Template::read(body, None, true)?;
    if !damage.iter().all(|stroke| stroke.fits(template.size)) {
        return None;
    }
    // 1x6_bash_v has a nominal 6×6 footprint, but only one affected tile.
    template.clip = true;
    template.damage = damage;
    Some(template)
}
