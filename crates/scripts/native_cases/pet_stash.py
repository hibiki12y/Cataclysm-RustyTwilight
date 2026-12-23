"""Items that go into the bag of a dog and come back."""

from native_shared.common import check
from native_shared.items import check_supplies
from native_shared.pets import bag_ground, leash_state, native_bag, pet_bag

STAGES = ("before", "stone", "both", "selected", "restored", "empty")
GFX = True


def continue_stash(play, initial, folder):
    """Store two items, retrieve one, put it back and unload at the owner's feet."""
    kinds = {"rock": 1, "rope_6": 1}
    ids = dict(check_supplies(initial["before"], kinds, carried=True))
    previous = "before"
    keys = ""
    for stage, action, moves in (
        ("stone", "s", 112),
        ("both", "s", 230),
        ("selected", "t]", 230),
        ("restored", "s", 348),
        ("empty", "d", 548),
    ):
        slot = "played-" + stage
        step = "_6a" + action + "."
        after = play(slot, ["--load", previous], step)
        previous = slot
        keys += step
        expected = pet_bag(initial[stage])
        contents = [
            {**it, "slot": {"stored": ids[it["kind"]]}} for it in expected["contents"]
        ]
        check(
            after["elapsed_moves"] == moves
            and pet_bag(after) == {**expected, "contents": contents}
            and leash_state(after) == leash_state(initial[stage])
            and bag_ground(after) == bag_ground(initial[stage])
            and all(
                after["inventory"].get(k, 0) == initial[stage]["inventory"].get(k, 0)
                for k in kinds
            ),
            f"{stage} physical inventory, time and leash",
        )
    check(
        dict(check_supplies(after, kinds, carried=False)) == ids
        and play("nonstop", ["--load", "before"], keys) == after
        and (folder / previous).read_bytes() == (folder / "nonstop").read_bytes(),
        "resumed stash and original item identities",
    )
    second = play("retrieve", ["--load", "both"], "_6at].")
    check(
        second["elapsed_moves"] == 0
        and check_supplies(second, {"rope_6": 1}, carried=True)
        and pet_bag(second) == pet_bag(initial["selected"]),
        "retrieve a specific original slot for free",
    )
    empty = play("dump", ["--load", "both"], "_6ad.")
    check(
        empty["elapsed_moves"] == 200
        and bag_ground(empty) == bag_ground(initial["empty"])
        and pet_bag(empty) == pet_bag(initial["empty"]),
        "empty the original pack without removing it",
    )


def verify(stage):
    native_bag(stage.name, stage.report, stage.source, stage.cells)


def resume(run):
    continue_stash(run.play, run.initial, run.folder)
