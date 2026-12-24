//! Exact wear. BN keeps item damage in thousandths and CRT in whole
//! increments, so an item holds the nearest increment in its batch and the
//! rest in [`NativeItemState::wear`](crate::character::NativeItemState::wear): exact = `damage * 1000 + wear`.
//!
//! The record belongs to the physical id, so a magazine keeps its wear when
//! it leaves a gun and a vessel keeps it when its liquid is gone. Damage
//! and repair move the exact value by whole increments and split it again.
use super::World;

const STEP: i64 = 1000;

/// The whole increment and the thousandths beyond it for a BN damage of
/// `thousandths`. The increment keeps the damage tier that BN shows, then
/// lies nearest the value, and a tiny nick is never undamaged.
pub(in crate::world) fn split_wear(thousandths: u32, max: u32) -> (u32, i16) {
    if thousandths == 0 || max == 0 {
        return (thousandths.div_ceil(1000), 0);
    }
    let limit = max.saturating_mul(1000);
    let n = thousandths.min(limit);
    let level = (3 * u64::from(n - 1) / u64::from((limit - 1).max(1)) + 1) as u8;
    let (low, high) = ((n / 1000).max(1), n.div_ceil(1000));
    let units = [low, high]
        .into_iter()
        .min_by_key(|&units| {
            (
                crate::catalog::damage_level(units, max).abs_diff(level),
                (units * 1000).abs_diff(n),
            )
        })
        .unwrap_or(low);
    (units, (i64::from(n) - i64::from(units) * STEP) as i16)
}

/// Whether `wear` thousandths beyond `damage` increments stay inside what an
/// item with at most `max` increments can have.
pub(in crate::world) fn wear_fits(damage: u32, wear: i16, max: u32) -> bool {
    let exact = i64::from(damage) * STEP + i64::from(wear);
    wear == 0 || (damage > 0 && (1..=i64::from(max) * STEP).contains(&exact))
}

impl World<'_> {
    /// The thousandths of an item beyond its whole increments.
    pub(in crate::world) fn wear_offset(&self, id: u64) -> i64 {
        self.item_state(id).map_or(0, |s| i64::from(s.wear))
    }

    /// BN thousandths of damage of one item.
    pub fn exact_wear(&self, id: u64) -> Option<u32> {
        let ammo = &self.items.ammo;
        let damage = match self.items.batch(id) {
            Some((_, batch)) => batch.damage,
            // A magazine in a gun is not in the item tables.
            None => ammo.installed.values().find(|p| p.id == id)?.batch.damage,
        };
        let exact = i64::from(damage) * STEP + self.wear_offset(id);
        u32::try_from(exact).ok()
    }

    /// Whether the thousandths of this item fit its damage and limit.
    pub(in crate::world) fn wear_consistent(&self, id: u64) -> bool {
        self.items.batch(id).map_or(true, |(_, batch)| {
            let wear = self.item_state(id).map_or(0, |s| s.wear);
            wear_fits(batch.damage, wear, self.damage_limit(batch.kind))
        })
    }

    /// Move the damage of one copy to `units` whole increments and keep the
    /// thousandths that it has. Zero repairs it completely.
    pub(in crate::world) fn set_wear_units(&mut self, id: u64, units: u32) {
        let (kind, before) = {
            let batch = self.items.isolate(id);
            (batch.kind, batch.damage)
        };
        let offset = self.wear_offset(id);
        if offset == 0 {
            self.items.isolate(id).damage = units;
            return;
        }
        let exact =
            i64::from(before) * STEP + offset + (i64::from(units) - i64::from(before)) * STEP;
        let max = self.damage_limit(kind);
        let exact = if units == 0 {
            0
        } else {
            exact.clamp(0, i64::from(max) * STEP)
        };
        let (damage, wear) = split_wear(exact as u32, max);
        self.items.isolate(id).damage = damage;
        self.store_wear(id, wear);
    }

    fn store_wear(&mut self, id: u64, wear: i16) {
        let mut state = self.item_state(id).cloned().unwrap_or_default();
        state.wear = wear;
        match state.nonempty() {
            Some(state) => self.items.native.insert(id, state),
            None => self.items.native.remove(id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What: the whole increment and the rest of a BN damage.
    /// Why: damage and repair start from the exact value, so the pair must add up.
    /// How: split values around a step and at both ends of a four step item.
    #[test]
    fn a_split_keeps_every_thousandth() {
        for n in [1, 500, 999, 1000, 1234, 1750, 2500, 3999, 4000] {
            let (units, rest) = split_wear(n, 4);
            assert_eq!(i64::from(units) * 1000 + i64::from(rest), i64::from(n));
            assert!(rest.unsigned_abs() < 1000);
            assert!(wear_fits(units, rest, 4), "{n}");
        }
        assert_eq!(split_wear(0, 4), (0, 0));
        assert_eq!(split_wear(3000, 4), (3, 0));
        assert_eq!(split_wear(1, 4), (1, -999));
    }

    /// What: which pairs an item can hold.
    /// Why: a checkpoint with a remainder and no damage, or one beyond the
    /// limit, must be refused.
    /// How: try the border cases.
    #[test]
    fn a_remainder_needs_damage_below_the_limit() {
        assert!(wear_fits(0, 0, 4) && wear_fits(4, 0, 4));
        assert!(!wear_fits(0, 100, 4) && !wear_fits(4, 1, 4));
        assert!(wear_fits(4, -1, 4) && !wear_fits(1, -1000, 4));
    }
}
