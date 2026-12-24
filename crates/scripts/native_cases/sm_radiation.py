"""Smoke case for `rusty_twilight_sm_radiation` (`tests/rusty_twilight/sm_radiation_test.cpp`)."""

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


def verify(world, stage, _context):
    check(stage in STAGES, f"unexpected sm_radiation stage: {stage}")
    state = world.get("state") or world
    check(state is not None, f"missing state for {stage}")
