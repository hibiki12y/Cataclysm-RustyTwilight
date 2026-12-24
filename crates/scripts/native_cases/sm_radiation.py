"""Smoke case for `rusty_twilight_sm_radiation` (`tests/rusty_twilight/sm_radiation_test.cpp`)."""

import json

from native_shared.common import check

TEST = "rusty_twilight_sm_radiation"
STAGES = (
    "rad100_start",
    "rad100_h1",
    "rad100_h3",
    "rad100_h6",
    "rad200_start",
    "rad200_h1",
    "rad200_h3",
    "rad200_h6",
    "rad500_start",
    "rad500_h1",
    "rad500_h3",
    "rad500_h6",
    "badges",
    "tile_before",
    "tile_after_10min",
)


def avatar(stage):
    """One world holds the three survivors of this scenario."""
    if stage.startswith("rad"):
        return "CRT Dosimeter"
    return "CRT Badges" if stage == "badges" else "CRT Fallout"


def verify(stage):
    check(stage.name in STAGES, f"unexpected sm_radiation stage: {stage.name}")
    checkpoint = json.loads(stage.slot.read_bytes())
    world = checkpoint["game"]["state"]["world"]
    check(world is not None, f"missing world state for {stage.name}")
