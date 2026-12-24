"""Corpse zombification and burning across BN save stages."""

from native_shared.common import check

STAGES = ("before", "turned", "burnt", "risen")
GFX = True


def verify(stage):
    """Ensure the stage imports cleanly without losing corpse state."""
    check(
        stage.report["elapsed_moves"] == 0,
        f"{stage.name} unexpected elapsed moves",
    )
    return {"stage": stage.name}
