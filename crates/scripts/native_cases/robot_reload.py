"""Loading and unloading a robot."""

from native_shared.robots import continue_robot_items, native_robot_loadout

STAGES = (
    "half",
    "reloaded",
    "full",
    "unloaded",
    "reloaded_again",
    "reloaded_off",
)
GFX = True
# Select the robot's square so the report holds BN's previews.
KEYS = "_6"


def verify(stage):
    return native_robot_loadout(stage.name, stage.report, stage.source, stage.cells)


def resume(run):
    continue_robot_items(run.case, run.play, run.initial, run.expected, run.say)
