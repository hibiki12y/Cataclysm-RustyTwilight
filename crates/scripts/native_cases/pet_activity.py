"""Work on a pet over several turns while its bag fills."""

from native_shared.common import check
from native_shared.pets import leash_state
from native_shared.treatment import (
    multi_contents,
    multi_supplies,
    native_pet_activity,
    stash_floor,
)

STAGES = (
    "first",
    "ready",
    "second",
    "third",
    "fourth",
    "done",
    "filled",
    "spilled",
    "overflow",
)


def continue_pet_activity(play, initial, folder):
    """Compare positive and negative credit, interrupted transfers and spills."""

    def state(report):
        task = report["movement"].get("pet_stash_activity")
        if task:
            # IDs can differ when a saved ground pile was imported first.
            task = {
                **task,
                "items": [
                    (i["kind"], i["quantity"], i["moves"]) for i in task["items"]
                ],
            }
        return (
            task,
            multi_contents(report),
            multi_supplies(report),
            stash_floor(report),
            leash_state(report),
        )

    for start, stage, moves in (
        ("first", "second", 100),
        ("ready", "second", 0),
        ("second", "third", 100),
        ("third", "fourth", 100),
        ("filled", "spilled", 100),
    ):
        result = play("tick-" + start, ["--load", start], "_x")
        check(
            result["elapsed_moves"] == moves and state(result) == state(initial[stage]),
            f"{start} stash tick or move credit",
        )
    for start, finish in (("first", "done"), ("filled", "overflow")):
        direct = play("direct", ["--load", start], "_x_y")
        resumed = play("resumed", ["--load", "tick-" + start], "_y")
        check(
            direct == resumed == play("single", ["--load", start], "_y")
            and direct["elapsed_moves"] == 400
            and state(direct) == state(initial[finish])
            and (folder / "direct").read_bytes() == (folder / "resumed").read_bytes(),
            f"{start} stash diverged after save or changed dropped quantities",
        )
    cancelled = play("cancelled", ["--load", "first"], "_n")
    check(
        cancelled["elapsed_moves"] == 0
        and state(cancelled) == (None, *state(initial["first"])[1:])
        and play("reopened", ["--load", "cancelled"], "") == cancelled,
        "cancelled stash took items or resumed on reload",
    )


def verify(stage):
    native_pet_activity(stage.name, stage.report, stage.source, stage.cells)


def resume(run):
    continue_pet_activity(run.play, run.initial, run.folder)
