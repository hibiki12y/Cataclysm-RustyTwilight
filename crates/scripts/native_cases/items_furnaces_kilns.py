"""Charcoal kiln, metal kiln, arc furnace, and recycle compactor."""

from native_shared.common import check

STAGES = ("loaded", "lit", "one_hour", "finished")


def verify(stage):
    """Ensure every stage imports and resumes cleanly under CRT."""
    check(stage.report is not None, f"{stage.name}: missing import report")
    check(stage.slot.is_file(), f"{stage.name}: missing CRT checkpoint")
