"""The job fails when the lost dog dies."""

from native_shared.city import continue_city, native_city

STAGES = ("decoy", "lost")


def verify(stage):
    native_city(
        stage.case,
        stage.name,
        stage.report,
        stage.source,
        stage.people,
        stage.world,
        stage.slot,
    )


def resume(run):
    continue_city(run.case, run.play, run.initial)
