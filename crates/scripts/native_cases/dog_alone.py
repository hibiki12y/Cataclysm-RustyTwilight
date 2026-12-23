"""The lost dog stays behind and is found again."""

from native_shared.city import continue_city, native_city

STAGES = ("offer", "assigned", "loaded", "nearby", "unloaded", "alone", "back")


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
