//! The arithmetic of the six ways to butcher a body, without a world: what a
//! body remembers, BN's times (`butcher_time_to_cut`), the share of each
//! method (`butchery_drops_harvest`) and the stamina of the work.

use crate::{
    character::CorpseState,
    random::Random,
    world::lifecycle::yields::{full_share, Condition, Share},
    Part,
};
use serde::{Deserialize, Serialize};

/// Moves to cut up a body of each size, tiny to huge.
const BASE: [u32; 5] = [15_000, 30_000, 45_000, 60_000, 180_000];
/// Stamina that one turn of the work costs.
pub(super) const STAMINA: i32 = 20;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Method {
    Quick,
    Full,
    Dress,
    Skin,
    Quarter,
    Dismember,
}

impl Method {
    pub const ALL: [Self; 6] = [
        Self::Quick,
        Self::Full,
        Self::Dress,
        Self::Skin,
        Self::Quarter,
        Self::Dismember,
    ];

    /// The BN activity, which gives the speed of the work.
    pub const fn activity(self) -> &'static str {
        match self {
            Self::Quick => "ACT_BUTCHER",
            Self::Full => "ACT_BUTCHER_FULL",
            Self::Dress => "ACT_FIELD_DRESS",
            Self::Skin => "ACT_SKIN",
            Self::Quarter => "ACT_QUARTER",
            Self::Dismember => "ACT_DISMEMBER",
        }
    }
}

/// World time of the cut into the belly, and whether it went well.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Dressed {
    at: u64,
    clean: bool,
}

/// Parts that are left of a quartered body, 1 to 4, and how many of them were
/// skinned afterwards.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Quarters {
    left: u8,
    #[serde(default, skip_serializing_if = "none_yet")]
    flayed: u8,
}

fn none_yet(n: &u8) -> bool {
    *n == 0
}

/// What earlier work did to a body. Empty for a body nobody has touched.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Carved {
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    dressed: Option<Dressed>,
    /// Skinned while the body was in one piece.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    skinned: bool,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    quarters: Option<Quarters>,
    /// Bled out via `ACT_BLEED`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    bled: bool,
}

impl Carved {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub(in crate::world::lifecycle) fn is_bled(&self) -> bool {
        self.bled
    }

    pub(in crate::world::lifecycle) fn bleed(&mut self) {
        self.bled = true;
    }

    /// Field dressed, well or badly.
    pub fn is_dressed(&self) -> bool {
        self.dressed.is_some()
    }

    pub fn badly_dressed(&self) -> bool {
        self.dressed.is_some_and(|d| !d.clean)
    }

    /// The world time of a clean dressing, from which the body rots slower.
    pub(in crate::world) fn clean_at(&self) -> Option<u64> {
        self.dressed.filter(|d| d.clean).map(|d| d.at)
    }

    pub fn is_quartered(&self) -> bool {
        self.quarters.is_some()
    }

    /// How many quarters are left of a quartered body.
    pub fn quarters_left(&self) -> Option<u8> {
        self.quarters.map(|q| q.left)
    }

    /// Bodies or quarters that lie here.
    pub(in crate::world) fn parts(&self) -> u8 {
        self.quarters.map_or(1, |q| q.left)
    }

    /// Whether nothing is left to skin. A work takes a quarter with its hide
    /// first.
    pub fn part_skinned(&self) -> bool {
        self.skinned || self.quarters.is_some_and(|q| q.flayed >= q.left)
    }

    /// The marks of the body as BN's harvest asks for them.
    pub(in crate::world::lifecycle) fn condition(&self) -> (bool, bool, bool, bool) {
        let clean = self.dressed.is_some_and(|d| d.clean);
        (
            self.part_skinned(),
            self.is_quartered(),
            clean,
            self.badly_dressed(),
        )
    }

    /// The marks of a body of a BN save. Each BN item is one quarter.
    pub(in crate::world::lifecycle) fn found(state: &CorpseState) -> Self {
        let botched = state.marked("FIELD_DRESS_FAILED");
        let dressed = (botched || state.marked("FIELD_DRESS")).then_some(Dressed {
            at: 0,
            clean: !botched,
        });
        Self {
            dressed,
            skinned: state.marked("SKINNED"),
            quarters: state
                .marked("QUARTERED")
                .then_some(Quarters { left: 1, flayed: 0 }),
            bled: state.marked("BLED"),
        }
    }

