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
    &super::super::self_destruct::SUICIDE,
    &super::super::self_destruct::KAMIKAZE,
    &super::super::plants::GROW_VINE,
    &super::super::plants::VINE,
    &super::super::plants::GROWPLANTS,
    &super::super::plants::TRIFFID_HEARTBEAT,
    &super::super::plants::TRIFFID_GROWTH,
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
    &super::super::uncanny::DISAPPEAR,
    &super::super::uncanny::TINDALOS_TELEPORT,
    &super::super::uncanny::SHOCKSTORM,
    &super::super::uncanny::FLESH_GOLEM,
    &super::super::uncanny::FLESH_TENDRIL,
    &super::super::uncanny::STRETCH_BITE,
    &super::super::uncanny::DOGTHING,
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
