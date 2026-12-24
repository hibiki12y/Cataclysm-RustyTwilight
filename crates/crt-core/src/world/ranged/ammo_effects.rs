//! The fields that a round lays on its way and where it lands, BN
//! `apply_ammo_trail_effects` and `apply_ammo_effects`.

use crate::{
    catalog::{AmmoFields, Spread},
    world::gates,
    Point, World,
};

impl World<'_> {
    /// Lay the trail along the squares that a round crossed before the last
    /// one, and the landing fields where it came down.
    pub(super) fn lay_ammo_fields(&mut self, path: &[Point], landing: Point, fields: &AmmoFields) {
        if fields.is_empty()
            || self.environment.is_none()
            || !self.in_wave(gates::COMBAT_BURNING_AMMO)
        {
            return;
        }
        for &p in path.iter().filter(|&&p| p != landing) {
            for spread in &fields.trail {
                self.spread_field(landing, p, spread);
            }
        }
        for spread in &fields.landing {
            let r = i32::from(spread.radius);
            let (x, y) = (i32::from(landing.x), i32::from(landing.y));
            for (dx, dy) in (-r..=r).flat_map(|dx| (-r..=r).map(move |dy| (dx, dy))) {
                let (Ok(px), Ok(py)) = (u16::try_from(x + dx), u16::try_from(y + dy)) else {
                    continue;
                };
                self.spread_field(landing, Point { x: px, y: py }, spread);
            }
        }
    }

    fn spread_field(&mut self, from: Point, p: Point, spread: &Spread) {
        let Some(cell) = self.map.at(p) else {
            return;
        };
        if spread.passable && cell.move_cost().is_none() || spread.sees && !self.sees(from, p) {
            return;
        }
        let mut rolls = self.ranged_state().rolls;
        let lay = spread.chance >= 100 || rolls.below(100) < u64::from(spread.chance);
        let span = u64::from(spread.max - spread.min) + 1;
        let intensity = spread.min + rolls.below(span) as u8;
        self.ranged_state().rolls = rolls;
        let highest = self.map.catalog().field_levels(spread.kind);
        if lay && highest > 0 {
            self.place_field_area(spread.kind, vec![(p, intensity.clamp(1, highest))]);
        }
    }
}