    pub(in crate::world::lifecycle) fn dress(&mut self, at: u64, clean: bool) {
        self.dressed = Some(Dressed { at, clean });
    }

    /// Take the hide of the body, or of one quarter.
    pub(super) fn skin(&mut self) {
        match &mut self.quarters {
            Some(q) => q.flayed = (q.flayed + 1).min(q.left),
            None => self.skinned = true,
        }
    }

    pub(super) fn quarter(&mut self) {
        self.quarters = Some(Quarters { left: 4, flayed: 0 });
    }

    /// One quarter is used up. False if the body was whole or this was the
    /// last one.
    pub(super) fn use_quarter(&mut self) -> bool {
        match &mut self.quarters {
            Some(q) if q.left > 1 => {
                q.left -= 1;
                q.flayed = q.flayed.min(q.left);
                true
            }
            _ => false,
        }
    }

    /// Whether work after the start can lead from `before` to this.
    pub(in crate::world::lifecycle) fn follows(&self, before: &Self, now: u64) -> bool {
        // A quarter takes no dressing, and its hide is counted on its own.
        if before.quarters.is_some() {
            return self.quarters.is_some_and(|q| q.left == 1)
                && self.dressed == before.dressed
                && self.skinned == before.skinned;
        }
        let dressing = match before.dressed {
            Some(_) => self.dressed == before.dressed,
            None => self.dressed.map_or(true, |d| d.at <= now),
        };
        dressing && (self.skinned || !before.skinned) && (self.bled || !before.bled)
    }

    /// Restore: a state that work at or before `now` can have left.
    pub(in crate::world::lifecycle) fn check(&self, died_at: u64, now: u64) -> bool {
        self.dressed
            .map_or(true, |d| (died_at..=now).contains(&d.at))
            && self.quarters.map_or(true, |q| {
                (1..=4).contains(&q.left) && q.flayed <= q.left && (q.flayed == 0 || !self.skinned)
            })
    }
}

/// BN moves before any speed. `size` is 0 tiny to 4 huge.
pub(super) fn raw_moves(size: u8, method: Method, carved: &Carved) -> u32 {
    let base = BASE[usize::from(size.min(4))];
    let moves = match method {
        Method::Quick | Method::Dress | Method::Skin => base,
        Method::Full => base * if carved.clean_at().is_some() { 4 } else { 6 },
        Method::Quarter => (base / 4).max(1_000),
        Method::Dismember => (base / 10).max(400),
    };
    if carved.is_quartered() {
        moves / 4
    } else {
        moves
    }
}

/// Every value that [`raw_moves`] can give for this size and method.
pub(super) fn possible_moves(size: u8, method: Method) -> impl Iterator<Item = u32> {
    let states = [false, true].into_iter().flat_map(|clean| {
        [false, true].into_iter().map(move |quartered| Carved {
            dressed: Some(Dressed { at: 0, clean }),
            skinned: false,
            quarters: quartered.then_some(Quarters { left: 4, flayed: 0 }),
            bled: false,
        })
    });
    let allowed = move |carved: &Carved| match method {
        Method::Quarter => size > 0 && !carved.is_quartered(),
        Method::Dress => !carved.is_quartered(),
        _ => true,
    };
    states
        .filter(allowed)
        .map(move |carved| raw_moves(size, method, &carved))
}

