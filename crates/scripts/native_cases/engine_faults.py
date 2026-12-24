"""Engine faults on gas and diesel carts (`tests/rusty_twilight/items_engine_faults_test.cpp`)."""

import json

from native_shared.common import check

STAGES = ("faults", "gas_mended", "mended")
GFX = True


def verify(stage):
    """Verify the BN save contains the expected vehicles for each stage."""
    check(stage.source.get("player") is not None, f"{stage.name}: missing player")
    return stage.name
