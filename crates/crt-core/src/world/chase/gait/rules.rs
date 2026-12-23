//! How a monster moves, without a world: its flags and size, the price of a
//! step (BN's monster::calc_movecost), the order of the squares it tries and
//! the choice between them (monster::decide_action).

use crate::{world::items::has_flag, Cell};

/// The flags and size that decide how a monster moves, read once per action.
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::world) struct Gait {
    pub(in crate::world) flies: bool,
    digs: bool,
    pub(in crate::world) can_dig: bool,
    pub(in crate::world) swims: bool,
    pub(in crate::world) submerges: bool,
    climbs: bool,
    underground: bool,
    /// CRT's size penalty: 30 tiny, 15 small, 0 medium, -10 large, -20 huge.
    pub(in crate::world) size: i16,
}

impl Gait {
    /// `flag` answers for the individual.
    pub(in crate::world) fn new(flag: impl Fn(&str) -> bool, size: i16, underground: bool) -> Self {
        let swims = flag("SWIMS");
        let submerges = (flag("NO_BREATHE") || swims || flag("AQUATIC")) && !flag("ELECTRONIC");
        Self {
            flies: flag("FLIES"),
            digs: flag("DIGS"),
            can_dig: flag("CAN_DIG"),
            swims,
            submerges,
            climbs: flag("CLIMBS"),
            // BN's is_underwater is true only for one that can submerge.
            underground: underground && submerges,
            size,
        }
    }

    /// DIGS, or CAN_DIG while underground.
    pub(in crate::world) fn digging(&self) -> bool {
        self.digs || self.can_dig && self.underground
    }

    /// The 150 of a climber or 100 of a flier for a step onto an obstacle.
    /// `open_above` belongs to `to`. None if the step is no crossing.
    pub(in crate::world) fn crossing(&self, to: Cell<'_>, open_above: bool) -> Option<u32> {
        if to.move_cost().is_some() || self.digging() || !has_flag(to, "CLIMBABLE") || !open_above {
            return None;
        }
        if self.flies {
            Some(100)
        } else {
            self.climbs.then_some(150)
        }
    }

    /// calc_movecost and the crossing of move_to. Which squares are closed is
    /// up to the caller. None if BN's price is 0, which refuses the move.
    pub(in crate::world) fn step_cost(
        &self,
        from: Cell<'_>,
        to: Cell<'_>,
        open_above: bool,
    ) -> Option<u32> {
        if let Some(cost) = self.crossing(to, open_above) {
            return Some(cost);
        }
        if self.flies || self.digging() && to.terrain.diggable {
            return Some(100);
        }
        let price = |c: Cell<'_>| {
            if self.swims && has_flag(c, "SWIMMABLE") {
                25
            } else if !self.swims && self.submerges && has_flag(c, "SWIMMABLE") {
                250
            } else if !self.swims && !self.submerges && self.climbs && has_flag(c, "CLIMBABLE") {
                150
            } else {
                50 * u32::from(c.move_cost().unwrap_or(0))
            }
        };
        let cost = (price(from) + price(to)) / if self.swims { 1 } else { 2 };
        (cost > 0).then_some(cost)
    }

    /// The volume of a step, monster::footsteps. Fliers are silent.
    pub(super) fn footstep(&self, loud: bool) -> Option<u8> {
        if self.flies {
            return None;
        }
        let base: i16 = if self.digging() { 60 } else { 50 };
        let size = match self.size {
            30 => -20,
            15 => -10,
            -10 => 10,
            -20 => 20,
            _ => 0,
        };
        Some((base + size + if loud { 10 } else { 0 }) as u8)
    }

    /// Whether a step from the ground ends below the surface of deep water.
    pub(super) fn dives(&self, to: Cell<'_>) -> bool {
        self.submerges
            && !self.flies
            && !self.digging()
            && has_flag(to, "SWIMMABLE")
            && has_flag(to, "DEEP_WATER")
    }

    /// Rough ground and sharp edges hurt walkers above the size of a rat.
    pub(super) fn touches_ground(&self) -> bool {
        self.size != 30 && !self.flies && !self.digging()
    }

    /// One chance in this many that a burrower leaves a dirt mound.
    pub(super) fn mound_chance(&self) -> u64 {
        match self.size {
            30 => 100,
            15 => 30,
            -10 => 3,
            -20 => 1,
            _ => 6,
        }
    }
}

/// What stands on a candidate square.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Choice {
    Closed,
    /// A hostile creature. BN goes straight for it.
    Enemy,
    Free,
    Occupied,
    Door,
    /// The rating of map::bash_rating, 1 to 10.
    Bash(u8),
}

/// map::bash_rating of an obstacle between `min` and `max` strength.
pub(super) fn bash_rating(force: u16, min: u16, max: u16) -> u8 {
    if force < min {
        0
    } else if force >= max {
        10
    } else {
        (10 * u32::from(force - min) / u32::from(max - min)).max(1) as u8
    }
}