/// What `method` takes of one kind of tissue, in BN's order: what was taken
/// before, the method, the dressing and the quartering.
pub(super) fn share(
    method: Method,
    size: u8,
    carved: &Carved,
    part: Part,
    roll: i32,
    rolls: &mut Random,
) -> Share {
    let (skinned, quartered, dressed, botched) = carved.condition();
    let state = Condition {
        skinned,
        quartered,
        dressed,
        botched,
        ..Condition::default()
    };
    if method == Method::Full {
        return full_share(state, part, roll, rolls);
    }
    let opened = dressed || botched;
    let taken = part == Part::Blood
        || skinned && part == Part::Skin
        || (opened || quartered) && part == Part::Offal;
    let n = if taken { 0 } else { roll };
    // rng of BN, both ends included.
    let upto = |lo: i32, hi: i32, rolls: &mut Random| {
        lo + rolls.below(u64::from(hi.max(lo).abs_diff(lo)) + 1) as i32
    };
    let mut n = match method {
        Method::Quick => match part {
            Part::Flesh => n / 4,
            Part::Bone => n / 2,
            Part::Skin if size >= 2 => n / 2,
            Part::Offal => n / 5,
            _ => return Share::Skip,
        },
        Method::Dismember => match part {
            Part::Flesh => n / 6,
            _ => return Share::Skip,
        },
        Method::Dress => match part {
            Part::Flesh | Part::Skin => return Share::Skip,
            Part::Bone => upto(0, n / 2, rolls),
            _ => n,
        },
        Method::Skin => match part {
            Part::Skin if botched => upto(0, n, rolls),
            Part::Skin => n,
            _ => return Share::Skip,
        },
        // Quartering takes nothing.
        Method::Full | Method::Quarter => return Share::Skip,
    };
    if method == Method::Quick && opened {
        if part == Part::Offal {
            return Share::Skip;
        }
        if part == Part::Bone {
            n = (n / 2).saturating_add(upto(n / 2, n, rolls));
        }
        if botched && matches!(part, Part::Flesh | Part::Skin) {
            n = upto(0, n, rolls);
        }
    }
    if quartered {
        n = if part == Part::Skin { 0 } else { n / 4 };
    }
    if taken {
        Share::TakenBefore
    } else {
        Share::Left(n)
    }
}

/// The parts of one turn in [`Tired`]. They are so small that the parts lost
/// by rounding never add up to one move of the longest work.
pub(super) const TURN: u32 = 1_000_000_000;

/// Billionths of a second of world time that no stamina was paid for yet.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Tired(pub u32);

