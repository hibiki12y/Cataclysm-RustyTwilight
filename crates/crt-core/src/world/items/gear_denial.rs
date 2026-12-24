//! Why a holster, a bandolier or a sewing tool cannot do what was asked. An
//! action gives the reason before it changes anything, and a menu shows it.
use std::fmt;

/// One refusal of a gear action. A client words it in its own language.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GearDenial {
    Closed,
    Dead,
    Gone,
    NotCarried,
    /// BN: a wielded holster or bandolier must be put away first.
    Wielded,
    NotHolster,
    NotBandolier,
    Full,
    TooBig,
    TooSmall,
    TooHeavy,
    Active,
    WrongKind,
    Worn,
    /// The weapon in the hand cannot leave it.
    CannotUnwield,
    HandsBusy,
    NoRoom,
    Empty,
    WrongAmmo,
    DifferentAmmo,
    NotSewingTool,
    NotGarment,
    TooDark,
    Mounted,
    Underwater,
    /// The tool holds fewer charges than the work can take.
    Thread {
        need: u32,
    },
    /// The id and the number of the missing material.
    Material {
        item: String,
        need: u16,
    },
    Incompatible,
    AlreadyResized,
    NotInstalled,
    AlreadyInstalled,
    /// Changed like this, it could not stay on.
    WouldNotFit,
    /// The garment needs a repair or a fitting, not practice.
    NeedsWork,
    /// BN: "You won't learn anything more by doing that."
    NothingToLearn,
}

impl fmt::Display for GearDenial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "gear action refused: {self:?}")
    }
}

impl std::error::Error for GearDenial {}
