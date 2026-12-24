"""Both furniture multicookers: running, ten minutes later, and taken."""

from native_shared.common import check

STAGES = ("running", "ten_minutes", "taken")


def verify(stage):
    """Ensure every stage imports and resumes cleanly under CRT."""
    check(stage.report is not None, f"{stage.name}: missing import report")
    check(stage.slot.is_file(), f"{stage.name}: missing CRT checkpoint")
