//! The BN projectile stops before blocking terrain. Monsters crossing its
//! path do not intercept it. Cones continue beyond the aiming square.
use super::{Spell, SpellPreview, World};
use crate::world::items::has_flag;
use crate::{FieldKind, Point, SpellShape};

type FieldCells = Vec<(Point, u8)>;

fn delta(from: Point, to: Point) -> (f64, f64) {
    (
        f64::from(to.x) - f64::from(from.x),
        f64::from(to.y) - f64::from(from.y),
    )
}

impl World<'_> {
    pub(super) fn spell_wall(&self, p: Point) -> bool {
        // An open frame lets a spell through, and a closed window stops it.
        let vehicle = if self.exact_spells() {
            self.vehicle_obstacle(p)
        } else {
            self.vehicle_opaque(p)
        };
        vehicle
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

    /// Use the original impact geometry before advancing through cast time.
    /// The completed field then receives its full lifetime, even for sparks.
    pub(super) fn spell_field(
        &mut self,
        spell: &Spell,
        cast: SpellPreview,
        exact: Option<&[Point]>,
    ) -> Option<(FieldKind, FieldCells)> {
        let rules = spell.rules.as_ref()?;
        let kind = rules.field_kind()?;
        if let Some(tiles) = exact {
            let rng = &mut self.magic.as_mut().expect("learned").rolls;
            let cells = tiles
                .iter()
                .filter_map(|&p| Some((p, rules.field_roll(cast.level, rng)?)))
                .collect();
            return Some((kind, cells));
        }
        let (center, extent) = match rules.shape {
            SpellShape::Blast | SpellShape::Projectile => (cast.impact, cast.radius),
            SpellShape::Cone => (self.player, cast.range.saturating_add(1)),
            SpellShape::Line => (self.player, cast.range.saturating_add(cast.radius)),
        };
        let mut cells = Vec::new();
        for point in self.nearby_squares(center, extent) {
            if self.spell_hits(spell, cast, point) {
                let rng = &mut self.magic.as_mut().expect("learned").rolls;
                if let Some(intensity) = rules.field_roll(cast.level, rng) {
                    cells.push((point, intensity));
                }
            }
        }
        Some((kind, cells))
    }

    /// Include each visible hostile once even if several child blasts could hit.
    fn chain_hits(&self, spell: &Spell, cast: SpellPreview, p: Point) -> bool {
        if matches!(spell.effect, Some(crate::SpellEffect::Attack(_)))
            && spell.targets.contains("hostile")
            && self.spell_hits(spell, cast, p)
        {
            return true;
        }
        spell.rules.as_ref().is_some_and(|r| {
            r.followups.iter().any(|step| {
                let child = self.map.catalog().spell(&step.id).expect("validated child");
                let level = step.level(cast.level, child);
                let target = if step.hit_self {
                    self.player
                } else {
                    cast.target
                };
                let area = SpellPreview {
                    level,
                    target,
                    range: child.range(level),
                    radius: child.radius(level),
                    impact: if child.projectile {
                        self.spell_impact(target)
                    } else {
                        target
                    },
                    ..cast
                };
                self.chain_hits(child, area, p)
            })
        })
    }

    /// A preview only counts visible hostiles, including for shots whose
    /// blast reaches unobserved tiles.
    pub fn spell_targets(&self, id: &str, target: Point) -> anyhow::Result<Vec<Point>> {
        let cast = self.preview_spell(id, target)?;
        let spell = self.spell(id).expect("known spell");
        if spell.flags.contains("RANDOM_TARGET") {
            return Ok(self.seeker_targets(spell, cast.level));
        }
        if matches!(
            spell.effect,
            Some(crate::SpellEffect::Push | crate::SpellEffect::Swap)
        ) {
            return Ok(self
                .spell_enemy(target)
                .then_some(target)
                .into_iter()
                .collect());
        }
        if self.exact_spells() {
            return Ok(self.spell_reach(id, target)?.foes);
        }
        if !matches!(spell.effect, Some(crate::SpellEffect::Attack(_))) {
            return Ok(vec![]);
        }
        Ok(self
            .zombies
            .iter()
            .filter(|m| {
                m.attitude(self.player) == crate::MonsterAttitude::Attack
                    && self.can_see(m.position)
                    && if self.map.catalog().extended_spells() {
                        self.chain_hits(spell, cast, m.position)
                    } else {
                        self.spell_hits(spell, cast, m.position)
                    }
            })
            .map(|m| m.position)
            .collect())
    }
}
