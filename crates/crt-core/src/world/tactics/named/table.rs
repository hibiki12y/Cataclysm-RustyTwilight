//! The rows of [`super`], which explains a rule. A path starts here, so a rule
//! in a file beside `named.rs` is `super::super::<file>::<NAME>`. Git keeps
//! the lines of both branches here, so add nothing but rows.
use super::NamedAttack;

/// Every attack with a rule, one per line.
#[rustfmt::skip]
pub(super) static NAMED: &[&NamedAttack] = &[
    // One row per line.
    #[cfg(test)] &super::tests::FUSE,
    #[cfg(test)] &super::tests::HICCUP,
    #[cfg(test)] &super::tests::CULL,
    &super::super::swarm::FORMBLOB,
    &super::super::swarm::CALLBLOBS,
    &super::super::swarm::SLIMESPRING,
    &super::super::swarm::ABSORB_MEAT,
    &super::super::swarm::ANTQUEEN,
    &super::super::swarm::LEECH_SPAWNER,
    &super::super::swarm::MON_LEECH_EVOLUTION,
    &super::super::swarm::DERMATIK,
    &super::super::swarm::RATKING,
];
