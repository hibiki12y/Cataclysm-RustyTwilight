//! What a projectile does to one square that it meets, after BN `map::shoot`,
//! and the squares its line runs over. Creatures are the business of the two
//! flights, this module takes the vehicle, the furniture, the terrain and the
//! web of a square.

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::{
    catalog::{Cover, Energy, FlightTags, Tire},
    random::Random,
    world::{settlement::smash::Layer, vehicles::PartShot, World},
    Bash, DamageReport, DamageType, Definition, FieldKind, Point,
};

/// What a shot struck.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum CoverKind {
    Terrain,
    Furniture,
    Vehicle,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum CoverEffect {
    /// A round that penetrates nothing met it.
    Struck,
    /// Nothing flew on.
    Stopped,
    /// The shot went through, with less.
    Pierced,
    /// It broke.
    Broken,
}

/// The piece of cover that the news of a shot is about.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CoverHit {
    pub at: Point,
    pub kind: CoverKind,
    /// The tile or vehicle part before anything broke.
    pub id: String,
    pub effect: CoverEffect,
}

impl CoverHit {
    pub(in crate::world) fn ends_shot(&self) -> bool {
        matches!(self.effect, CoverEffect::Struck | CoverEffect::Stopped)
    }

    /// Keep the hit that stopped the shot, else the last one.
    pub(in crate::world) fn keep(best: &mut Option<Self>, next: Option<Self>) {
        if next.is_some() && !best.as_ref().is_some_and(Self::ends_shot) {
            *best = next;
        }
    }
}

/// One layer of a square as a projectile meets it.
pub(super) struct Meeting<'a> {
    pub cover: &'a Cover,
    /// The square is the end point of the shot.
    pub aimed: bool,
    /// The shooter is at most one square away.
    pub close: bool,
    pub tags: FlightTags,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Verdict {
    /// The shot flew over and nothing changed.
    Over,
    /// A round that penetrates nothing: the layer takes an ordinary blow.
    Struck,
    /// A laser lost damage in it.
    Scorched,
    Held {
        broken: bool,
    },
    Through {
        broken: bool,
        felt: bool,
    },
}

/// BN `map::shoot` for one layer with `bash.ranged`. The draws are, in this
/// order, the destroy roll, the chance to fly over and the reduction.
pub(super) fn meet(
    m: &Meeting<'_>,
    dam: &mut f32,
    pen: &mut f32,
    armor: f32,
    rolls: &mut Random,
) -> Verdict {
    let destroy = if m.close {
        f64::from(*dam) * if m.tags.shot { 7.5 } else { 1.5 }
    } else {
        f64::from(*dam) * (0.9 + 0.2 * rolls.uniform())
    };
    if !m.aimed {
        let meets = rolls.below(100) < u64::from(m.cover.block_percent);
        if !meets || m.cover.block_percent < 100 && m.close {
            return Verdict::Over;
        }
    }
    if m.tags.stops {
        return Verdict::Struck;
    }
    let mut draw =
        |[low, high]: [u16; 2]| f32::from(low) + rolls.below(1 + u64::from(high - low)) as f32;
    if let Some(laser) = m.cover.laser.filter(|_| m.tags.laser) {
        *dam -= ((draw(laser) - *pen) * armor).max(0.0);
        return Verdict::Scorched;
    }
    let take = draw(m.cover.reduction);
    *dam = (*dam - (take - *pen).max(0.0) * armor).max(0.0);
    *pen = (*pen - take).max(0.0);
    let felt = m.cover.reduction[0] > 0;
    let broken = felt && destroy > f64::from(m.cover.threshold);
    if *dam <= 0.0 {
        Verdict::Held { broken }
    } else {
        Verdict::Through { broken, felt }
    }
}

