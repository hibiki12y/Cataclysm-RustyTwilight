//! The numbers of item::process_tool, without a world.

/// The power rule of a type.
#[derive(Clone, Copy, Debug)]
pub(in crate::world) struct Drain {
    pub turns_per_charge: u32,
    /// Milliwatts. A charge is one million milliwatt-seconds.
    pub power_draw: u32,
    /// BN charges_per_use, the cost of a period.
    pub per_use: u32,
}

const CHARGE: u64 = 1_000_000;

impl Drain {
    /// The charges that fall due in `seconds`, and the new remainder: turns
    /// for `turns_per_charge`, else milliwatt-seconds. BN draws the latter at
    /// random on every turn. CRT adds them up, with the same mean.
    #[allow(clippy::manual_checked_ops)] // zero means another rule
    pub(in crate::world) fn due(&self, used: u32, seconds: u64) -> (u64, u32) {
        let period = u64::from(self.turns_per_charge);
        if period > 0 {
            let total = u64::from(used).saturating_add(seconds);
            // BN's test is strict: charge k is due on second k * T + 1.
            let steps = total.saturating_sub(1) / period;
            let cost = u64::from(self.per_use.max(1));
            return (steps.saturating_mul(cost), (total - steps * period) as u32);
        }
        if self.power_draw == 0 {
            return (0, used);
        }
        let total = u64::from(used).saturating_add(u64::from(self.power_draw) * seconds);
        (total / CHARGE, (total % CHARGE) as u32)
    }

    /// The second, counted from now, on which a tool with `level` charges goes
    /// out. None if it never does.
    pub(in crate::world) fn lasts(&self, used: u32, level: u32) -> Option<u64> {
        if level == 0 && self.per_use > 0 {
            return Some(1);
        }
        let period = u64::from(self.turns_per_charge);
        if period > 0 {
            let steps = u64::from(level).div_ceil(u64::from(self.per_use.max(1)));
            let second = steps.max(1) * period + 1;
            return Some(second.saturating_sub(u64::from(used)).max(1));
        }
        if self.power_draw == 0 {
            return None;
        }
        let need = u64::from(level.max(1)) * CHARGE;
        let left = need.saturating_sub(u64::from(used));
        Some(left.div_ceil(u64::from(self.power_draw)).max(1))
    }
}

/// BN item::getlight_emit: a `CHARGEDIM` tool fades below a fifth of its charge.
pub(in crate::world) fn brightness(light: u16, dims: bool, level: u32, capacity: u32) -> u16 {
    if dims && capacity > 0 && level < capacity / 5 {
        let faded = u64::from(light) * u64::from(level) * 5 / u64::from(capacity);
        return faded as u16;
    }
    light
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drain(turns_per_charge: u32, power_draw: u32, per_use: u32) -> Drain {
        Drain {
            turns_per_charge,
            power_draw,
            per_use,
        }
    }

    /// The charge of a period is due one second after it ends, as BN's strict
    /// comparison says. Splitting a wait must not change the count.
    #[test]
    fn a_period_ends_one_second_late() {
        let torch = drain(20, 0, 0);
        assert_eq!(torch.due(0, 20), (0, 20));
        assert_eq!(torch.due(0, 21), (1, 1));
        assert_eq!(torch.due(20, 1), (1, 1));
        assert_eq!(torch.due(0, 41), (2, 1));
        // 100 charges: the last one goes on second 100 * 20 + 1.
        assert_eq!(torch.lasts(0, 100), Some(2001));
        assert_eq!(torch.lasts(1, 1), Some(20));
        let armor = drain(18, 0, 5);
        assert_eq!(armor.due(0, 19), (5, 1));
        assert_eq!(armor.lasts(0, 12), Some(3 * 18 + 1));
        assert_eq!(armor.lasts(0, 0), Some(1));
    }

    /// A charge is one million milliwatt-seconds, so 10 W use one charge in
    /// 100 s. The tool stops on the second on which the last charge goes.
    #[test]
    fn a_draw_adds_up_to_whole_charges() {
        let lamp = drain(0, 10_000, 0);
        assert_eq!(lamp.due(0, 99), (0, 990_000));
        assert_eq!(lamp.due(990_000, 1), (1, 0));
        assert_eq!(lamp.lasts(0, 3), Some(300));
        assert_eq!(lamp.lasts(990_000, 1), Some(1));
        assert_eq!(lamp.lasts(0, 0), Some(100));
        assert_eq!(drain(0, 0, 0).lasts(0, 5), None);
        assert_eq!(drain(0, 0, 1).lasts(0, 0), Some(1));
    }

    /// torch_lit has 100 charges and dims below 20: 300 * level * 5 / 100.
    #[test]
    fn a_flame_fades_below_a_fifth() {
        assert_eq!(brightness(300, true, 20, 100), 300);
        assert_eq!(brightness(300, true, 19, 100), 285);
        assert_eq!(brightness(300, true, 1, 100), 15);
        assert_eq!(brightness(300, false, 1, 100), 300);
    }
}