/// squares_closer_to as offsets towards the destination, in BN's order.
pub(super) fn closer(d: (i32, i32)) -> Vec<(i32, i32)> {
    let (dx, dy) = d;
    let (sx, sy) = (dx.signum(), dy.signum());
    let mut out = Vec::with_capacity(4);
    match dx.abs().cmp(&dy.abs()) {
        std::cmp::Ordering::Greater => {
            out.extend([(sx, 0), (sx, 1), (sx, -1)]);
            if dy != 0 {
                out.push((0, sy));
            }
        }
        std::cmp::Ordering::Less => {
            out.extend([(0, sy), (1, sy), (-1, sy)]);
            if dx != 0 {
                out.push((sx, 0));
            }
        }
        std::cmp::Ordering::Equal => out.extend([(sx, sy), (sx, 0), (0, sy)]),
    }
    out.retain(|&step| step != (0, 0));
    out
}

fn length(x: i32, y: i32) -> f64 {
    f64::from(x).hypot(f64::from(y))
}

/// The candidate loop of decide_action over offsets from the monster. `d` is
/// the destination and `coin` is drawn only to replace an earlier choice.
pub(super) fn choose(
    options: &[((i32, i32), Choice)],
    d: (i32, i32),
    stumbles: bool,
    routed: bool,
    mut coin: impl FnMut() -> bool,
) -> Option<usize> {
    let mut chosen = None;
    for (i, &((x, y), choice)) in options.iter().enumerate() {
        match choice {
            Choice::Closed => continue,
            Choice::Enemy => return Some(i),
            Choice::Door => {
                chosen = Some(i);
                continue;
            }
            _ => (),
        }
        let bad = matches!(choice, Choice::Occupied) || matches!(choice, Choice::Bash(n) if n < 5);
        if length(d.0, d.1) - length(d.0 - x, d.1 - y) > 0. && (chosen.is_none() || coin()) {
            chosen = Some(i);
            if !stumbles && (!bad || routed) {
                break;
            }
        }
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A digger that only can dig is underground for BN only if it can
    /// submerge. An electronic one, such as the molebot, never can.
    #[test]
    fn an_electronic_monster_is_never_underground() {
        let gait = |flags: &[&str]| Gait::new(|f| flags.contains(&f), 0, true);
        assert!(gait(&["CAN_DIG", "NO_BREATHE"]).digging());
        assert!(!gait(&["CAN_DIG", "NO_BREATHE", "ELECTRONIC"]).digging());
        assert!(!gait(&["CAN_DIG"]).digging());
    }

    /// The candidates of BN's squares_closer_to decide which way a monster
    /// goes round. Check the three shapes of an offset against math/line.cpp.
    #[test]
    fn candidates_come_in_bn_order() {
        assert_eq!(closer((5, 0)), [(1, 0), (1, 1), (1, -1)]);
        assert_eq!(closer((5, 1)), [(1, 0), (1, 1), (1, -1), (0, 1)]);
        assert_eq!(closer((0, -3)), [(0, -1), (1, -1), (-1, -1)]);
        assert_eq!(closer((-3, 3)), [(-1, 1), (-1, 0), (0, 1)]);
    }

    /// A stumbler looks at every candidate and swaps with probability one
    /// half. Run all coin outcomes to get the odds of each square on open
    /// ground; a steady walker always takes the first one.
    #[test]
    fn stumblers_spread_over_the_candidates() {
        let odds = |d: (i32, i32), stumbles| {
            let options: Vec<_> = closer(d).into_iter().map(|p| (p, Choice::Free)).collect();
            let mut counts = vec![0; options.len()];
            for bits in 0..8u32 {
                let mut i = 0;
                let coin = || {
                    i += 1;
                    bits >> (i - 1) & 1 == 1
                };
                counts[choose(&options, d, stumbles, false, coin).unwrap()] += 1;
            }
            counts
        };
        assert_eq!(odds((5, 0), true), [2, 2, 4]);
        assert_eq!(odds((5, 1), true), [1, 1, 2, 4]);
        assert_eq!(odds((3, 3), true), [2, 2, 4]);
        assert_eq!(odds((5, 0), false), [8, 0, 0]);
    }

    /// Another creature or a weak wall is a bad choice: the walker keeps
    /// looking and takes a free flank with probability one half. A door is
    /// taken even without progress.
    #[test]
    fn bad_choices_and_doors() {
        let row = [((1, 0), Choice::Occupied), ((1, 1), Choice::Free)];
        assert_eq!(choose(&row, (5, 0), false, false, || true), Some(1));
        assert_eq!(choose(&row, (5, 0), false, false, || false), Some(0));
        let door = [((0, 1), Choice::Door), ((1, 0), Choice::Closed)];
        assert_eq!(choose(&door, (5, 0), false, false, || true), Some(0));
        assert_eq!(bash_rating(5, 10, 20), 0);
        assert_eq!(bash_rating(11, 10, 30), 1);
        assert_eq!(bash_rating(20, 10, 30), 5);
        assert_eq!(bash_rating(30, 10, 30), 10);
    }

    /// Mapgen allows maps 65535 squares wide. Squaring such an offset in i32
    /// overflows.
    #[test]
    fn far_destinations_do_not_overflow() {
        let row = [((1, 0), Choice::Free)];
        assert_eq!(choose(&row, (65_534, 0), false, false, || true), Some(0));
    }
}