/// The squares of a shot from `origin` through `aim`, continued along the
/// same line up to `range` when `extend` is set. Computing a new endpoint
/// from a circular radius could turn a square-distance shot back toward the
/// shooter or bend it at the map edge.
pub(in crate::world) fn line_beyond(
    world: &World<'_>,
    origin: Point,
    aim: Point,
    range: u16,
    extend: bool,
) -> Vec<Point> {
    let mut path: Vec<_> = origin.line_to(aim).collect();
    if !extend {
        return path;
    }
    let dx = aim.x as i32 - origin.x as i32;
    let dy = aim.y as i32 - origin.y as i32;
    let mut repetition = 1;
    'ray: while path.len() < usize::from(range) {
        for p in origin.line_to(aim) {
            let x = i32::from(p.x) + dx * repetition;
            let y = i32::from(p.y) + dy * repetition;
            if !(0..i32::from(world.map.width())).contains(&x)
                || !(0..i32::from(world.map.height())).contains(&y)
            {
                break 'ray;
            }
            let q = Point {
                x: x as u16,
                y: y as u16,
            };
            if world.distance_to(origin, q) > range {
                break 'ray;
            }
            path.push(q);
        }
        repetition += 1;
    }
    path
}

/// How many squares of its line a shot may still fly.
pub(in crate::world) struct Reach {
    /// The squares of the line and the shooter's own one.
    limit: usize,
    tire: Tire,
}

impl Reach {
    pub fn new(squares: usize, tire: Tire) -> Self {
        Self {
            limit: squares + 1,
            tire,
        }
    }

    /// Whether the square with this index from 0 is still within reach.
    pub fn covers(&self, index: usize) -> bool {
        index + 1 < self.limit
    }

    /// An obstacle or a body took something from the shot.
    pub fn tired(&mut self, energy: &mut Energy) {
        self.limit = self.tire.range(self.limit);
        energy.tired(self.tire);
    }
}

/// What a body let through, for the next square. Both numbers are taken
/// after the grade of the hit.
#[derive(Clone, Copy, Debug)]
pub(in crate::world) struct Passed {
    /// The damage that arrived at the armor.
    pub before: u32,
    /// What the armor let through, not cut to the health.
    pub passed: u32,
}

impl Passed {
    pub fn of(rows: &[DamageReport]) -> Self {
        Self {
            before: rows.iter().map(|row| u32::from(row.raw)).sum(),
            passed: rows
                .iter()
                .map(|row| u32::from(row.raw.saturating_sub(row.blocked)))
                .sum(),
        }
    }
}

/// What one square did to a shot.
#[derive(Default)]
pub(in crate::world) struct Met {
    pub cover: Option<CoverHit>,
    pub part: Option<PartShot>,
}

fn effect(verdict: Verdict) -> Option<CoverEffect> {
    match verdict {
        Verdict::Over | Verdict::Scorched => None,
        Verdict::Struck => Some(CoverEffect::Struck),
        Verdict::Held { broken: true } | Verdict::Through { broken: true, .. } => {
            Some(CoverEffect::Broken)
        }
        Verdict::Held { .. } => Some(CoverEffect::Stopped),
        Verdict::Through { felt, .. } => felt.then_some(CoverEffect::Pierced),
    }
}

