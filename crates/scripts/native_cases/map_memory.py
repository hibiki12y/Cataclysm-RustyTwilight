"""Known traps, overmap notes, and remembered map tiles from BN."""

from native_shared.common import check

STAGES = ("before", "traps", "notes", "remembered")
GFX = True


def verify(stage):
    check(stage.report["elapsed_moves"] == 0, f"{stage.name}: unexpected moves")
    return stage.report["elapsed_moves"]
