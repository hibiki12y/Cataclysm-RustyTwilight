"""Robots become items and stand up again."""

from native_shared.robots import continue_robot_items, native_robot_loadout

STAGES = (
    "turret_hurt",
    "turret_item",
    "turret_back",
    "hauler_named",
    "hauler_item",
    "hauler_back",
    "blocked",
    "blocked_after",
    "drone",
    "drone_back",
    "hostile_item",
    "hostile_back",
)
GFX = True


def verify(stage):
    return native_robot_loadout(stage.name, stage.report, stage.source, stage.cells)


def resume(run):
    continue_robot_items(run.case, run.play, run.initial, run.expected, run.say)
