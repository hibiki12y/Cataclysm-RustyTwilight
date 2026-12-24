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


def verify(stage):
    data = json.loads(stage.slot.read_bytes())
    world = data["game"]["state"]["world"]
    check(isinstance(world, dict), f"{stage.name} missing world state")
    check("zones" in world, f"{stage.name} missing world zones")
