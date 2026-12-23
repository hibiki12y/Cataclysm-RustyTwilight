"""The survivor walks home with the lost dog."""

from native_shared.city import continue_city, native_city
from native_shared.common import check

STAGES = (
    "offer",
    "assigned",
    "nearby",
    "following",
    "west_72",
    "west_192",
    "west_312",
    "home",
    "reported",
)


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
    check(
        (run.folder / "nonstop").read_bytes()
        == (run.folder / "from-halfway").read_bytes(),
        "resumed escort save differs from uninterrupted walk",
    )
