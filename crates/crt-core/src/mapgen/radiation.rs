//! BN setmap paints point, line and square radiation with one amount
//! draw per square. These draws must not perturb the original spawn streams.
use super::{
    paint::{index, Canvas, Size},
    spawn::{defaulted, Range},
};
use crate::{random::Random, Point};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Shape {
    Point,
    Line,
    Square,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Stroke {
    shape: Shape,
    x: Range,
    y: Range,
    x2: Option<Range>,
    y2: Option<Range>,
    amount: Range,
    chance: Option<u16>,
    #[serde(default, deserialize_with = "defaulted::<_,1>")]
    repeat: Option<Range>,
}

pub(super) fn take(value: &mut Value) -> Option<Vec<Stroke>> {
    let Some(set) = value.get_mut("set") else {
        return Some(Vec::new());
    };
    let entries = set.as_array_mut()?;
    let mut strokes = Vec::new();
    for mut rule in std::mem::take(entries) {
        let mut shapes = ["point", "line", "square"]
            .into_iter()
            .filter(|&key| rule[key] == "radiation");
        if let Some(shape) = shapes.next() {
            if shapes.next().is_some() || rule.get("shape").is_some() {
                return None;
            }
            rule.as_object_mut()?.remove(shape);
            rule["shape"] = Value::String(shape.into());
            strokes.push(serde_json::from_value(rule).ok()?);
        } else {
            entries.push(rule);
        }
    }
    Some(strokes)
}

impl Stroke {
    pub(super) fn check(&self, size: Size) -> Result<()> {
        ensure!(self.chance != Some(0), "invalid radiation chance");
        let end = !matches!(self.shape, Shape::Point);
        ensure!(
            self.x2.is_some() == end && self.y2.is_some() == end,
            "invalid radiation endpoints"
        );
        for (axis, first, last, limit) in [
            ("x", self.x, self.x2, size.0),
            ("y", self.y, self.y2, size.1),
        ] {
            first.check_axis(axis, limit)?;
            if let Some(last) = last {
                last.check_axis(axis, limit)?;
            }
        }
        Ok(())
    }

    pub(super) fn apply(
        &self,
        canvas: &mut Canvas<'_>,
        rng: &mut Random,
        budget: &mut usize,
    ) -> Result<()> {
        self.check(canvas.size)?;
        let chance = self.chance.unwrap_or(1);
        if chance > 1 && rng.below(u64::from(chance)) != 0 {
            return Ok(());
        }
        let count = self.repeat.unwrap_or(Range::Fixed(1)).pick(rng);
        *budget = budget
            .checked_sub(usize::from(count))
            .context("too many radiation strokes")?;
        for _ in 0..count {
            let mut first = Point {
                x: self.x.pick(rng),
                y: self.y.pick(rng),
            };
            let mut last = self.x2.zip(self.y2).map(|(x, y)| Point {
                x: x.pick(rng),
                y: y.pick(rng),
            });
            if let Some(end) = &mut last {
                super::paint::order_endpoints(&mut first, end);
            }
            let mut paint = |p: Point| -> Result<()> {
                *budget = budget
                    .checked_sub(1)
                    .context("too many irradiated squares")?;
                canvas.tiles[index(p, canvas.size.0)].radiation = u32::from(self.amount.pick(rng));
                Ok(())
            };
            match self.shape {
                Shape::Point => paint(first)?,
                Shape::Line => {
                    for p in first.line_to(last.context("missing radiation endpoint")?) {
                        paint(p)?;
                    }
                }
                Shape::Square => {
                    let last = last.context("missing radiation corner")?;
                    for x in first.x..=last.x {
                        for y in first.y..=last.y {
                            paint(Point { x, y })?;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
