//! The BN projectile stops before blocking terrain. Monsters crossing its
//! path do not intercept it. Cones continue beyond the aiming square.
use super::{Spell, SpellPreview, World};
use crate::world::items::has_flag;
use crate::{Point, SpellShape};

fn delta(from: Point, to: Point) -> (f64, f64) {
    (
        f64::from(to.x) - f64::from(from.x),
        f64::from(to.y) - f64::from(from.y),
    )
}

impl World<'_> {
    fn spell_wall(&self, p: Point) -> bool {
        self.vehicle_opaque(p)
            || self.map.at(p).map_or(true, |c| {
                c.move_cost().is_none() && !has_flag(c, "THIN_OBSTACLE")
            })
    }

    pub(super) fn spell_impact(&self, target: Point) -> Point {
        let mut prev = self.player;
        for p in self.player.line_to(target) {
            if self.spell_wall(p) {
                return if prev == self.player { p } else { prev };
            }
            prev = p;
        }
        target
    }

    pub(super) fn spell_hits(&self, spell: &Spell, cast: SpellPreview, p: Point) -> bool {
        let Some(rules) = spell.rules.as_ref() else {
            return self.distance_to(cast.impact, p) <= cast.radius && self.sees(cast.impact, p);
        };
        let clear = |origin: Point| {
            spell.flags.contains("IGNORE_WALLS")
                || origin.line_to(p).all(|q| q == p || !self.spell_wall(q))
        };
        if matches!(rules.shape, SpellShape::Blast | SpellShape::Projectile) {
            return self.distance_to(cast.impact, p) <= cast.radius && clear(cast.impact);
        }
        if p == self.player || cast.target == self.player || !clear(self.player) {
            return false;
        }
        let (dx, dy) = delta(self.player, cast.target);
        let (x, y) = delta(self.player, p);
        let dot = x * dx + y * dy;
        let cross = y * dx - x * dy;
        if rules.shape == SpellShape::Cone {
            return self.distance_to(self.player, p) <= cast.range.saturating_add(1)
                && cross.atan2(dot).abs().to_degrees() <= f64::from(cast.radius) / 2. + 1e-9;
        }
        // A line ends at the selected tile. An odd width adds one more
        // clockwise row, as in BN's spell_effect_line.
        let len = dx.hypot(dy);
        let offset = (cross / len).round();
        let ccw = cast.radius / 2;
        dot > 0.
            && dot <= len * len + 1e-9
            && offset >= -f64::from(ccw)
            && offset <= f64::from(cast.radius - ccw)
    }

    /// A preview only counts visible hostiles, including for shots whose
    /// blast reaches unobserved tiles.
    pub fn spell_targets(&self, id: &str, target: Point) -> anyhow::Result<Vec<Point>> {
        let cast = self.preview_spell(id, target)?;
        let spell = self.map.catalog().spell(id).expect("known spell");
        if !matches!(spell.effect, Some(crate::SpellEffect::Attack(_))) {
            return Ok(vec![]);
        }
        Ok(self
            .zombies
            .iter()
            .filter(|m| {
                m.attitude(self.player) == crate::MonsterAttitude::Attack
                    && self.can_see(m.position)
                    && self.spell_hits(spell, cast, m.position)
            })
            .map(|m| m.position)
            .collect())
    }
}
