"""A city job after 91 days, with evolved monsters."""

from native_shared.city import native_city
from native_shared.evolution import WAITING

STAGES = WAITING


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
