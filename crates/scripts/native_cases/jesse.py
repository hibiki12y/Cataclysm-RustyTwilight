"""The first two jobs of Jesse Isherwood."""

from native_shared.journeys import continue_journey, native_journey

STAGES = (
    "offer",
    "assigned",
    "wolves",
    "slain",
    "offered",
    "accepted",
    "polyps",
    "ready",
    "reported",
)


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