impl Tired {
    /// `work` moves at `rate`. Returns the full turns to pay now.
    pub fn add(&mut self, work: u32, rate: u32) -> u32 {
        let turn = u64::from(TURN);
        let time = u64::from(self.0) + u64::from(work) * turn / u64::from(rate.max(1));
        self.0 = (time % turn) as u32;
        u32::try_from(time / turn).unwrap_or(u32::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What: the time of each method and size. Why: acceptance line 2 asks for
    /// BN's `butcher_time_to_cut`. How: the whole table, computed by hand, also
    /// for a cleanly and a badly dressed body and for one quarter.
    #[test]
    fn raw_moves_match_bn() {
        use Method::*;
        let whole = Carved::default();
        let [mut clean, mut botched] = [Carved::default(), Carved::default()];
        clean.dress(0, true);
        botched.dress(0, false);
        let rows = [
            (15_000, 90_000, 60_000, 3_750, 1_500),
            (30_000, 180_000, 120_000, 7_500, 3_000),
            (45_000, 270_000, 180_000, 11_250, 4_500),
            (60_000, 360_000, 240_000, 15_000, 6_000),
            (180_000, 1_080_000, 720_000, 45_000, 18_000),
        ];
        for (size, (quick, full, dressed, quarter, dismember)) in (0..).zip(rows) {
            for method in [Quick, Dress, Skin] {
                assert_eq!(raw_moves(size, method, &whole), quick);
            }
            assert_eq!(raw_moves(size, Full, &whole), full);
            assert_eq!(raw_moves(size, Full, &botched), full);
            assert_eq!(raw_moves(size, Full, &clean), dressed);
            assert_eq!(raw_moves(size, Quarter, &whole), quarter);
            assert_eq!(raw_moves(size, Dismember, &whole), dismember);
        }
        clean.quarter();
        let part = |method| raw_moves(2, method, &clean);
        assert_eq!(
            [part(Full), part(Quick), part(Skin), part(Dismember)],
            [45_000, 11_250, 11_250, 1_125]
        );
        assert_eq!(possible_moves(0, Quarter).count(), 0);
        assert!(possible_moves(2, Full).any(|n| n == 45_000));
    }

    /// What: the change that a load allows for a quarter of a BN save. Why: a
    /// quarter can be skinned, but no job dresses it. How: an imported
    /// quarter against what each cut would make of it.
    #[test]
    fn an_imported_quarter_takes_no_dressing() {
        let mut before = Carved::default();
        before.quarter();
        assert!(before.use_quarter() && before.use_quarter() && before.use_quarter());
        let mut flayed = before.clone();
        flayed.skin();
        assert!(flayed.follows(&before, 100));
        let mut dressed = before.clone();
        dressed.dress(50, true);
        assert!(!dressed.follows(&before, 100));
        let mut skinned = before.clone();
        skinned.skinned = true;
        assert!(!skinned.follows(&before, 100));
    }

    fn left(share: Share) -> Option<i32> {
        match share {
            Share::Left(n) => Some(n),
            Share::Skip | Share::TakenBefore => None,
        }
    }

    /// What: the share of each method and state. Why: the methods differ only
    /// here. How: a roll of 1000 for every tissue, against BN's
    /// `butchery_drops_harvest`.
    #[test]
    fn the_share_of_each_method() {
        use Method::*;
        let whole = Carved::default();
        let of = |method, size, carved: &Carved, part| {
            share(method, size, carved, part, 1000, &mut Random(7))
        };
        let some = |method, part| left(of(method, 2, &whole, part));
        assert_eq!(some(Quick, Part::Flesh), Some(250));
        assert_eq!(some(Quick, Part::Bone), Some(500));
        assert_eq!(some(Quick, Part::Skin), Some(500));
        assert_eq!(some(Quick, Part::Offal), Some(200));
        for part in [Part::Blood, Part::Other] {
            assert!(matches!(of(Quick, 2, &whole, part), Share::Skip));
        }
        assert!(matches!(of(Quick, 1, &whole, Part::Skin), Share::Skip));
        assert_eq!(some(Dismember, Part::Flesh), Some(166));
        assert!(matches!(of(Dismember, 2, &whole, Part::Bone), Share::Skip));
        for part in [Part::Flesh, Part::Skin] {
            assert!(matches!(of(Dress, 2, &whole, part), Share::Skip));
        }
        assert_eq!(some(Dress, Part::Offal), Some(1000));
        assert_eq!(some(Dress, Part::Other), Some(1000));
        assert!(some(Dress, Part::Bone).is_some_and(|n| (0..=500).contains(&n)));
        assert!(matches!(
            of(Dress, 2, &whole, Part::Blood),
            Share::TakenBefore
        ));
        assert_eq!(some(Skin, Part::Skin), Some(1000));
        assert!(matches!(of(Skin, 2, &whole, Part::Flesh), Share::Skip));

        let [mut clean, mut botched] = [Carved::default(), Carved::default()];
        clean.dress(0, true);
        botched.dress(0, false);
        let skin = left(of(Skin, 2, &botched, Part::Skin));
        assert!(skin.is_some_and(|n| (0..=1000).contains(&n)));
        let flesh = left(of(Full, 2, &botched, Part::Flesh));
        assert!(flesh.is_some_and(|n| (0..=1000).contains(&n)));
        assert!(matches!(of(Quick, 2, &clean, Part::Offal), Share::Skip));
        let bone = left(of(Quick, 2, &clean, Part::Bone));
        assert!(bone.is_some_and(|n| (500..=750).contains(&n)), "{bone:?}");

        clean.quarter();
        assert_eq!(left(of(Full, 2, &clean, Part::Flesh)), Some(250));
        assert_eq!(left(of(Full, 2, &clean, Part::Skin)), Some(0));
        assert!(matches!(of(Full, 2, &clean, Part::Offal), Share::Skip));
        let bone = left(of(Full, 2, &clean, Part::Bone));
        assert!(bone.is_some_and(|n| (250..=375).contains(&n)), "{bone:?}");
        let mut skinned = Carved::default();
        skinned.skin();
        assert!(matches!(
            of(Full, 2, &skinned, Part::Skin),
            Share::TakenBefore
        ));
    }

    /// What: the turns of stamina. Why: BN takes 20 for each turn of world
    /// time, also a part of one. How: the work is paid 100 moves at a time and
    /// the rest at the end, at several speeds.
    #[test]
    fn stamina_is_paid_by_the_clock() {
        for (raw, rate, turns) in [
            (45_000, 100, 450),
            (45_000, 130, 347),
            (45_000, 150, 300),
            (45_000, 200, 225),
            (45_000, 242, 186),
            (11_250, 100, 113),
            (11_250, 130, 87),
            // A huge body: 10800 payments, each rounded down.
            (1_080_000, 293, 3_687),
        ] {
            let mut tired = Tired::default();
            let mut paid = 0;
            for _ in 0..raw / 100 {
                paid += tired.add(100, rate);
            }
            paid += tired.add(raw % 100, rate);
            paid += u32::from(tired.0 > 0);
            assert_eq!(paid, turns, "{raw} {rate}");
        }
    }
}
