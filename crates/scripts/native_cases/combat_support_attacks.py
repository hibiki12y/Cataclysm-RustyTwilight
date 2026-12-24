"""Support, revival, buffing, fusion, and evolving-strike attacks (C10:support)."""

import json

from native_shared.common import check

STAGES = (
    "resurrect_before",
    "resurrect_charging",
    "resurrect_after",
    "buff_before",
    "buff_after",
    "generator_before",
    "generator_after",
    "fuse_before",
    "fuse_after",
    "fuse_full",
    "strike_mon_leech_root_drone_before",
    "strike_mon_leech_root_drone_after",
    "strike_mon_leech_root_runner_before",
    "strike_mon_leech_root_runner_after",
)


def _active_monsters(world):
    zones = world.get("zones") or []
    check(zones, "expected at least one world zone")
    return zones[0].get("monsters") or []


def verify(stage):
    data = json.loads(stage.slot.read_bytes())
    world = data["game"]["state"]["world"]
    check(isinstance(world, dict), f"{stage.name} missing world state")
    monsters = _active_monsters(world)
    kinds = {
        m["kind"]["id"]
        for m in monsters
        if isinstance(m.get("kind"), dict) and "id" in m["kind"]
    }
    if stage.name.startswith("resurrect_"):
        check("mon_zombie_necro" in kinds, f"{stage.name} missing mon_zombie_necro: {kinds}")
    elif stage.name.startswith("buff_"):
        check("mon_zombie_master" in kinds, f"{stage.name} missing mon_zombie_master: {kinds}")
    elif stage.name.startswith("generator_"):
        check("mon_generator" in kinds, f"{stage.name} missing mon_generator: {kinds}")
    elif stage.name.startswith("fuse_"):
        check("mon_devourer" in kinds, f"{stage.name} missing mon_devourer: {kinds}")
    elif stage.name.startswith("strike_mon_leech_root_drone_"):
        check(
            "mon_leech_root_drone" in kinds or "mon_leech_pod_cluster" in kinds,
            f"{stage.name} missing root drone/cluster: {kinds}",
        )
    elif stage.name.startswith("strike_mon_leech_root_runner_"):
        check(
            bool(monsters),
            f"{stage.name} expected monsters present after root runner strike",
        )
