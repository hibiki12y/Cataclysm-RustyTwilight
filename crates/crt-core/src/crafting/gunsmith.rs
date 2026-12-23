//! `iuse::gun_repair`: a `GUN_REPAIR` tool repairs or accurizes a firearm at
//! once. It rolls nothing and uses no material. Damage is in BN thousandths.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fmt};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GunRepairStep {
    Accurize,
    OneStep,
    Complete,
}

impl GunRepairStep {
    pub fn choose(damage: i32) -> Self {
        match damage {
            ..=0 => Self::Accurize,
            1001.. => Self::OneStep,
            _ => Self::Complete,
        }
    }

    pub fn seconds(self) -> u32 {
        match self {
            Self::Accurize => 20,
            Self::OneStep => 10,
            Self::Complete => 5,
        }
    }

    pub fn volume(self) -> u8 {
        match self {
            Self::Accurize => 50,
            _ => 60,
        }
    }

    /// BN stores `duration * vision` as whole turns before it counts moves.
    pub fn moves(self, vision: f32) -> u32 {
        100 * (self.seconds() as f32 * vision) as u32
    }

    pub fn after(self, damage: i32) -> i32 {
        match self {
            Self::Accurize => (damage - 1000).max(-1000),
            Self::OneStep => damage - 1000,
            Self::Complete => 0,
        }
    }
}

/// `moves` are counted before the speed of the survivor.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GunRepairPreview {
    pub kit: String,
    pub charges: u32,
    pub step: GunRepairStep,
    pub moves: u32,
    pub before: i32,
    pub after: i32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GunRepairResult {
    pub kit: String,
    pub step: GunRepairStep,
    pub before: i32,
    pub after: i32,
}

/// Why a repair cannot start. Nothing is spent.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GunRepairDenial {
    Underwater,
    Mounted,
    /// The needed level of mechanics.
    Skill(u8),
    NotCarried,
    NotFirearm,
    NoRepair,
    /// The gun is already accurized.
    Best,
    NoKit,
    NoPower {
        kit: String,
        charges: u32,
    },
}

impl fmt::Display for GunRepairDenial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Underwater => f.write_str("guns cannot be repaired underwater"),
            Self::Mounted => f.write_str("dismount before repairing the gun"),
            Self::Skill(n) => write!(f, "this takes mechanics {n}"),
            Self::NotCarried => f.write_str("carry the gun first"),
            Self::NotFirearm => f.write_str("that is not a firearm"),
            Self::NoRepair => f.write_str("this gun cannot be repaired"),
            Self::Best => f.write_str("this gun cannot be improved any further"),
            Self::NoKit => f.write_str("carry a gun repair kit"),
            Self::NoPower { kit, charges } => write!(f, "{kit} needs {charges} charges"),
        }
    }
}

impl std::error::Error for GunRepairDenial {}

/// BN `fault::fault_left_on`: what a method leaves on an item.
pub fn fault_left(turns_into: Option<&str>, needs_no_lube: bool) -> Option<&str> {
    turns_into.filter(|&next| !(needs_no_lube && next == "fault_gun_unlubricated"))
}

/// BN `mend_item_finish` on one item. Faults are a set apart from the amount
/// of dirt, which only the two fouling faults reset.
pub(crate) fn mend(
    fault: &str,
    turns_into: Option<&str>,
    also_mends: Option<&str>,
    needs_no_lube: bool,
    faults: &mut BTreeSet<String>,
    dirt: &mut u16,
) {
    faults.remove(fault);
    if let Some(next) = fault_left(turns_into, needs_no_lube) {
        faults.insert(next.to_owned());
    }
    if let Some(other) = also_mends {
        // CRT reads the dirt fault from the amount, so it goes with it.
        if faults.remove(other) && other == "fault_gun_dirt" {
            *dirt = 0;
        }
    }
    if matches!(fault, "fault_gun_dirt" | "fault_gun_blackpowder") {
        *dirt = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// BN's three cases, their times and the new damage. Seconds are cut to
    /// whole turns after the vision factor, before the moves are counted.
    #[test]
    fn steps_follow_the_damage() {
        use GunRepairStep::*;
        for (damage, step, after) in [
            (-1000, Accurize, -1000),
            (0, Accurize, -1000),
            (1, Complete, 0),
            (1000, Complete, 0),
            (1001, OneStep, 1),
            (4000, OneStep, 3000),
        ] {
            assert_eq!(GunRepairStep::choose(damage), step, "{damage}");
            assert_eq!(step.after(damage), after, "{damage}");
        }
        for (vision, moves) in [
            (1.0, [500, 1000, 2000]),
            (7.3, [3600, 7300, 14600]),
            (7.5, [3700, 7500, 15000]),
            (11.0, [5500, 11000, 22000]),
        ] {
            let got = [Complete, OneStep, Accurize].map(|s| s.moves(vision));
            assert_eq!(got, moves, "{vision}");
        }
    }

    /// Cleaning resets the dirt, a gun with `NEEDS_NO_LUBE` stays lubricated,
    /// and only the named faults change.
    #[test]
    fn mending_follows_bn() {
        let set = |ids: &[&str]| ids.iter().map(|&id| id.to_owned()).collect::<BTreeSet<_>>();
        let (black, dirty, dry) = (
            "fault_gun_blackpowder",
            "fault_gun_dirt",
            "fault_gun_unlubricated",
        );
        let mut faults = set(&[black, dirty]);
        let mut dirt = 185;
        mend(black, Some(dry), None, false, &mut faults, &mut dirt);
        assert_eq!((faults, dirt), (set(&[dirty, dry]), 0));
        let mut faults = set(&[black]);
        mend(black, Some(dry), None, true, &mut faults, &mut dirt);
        assert_eq!(faults, set(&[]));
        let (mut faults, mut dirt) = (set(&["loose"]), 9);
        mend("loose", Some(dirty), None, false, &mut faults, &mut dirt);
        assert_eq!((faults, dirt), (set(&[dirty]), 9));
        let (mut faults, mut dirt) = (set(&["loose", dirty]), 9);
        mend("loose", None, Some(dirty), false, &mut faults, &mut dirt);
        assert_eq!((faults, dirt), (set(&[]), 0));
    }
}
