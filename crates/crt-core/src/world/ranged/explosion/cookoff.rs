//! What a special round does when a blast sets it off, apart from its
//! explosions: BN `apply_ammo_effects` lays the fields of the round, flashes
//! and pulses on the square. Fire sets nothing off.

use crate::{world::gates, Flash, Item, Point, PulseRadii, World};

impl World<'_> {
    /// The effects of one special cook off of `kind` at `at`. BN applies them
    /// once, however many rounds are gone.
    pub(super) fn cookoff_effects(&mut self, kind: Item, at: Point) {
        if !self.in_wave(gates::W_COOKOFF) {
            return;
        }
        let Some(traits) = self.map.catalog().blast_traits(kind) else {
            return;
        };
        let special = &traits.cookoff.special;
        let (flash, emp) = (special.flash, special.emp);
        let fields = special.fields.clone();
        self.lay_ammo_fields(&[], at, &fields);
        let now = self.elapsed_moves;
        if flash {
            let flash = Flash {
                spares_survivor: false,
            };
            self.flashbang(at, flash, u64::from(at.x) << 16 | u64::from(at.y), now);
        }
        if emp && self.robot_pulses_enabled() {
            let radii = PulseRadii {
                emp: Some(0),
                scrambler: None,
            };
            self.apply_pulses(at, radii, now, false);
        }
    }
}

#[cfg(test)]
mod tests;
