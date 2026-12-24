"""Paused activity backlogs for the survivor and a resident."""

from native_shared.common import check

STAGES = (
    "queue_of_three",
    "read_interrupted",
    "train_interrupted",
    "wait_interrupted",
    "hacksaw",
    "boltcutting",
    "oxytorch",
    "loot_walking",
    "loot_sorting",
    "resident",
)


def verify(stage):
    """Ensure every backlog stage imports cleanly under CRT."""
    check(stage.report is not None, f"{stage.name}: missing import report")
    check(stage.slot.is_file(), f"{stage.name}: missing CRT checkpoint")
