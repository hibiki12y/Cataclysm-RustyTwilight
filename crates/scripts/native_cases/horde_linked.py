"""The same job for a horde in an area beside the saved one."""

from native_shared.horde import continue_horde, native_horde

STAGES = ("offer", "assigned")


def verify(stage):
    native_horde(
        stage.name, stage.report, stage.source, stage.world, stage.slot, stage.play
    )


def resume(run):
    continue_horde(run.case, run.play, run.folder)
