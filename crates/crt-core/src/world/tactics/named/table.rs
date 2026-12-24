//! The rows of [`super`], which explains a rule. A path starts here, so a rule
//! in a file beside `named.rs` is `super::super::<file>::<NAME>`. Git keeps
//! the lines of both branches here, so add nothing but rows.
use super::NamedAttack;

/// Every attack with a rule, one per line.
#[rustfmt::skip]
pub(super) static NAMED: &[&NamedAttack] = &[
    // One row per line.
    &super::super::deployers::DEPLOYER,
    &super::super::deployers::GRENADIER,
    &super::super::deployers::GRENADIER_ELITE,
    #[cfg(test)] &super::tests::FUSE,
    #[cfg(test)] &super::tests::HICCUP,
    #[cfg(test)] &super::tests::CULL,
    &super::super::foraging::EAT_CROP,
    &super::super::foraging::EAT_FOOD,
];
