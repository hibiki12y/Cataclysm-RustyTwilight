"""Lua mod storage and RPG character variables from BN."""

from native_shared.common import check

STAGES = ("start", "one_kill", "leveled", "stored")
GFX = True
MODS = ("rpg_system",)


def verify(stage):
    check(stage.report["elapsed_moves"] == 0, f"{stage.name}: unexpected moves")
    return stage.report["elapsed_moves"]
