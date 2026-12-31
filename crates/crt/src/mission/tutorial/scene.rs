//! What the goals of a chapter can ask about a game.
use crt_core::{AttackSource, Combatant, HitResult, ItemInstance, Needs, Point, World};

use super::Spot;
use crate::controls::Session;

const TILE: i32 = 24;

/// A game as the goals see it: squares count from the corner of the tile
/// where the chapter starts, whatever part of the world is on the screen.
pub(crate) struct Scene<'s, 'a> {
    pub game: &'s Session<'a>,
    corner: Spot,
}

impl<'s, 'a> Scene<'s, 'a> {
    pub(crate) fn new(game: &'s Session<'a>) -> Self {
        let [x, y, z] = game.mission.world.scenario_origin().unwrap_or_default();
        Self {
            game,
            corner: [x * TILE, y * TILE, z],
        }
    }

    pub(crate) fn world(&self) -> &'s World<'a> {
        &self.game.mission.world
    }

    pub(crate) fn spot(&self, at: Point) -> Option<Spot> {
        let [x, y, z] = self.world().map().absolute_position(at)?;
        let [cx, cy, cz] = self.corner;
        Some([x - cx, y - cy, z - cz])
    }

    /// The square on the current map, if that floor is on it.
    pub(crate) fn point(&self, [x, y, z]: Spot) -> Option<Point> {
        let [ox, oy, oz] = self.spot(Point { x: 0, y: 0 })?;
        let at = Point {
            x: u16::try_from(x - ox).ok()?,
            y: u16::try_from(y - oy).ok()?,
        };
        (z == oz && self.world().map().at(at).is_some()).then_some(at)
    }

    pub(crate) fn here(&self) -> Spot {
        self.spot(self.world().player()).unwrap_or_default()
    }

    /// Whether the survivor stands in a rectangle, edges included.
    pub(crate) fn within(&self, [x0, y0]: [i32; 2], [x1, y1]: [i32; 2], floor: i32) -> bool {
        let [x, y, z] = self.here();
        (x0..=x1).contains(&x) && (y0..=y1).contains(&y) && z == floor
    }

    pub(crate) fn near(&self, [x, y, z]: Spot, reach: i32) -> bool {
        let [hx, hy, hz] = self.here();
        z == hz && (x - hx).abs().max((y - hy).abs()) <= reach
    }

    pub(crate) fn terrain(&self, at: Spot) -> Option<&'s str> {
        let cell = self.world().map().at(self.point(at)?)?;
        Some(cell.terrain.id.as_str())
    }

    /// The square under the cursor of the look screen.
    pub(crate) fn looks_at(&self) -> Option<Spot> {
        self.spot(self.game.look_cursor()?.at)
    }

    /// An item of this type, or a vessel that holds it.
    pub(crate) fn is(&self, item: &ItemInstance, id: &str) -> bool {
        let world = self.world();
        let named = |kind| world.item_id(kind) == id;
        named(item.kind)
            || world.contents(item.id).is_some_and(|i| named(i.kind))
            || world.nested(item.id).any(|i| named(i.kind))
    }

    /// An item of this type on the ground, or among the carried things.
    #[cfg(test)]
    pub(crate) fn find(&self, id: &str, lying: bool) -> Option<u64> {
        let mut items = self.world().instances();
        let item = items.find(|it| it.position.is_some() == lying && self.is(it, id));
        item.map(|item| item.id)
    }

    /// How many units of a type the survivor has on them.
    pub(crate) fn carried(&self, id: &str) -> u32 {
        let items = self.world().instances();
        items
            .filter(|it| it.position.is_none() && self.is(it, id))
            .map(|it| u32::from(it.count))
            .sum()
    }

    pub(crate) fn wears(&self, id: &str) -> bool {
        let world = self.world();
        let mut worn = world.worn_armor_ids();
        worn.any(|worn| {
            let item = world.instance(worn);
            item.is_some_and(|it| world.item_id(it.kind) == id)
        })
    }

    pub(crate) fn wields(&self, id: &str) -> bool {
        let world = self.world();
        world.weapon().is_some_and(|kind| world.item_id(kind) == id)
    }

    pub(crate) fn wields_any(&self) -> bool {
        self.world().weapon().is_some()
    }

    pub(crate) fn stamina_full(&self) -> bool {
        let world = self.world();
        world
            .survivor()
            .is_some_and(|s| s.stamina >= world.stamina_max())
    }

    /// Whether the last action landed a firearm (non-thrown) projectile hit.
    pub(crate) fn shot_hit(&self) -> bool {
        let world = self.world();
        world
            .ranged_report()
            .is_some_and(|report| report.thrown.is_none())
            && world.combat_report().is_some_and(|report| {
                report.attacks.iter().any(|attack| {
                    attack.source == AttackSource::Projectile
                        && attack.attacker == Combatant::Player
                        && matches!(attack.result, HitResult::Hit | HitResult::Critical)
                })
            })
    }

    pub(crate) fn loaded_rounds(&self) -> u32 {
        self.world().wielded_ranged().map_or(0, |r| r.rounds.into())
    }

    /// Whether the last action threw an item of type `id` that landed at `x >= min_x`.
    pub(crate) fn thrown_beyond(&self, id: &str, min_x: i32) -> bool {
        let Some(report) = self.world().ranged_report() else {
            return false;
        };
        report.thrown.is_some()
            && report.projectile == id
            && self.spot(report.impact).is_some_and(|[x, _, _]| x >= min_x)
    }

    /// Whether the survivor controls a vehicle that has reached `min_x`.
    pub(crate) fn boarded_vehicle_beyond(&self, min_x: i32) -> bool {
        self.world()
            .boarded_vehicle()
            .and_then(|v| self.spot(v.origin))
            .is_some_and(|[x, _, _]| x >= min_x)
    }

    pub(crate) fn carried_or_lying(&self, id: &str) -> bool {
        self.carried(id) > 0 || self.lying(id).is_some()
    }

    pub(crate) fn boarded_engine_on(&self) -> bool {
        self.world().boarded_vehicle().is_some_and(|v| v.engine_on)
    }

    pub(crate) fn all_vehicles_stopped(&self) -> bool {
        self.world().vehicles().all(|v| v.speed == 0)
    }

    pub(crate) fn needs(&self) -> Option<&'s Needs> {
        self.world().needs()
    }

    /// Whether a painkiller is active or already numbing pain (BN `took_painkiller`).
    pub(crate) fn painkilled(&self) -> bool {
        let symptoms = self.needs().and_then(|n| n.effect_symptoms);
        symptoms.is_some_and(|s| s.painkiller > 0)
            || ["pkill1", "pkill2", "pkill3", "pkill_l"]
                .into_iter()
                .any(|id| self.world().native_modifier_active(id))
    }

    /// Where an item of this type lies.
    pub(crate) fn lying(&self, id: &str) -> Option<Spot> {
        let mut items = self.world().instances();
        let item = items.find(|it| it.position.is_some() && self.is(it, id))?;
        self.spot(item.position?)
    }
}
