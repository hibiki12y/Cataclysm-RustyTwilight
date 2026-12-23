"""The end of the work on a pet when little time is left."""

from native_shared.common import check
from native_shared.treatment import (
    multi_contents,
    multi_supplies,
    native_pet_activity,
    stash_floor,
)

STAGES = ("tail", "finished")


def continue_pet_tail(play, initial):
    """The two zero-cost entries follow a 250-move takeoff in the same tick."""
    task = initial["tail"]["movement"]["pet_stash_activity"]
    result = play("detached", ["--load", "tail"], "_x")
    expected = initial["finished"]
    check(
        task["credit"] == 100
        and [item["moves"] for item in task["items"]] == [250, 0, 0]
        and result["elapsed_moves"] == 0
        and "pet_stash_activity" not in result["movement"]
        and multi_contents(result) == multi_contents(expected)
        and multi_supplies(result) == multi_supplies(expected)
        and not any(item["id"] == "fanny" for item in result["item_instances"])
        and not stash_floor(result)
        and play("restored", ["--load", "detached"], "") == result,
        "the worn bag or its free contents were charged twice or left behind",
    )


def verify(stage):
    native_pet_activity(stage.name, stage.report, stage.source, stage.cells)


def resume(run):
    continue_pet_tail(run.play, run.initial)
