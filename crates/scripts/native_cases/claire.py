"""The job of Claire Isherwood."""

from native_shared.journeys import continue_journey, native_journey

STAGES = ("offer", "assigned", "nearby", "reported")


def verify(stage):
    return native_journey(
        stage.case,
        stage.name,
        stage.report,
        stage.source,
        stage.people,
        stage.world,
        stage.slot,
    )


def resume(run):
    continue_journey(run.case, run.play, run.initial, run.expected)
