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
    &super::super::spellcasting::SPELL,
    #[cfg(test)] &super::tests::FUSE,
    #[cfg(test)] &super::tests::HICCUP,
    #[cfg(test)] &super::tests::CULL,
    &super::super::foraging::EAT_CROP,
    &super::super::foraging::EAT_FOOD,
    &super::super::control::FEAR_PARALYZE,
    &super::super::control::STARE,
    &super::super::control::PARA_STING,
    &super::super::control::GENE_STING,
    &super::super::control::PULL_METAL_WEAPON,
    &super::super::control::BIO_OP_TAKEDOWN,
    &super::super::control::BIO_OP_BIOJUTSU,
    &super::super::control::BRANDISH,
    &super::super::bosses::JACKSON,
    &super::super::bosses::DANCE,
    &super::super::bosses::DARKMAN,
    &super::super::bosses::BREATHE,
    &super::super::support::RESURRECT,
    &super::super::support::COMMAND_BUFF,
    &super::super::support::GENERATOR,
    &super::super::support::ZOMBIE_FUSE,
    &super::super::support::EVOLVE_KILL_STRIKE,
];
