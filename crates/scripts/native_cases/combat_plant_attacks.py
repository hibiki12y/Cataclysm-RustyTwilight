"""Native save smoke case for plant/triffid attacks and linked vine deaths.

Stages match `tests/rusty_twilight/combat_plant_attacks_test.cpp`
(`[.][crt_native_combat_plant_attacks]`).
"""

import json

from native_shared.common import check

STAGES = (
    "grow_vine_before",
    "grow_vine_after",
    "kill_vines_before",
    "kill_vines_after",
    "vine_cut_before",
    "vine_cut_after",
    "growplants_before",
    "growplants_after",
    "triffid_growth_before",
    "triffid_growth_after",
    "heartbeat_near_before",
    "heartbeat_near_after",
    "heartbeat_far_before",
    "heartbeat_far_after",
    "heart_death_before",
    "heart_death_after",
)


def verify(stage):
    """Verify the imported plant/triffid snapshot loads cleanly in CRT."""
    slot = json.loads(stage.slot.read_bytes())
    world = slot["game"]["state"]["world"]
    check(stage.name, "elapsed_moves" in world, "missing elapsed_moves in world")
    check(
        stage.name,
        isinstance(stage.source, (str, bytes)) or stage.source.exists(),
        "missing native source save",
    )
    check(stage.name, isinstance(stage.report, dict), "missing import report")
