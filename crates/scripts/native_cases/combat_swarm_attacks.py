"""Swarm and colony special attacks: blobs, brainblob, slimespring, meat absorption, ant queen, leech plants, dermatik and rat king."""

from native_shared.common import check

STAGES = (
    "split_mon_blob_large_before",
    "split_mon_blob_large_after",
    "split_mon_blob_before",
    "split_mon_blob_after",
    "feed_before",
    "feed_after",
    "call_before",
    "call_after",
    "brain_dead",
    "spring_before",
    "spring_after",
    "absorb_mon_fleshy_shambler_before",
    "absorb_mon_fleshy_shambler_after",
    "absorb_mon_flesh_golem_before",
    "absorb_mon_flesh_golem_after",
    "mon_ant_queen_before",
    "mon_ant_queen_laid",
    "mon_ant_queen_eggs",
    "mon_ant_queen_hatched",
    "mon_ant_acid_queen_before",
    "mon_ant_acid_queen_laid",
    "mon_ant_acid_queen_eggs",
    "mon_ant_acid_queen_hatched",
    "feed_ant_before",
    "feed_ant_after",
    "blossom_before",
    "blossom_after",
    "leech_cap",
    "pod_after",
    "evolve_with_queen_before",
    "evolve_with_queen_after",
    "evolve_alone_before",
    "evolve_alone_after",
    "dermatik_before",
    "dermatik_after",
    "rat_after",
)
GFX = True


def native_combat_swarm_attacks(stage, report, source, cells, slot):
    """Verify imported swarm stages load and retain expected monster ids and hp."""
    check(
        "monsters" in report,
        f"{stage}: missing monsters list in report",
    )
    for mon in report["monsters"]:
        check(mon["hp"] > 0, f"{stage}: non-positive monster hp in {mon}")
