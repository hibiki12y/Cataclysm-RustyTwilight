"""A job to kill the zombie of a mother."""

from native_shared.city import continue_city, native_city

STAGES = ("offer", "assigned", "nearby", "decoy", "slain", "reported")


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
