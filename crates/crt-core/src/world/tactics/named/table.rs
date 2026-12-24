//! The rows of [`super`], which explains a rule. A path starts here, so a rule
//! in a file beside `named.rs` is `super::super::<file>::<NAME>`. Git keeps
//! the lines of both branches here, so add nothing but rows.
use super::NamedAttack;

/// Every attack with a rule, one per line.
#[rustfmt::skip]
pub(super) static NAMED: &[&NamedAttack] = &[
    // One row per line.
    &super::super::fungi::FUNGUS,
    &super::super::fungi::FUNGUS_HAZE,
    &super::super::fungi::FUNGUS_BIG_BLOSSOM,
    &super::super::fungi::FUNGUS_INJECT,
    &super::super::fungi::FUNGUS_BRISTLE,
    &super::super::fungi::FUNGUS_GROWTH,
    &super::super::fungi::FUNGUS_SPROUT,
    &super::super::fungi::FUNGUS_FORTIFY,
    &super::super::fungi::FUNGAL_TRAIL,
    &super::super::fungi::PLANT,
    #[cfg(test)] &super::tests::FUSE,
    #[cfg(test)] &super::tests::HICCUP,
    #[cfg(test)] &super::tests::CULL,
];
