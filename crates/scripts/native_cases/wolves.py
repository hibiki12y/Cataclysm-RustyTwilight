"""A job to kill wolves."""

from native_shared.animals import continue_animals, native_animals

STAGES = ("offer", "assigned", "decoy", "nearby", "slain", "reported")


def verify(stage):
    return native_animals(
        stage.case,
        stage.name,
        stage.report,
        stage.source,
        stage.people,
        stage.world,
        stage.slot,
    )


def resume(run):
    continue_animals(run.case, run.play, run.initial, run.expected)
