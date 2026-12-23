"""A city job after a year with evolution switched off."""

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