impl<'a> World<'a> {
    /// The force and results of a tile: from the cover rules on as BN
    /// inherits them.
    pub(in crate::world) fn bash_rule(&self, def: &'a Definition) -> Option<&'a Bash> {
        if self.in_wave(crate::world::gates::COMBAT_COVER_DAMAGE) {
            def.site.whole.bash.as_ref()
        } else {
            def.site.bash.as_ref()
        }
    }

    /// The name of what a shot struck, as the data gives it.
    pub fn cover_name(&self, hit: &CoverHit) -> Option<&str> {
        let data = self.map.catalog();
        match hit.kind {
            CoverKind::Terrain => data.terrain(&hit.id).map(|d| d.name.as_str()),
            CoverKind::Furniture => data.furniture(&hit.id).map(|d| d.name.as_str()),
            CoverKind::Vehicle => {
                let item = self.vehicle_part_item(&hit.id)?;
                data.item_definition(item).map(|d| d.name.as_str())
            }
        }
    }

    /// The hash of the cover rules, for the binding of a checkpoint. `None`
    /// in a game without them, and with settlement rules, which carry the
    /// hash themselves.
    pub fn cover_rules(&self) -> Result<Option<u64>> {
        (self.in_wave(crate::world::gates::COMBAT_COVER_DAMAGE) && !self.settlement_enabled())
            .then(|| self.map.catalog().cover_hash(0))
            .transpose()
    }

    /// Whether nothing moves through this square, BN `map::impassable` for a
    /// shot. Open air is not solid.
    pub(in crate::world) fn shot_solid(&self, p: Point) -> bool {
        self.map
            .resident(p)
            .map_or(true, |c| c.move_cost().is_none())
            || self.vehicle_obstacle(p)
            || self.field_at(p, FieldKind::Foamcrete) == 1
    }

    /// Solid and opaque: without cover values such a square ends every shot.
    pub(in crate::world) fn shot_walled(&self, p: Point) -> bool {
        self.shot_solid(p)
            && (self.vehicle_opaque(p)
                || self.field_at(p, FieldKind::Foamcrete) == 1
                || self.map.resident(p).map_or(true, |c| {
                    !c.terrain.flags.contains("TRANSPARENT")
                        || c.furniture
                            .is_some_and(|f| !f.flags.contains("TRANSPARENT"))
                }))
    }

    /// A square that a shot can always only stop at: no roll helps.
    pub(in crate::world) fn shot_wall_for_sure(&self, p: Point) -> bool {
        self.shot_walled(p)
            && !self.vehicle_obstacle(p)
            && self.map.resident(p).map_or(true, |c| {
                c.terrain.site.whole.cover.is_none()
                    && (!c.terrain.flags.contains("TRANSPARENT")
                        || c.furniture.is_some_and(|f| f.site.whole.cover.is_none()))
            })
    }

    /// Whether something on the square can take part of a shot.
    pub(in crate::world) fn shot_cover(&self, p: Point) -> bool {
        let takes = |d: &Definition| {
            d.site
                .whole
                .cover
                .as_ref()
                .is_some_and(|c| c.reduction[1] > 0)
        };
        self.vehicle_obstacle(p)
            || self
                .map
                .resident(p)
                .is_some_and(|c| takes(c.terrain) || c.furniture.is_some_and(takes))
    }

    /// A thin obstacle does not end the line of a shot that has nothing
    /// left, BN THIN_OBSTACLE on the terrain or the furniture.
    pub(in crate::world) fn shot_thin(&self, p: Point) -> bool {
        self.map.resident(p).is_some_and(|c| {
            c.terrain.flags.contains("THIN_OBSTACLE")
                || c.furniture
                    .is_some_and(|f| f.flags.contains("THIN_OBSTACLE"))
        })
    }

    /// The one place where a shot touches a square with an alarm, BN's
    /// ALARMED flag. Filled by the alarm package.
    pub(in crate::world) fn alarm_struck(&mut self, _p: Point) {
        #[cfg(test)]
        tests::ALARMS.with(|a| a.borrow_mut().push(_p));
    }

    /// A shot that carries fire has met flammable cover. Filled by the
    /// package of burning ammunition.
    fn cover_lit(&mut self, _p: Point) {}

    /// BN `map::shoot`: what one square takes from the shot, and what breaks.
    /// `from` is the square of the shooter and `aimed` is set for the end
    /// point of a shot that damages what it aims at.
    pub(in crate::world) fn shoot_square(
        &mut self,
        from: Point,
        p: Point,
        energy: &mut Energy,
        aimed: bool,
        rolls: &mut Random,
    ) -> Met {
        let mut met = Met::default();
        let (start, start_pen) = (energy.total(), energy.penetration());
        if start < 0.0 {
            return met;
        }
        self.alarm_struck(p);
        let (mut dam, mut pen) = (start, start_pen);
        let tags = energy.tags;
        let hot = tags.incendiary || energy.heat();
        let physical = energy.physical();
        if self.vehicle_at(p).is_some() {
            dam = dam.trunc();
            let kind = if hot {
                DamageType::Heat
            } else {
                DamageType::Stab
            };
            let amount = dam as u16;
            if let Some(shot) = self.shoot_vehicle(p, amount, kind, aimed, rolls) {
                dam = f32::from(shot.left);
                // A part that took nothing and let everything pass is no news.
                let effect = if shot.broken {
                    Some(CoverEffect::Broken)
                } else if shot.left == 0 {
                    Some(CoverEffect::Stopped)
                } else {
                    (shot.left < amount || shot.lost > 0).then_some(CoverEffect::Pierced)
                };
                met.cover = effect.map(|effect| CoverHit {
                    at: p,
                    kind: CoverKind::Vehicle,
                    id: shot.id.clone(),
                    effect,
                });
                met.part = Some(shot);
            }
        }
        let close = self.distance_to(from, p) <= 1;
        for layer in [Layer::Furniture, Layer::Terrain] {
            let Some(cell) = self.map.resident(p) else {
                break;
            };
            let def = match layer {
                Layer::Furniture => match cell.furniture {
                    Some(f) => f,
                    None => continue,
                },
                Layer::Terrain => cell.terrain,
            };
            let kind = match layer {
                Layer::Furniture => CoverKind::Furniture,
                Layer::Terrain => CoverKind::Terrain,
            };
            let hit = |effect| CoverHit {
                at: p,
                kind,
                id: def.id.clone(),
                effect,
            };
            let Some(cover) = def.site.whole.cover.as_ref() else {
                if matches!(layer, Layer::Terrain) && self.shot_walled(p) {
                    let behind_part = self.vehicle_opaque(p);
                    // The blow lands on the furniture first, and opaque
                    // furniture is the obstacle even over an ordinary floor.
                    let struck = cell.furniture.filter(|f| {
                        self.bash_rule(f).is_some() || !f.flags.contains("TRANSPARENT")
                    });
                    let found = match struck {
                        Some(f) => CoverHit {
                            at: p,
                            kind: CoverKind::Furniture,
                            id: f.id.clone(),
                            effect: CoverEffect::Stopped,
                        },
                        None => hit(CoverEffect::Stopped),
                    };
                    let broke = self.shot_bash(p, dam as u16, rolls);
                    dam = 0.0;
                    let found = match &met.part {
                        Some(part) if behind_part => CoverHit {
                            at: p,
                            kind: CoverKind::Vehicle,
                            id: part.id.clone(),
                            effect: if part.broken {
                                CoverEffect::Broken
                            } else {
                                CoverEffect::Stopped
                            },
                        },
                        _ if broke => CoverHit {
                            effect: CoverEffect::Broken,
                            ..found
                        },
                        _ => found,
                    };
                    CoverHit::keep(&mut met.cover, Some(found));
                }
                continue;
            };
            let meeting = Meeting {
                cover,
                aimed,
                close,
                tags,
            };
            let mut verdict = meet(&meeting, &mut dam, &mut pen, energy.armor(), rolls);
            // Cover that cannot break here stands, and the news says so.
            if let Verdict::Held { broken } | Verdict::Through { broken, .. } = &mut verdict {
                if *broken {
                    *broken = self.shatter(p, layer, rolls).unwrap_or(false);
                }
            }
            CoverHit::keep(&mut met.cover, effect(verdict).map(hit));
            match verdict {
                Verdict::Struck => {
                    if physical {
                        self.shot_bash(p, dam as u16, rolls);
                    }
                    dam = 0.0;
                }
                Verdict::Held { .. } | Verdict::Through { .. } => {
                    if cover.flammable && hot {
                        self.cover_lit(p);
                    }
                }
                Verdict::Over | Verdict::Scorched => {}
            }
        }
        // The fields of burning ammunition and its trails come here.
        let web = self.field_at(p, FieldKind::Web);
        if web > 0 && !hot && dam > f32::from(5 + 5 * u16::from(web)) {
            let chance = u64::from(5_u8.saturating_sub(web).max(1));
            if rolls.below(chance) == 0 {
                dam -= 1.0 + rolls.below(2 + 2 * u64::from(web)) as f32;
                self.tear_web(p);
            }
        }
        energy.weaken(start, start_pen, dam, pen);
        met
    }
}

#[cfg(test)]
mod tests;
