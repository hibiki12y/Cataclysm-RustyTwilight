"""A job to kill a horde, from the offer to the report."""

from native_shared.horde import continue_horde, native_horde

STAGES = ("offer", "assigned", "nearby", "decoy", "slain", "reported")


def verify(stage):
    native_horde(
        stage.name, stage.report, stage.source, stage.world, stage.slot, stage.play
    )


def resume(run):
    continue_horde(run.case, run.play, run.folder)
