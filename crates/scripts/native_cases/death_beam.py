"""A blast beside a searchlight."""

from native_shared.blasts import burst_stages, native_burst, resume_bursts

STAGES = burst_stages("death_beam")
GFX = True


def verify(stage):
    native_burst(stage.name, stage.report, stage.source, stage.cells, stage.slot)


def resume(run):
    resume_bursts(run, STAGES)
