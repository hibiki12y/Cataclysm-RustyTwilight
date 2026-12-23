"""A bag on a dog, from the first item to its death."""

from native_shared.common import check
from native_shared.items import check_supplies
from native_shared.pets import bag_ground, leash_state, native_bag, pet_bag

STAGES = ("before", "attached", "removed", "loaded", "unpacked", "dead")
GFX = True


def continue_bag(play, initial, folder):
    """Fit a carried bag, detach it, then empty the original loaded bag."""
    ((_, serial),) = check_supplies(initial["before"], {"fanny": 1}, carried=True)
    menu = play("choose-bag", ["--load", "before"], "_6")
    options = menu["mobility"]["bag_actions"]
    select = "a" + "]" * options.index({"attach": serial}) + "."
    fitted = play("fitted", ["--load", "choose-bag"], select)
    check(
        fitted["elapsed_moves"] == 200
        and pet_bag(fitted)
        == {**pet_bag(initial["attached"]), "native_bag": False, "bag": serial}
        and leash_state(fitted) == leash_state(initial["attached"]),
        "worn pet bag",
    )
    removed = play("off", ["--load", "fitted"], "_6a.")
    (item,) = [i for i in removed["item_instances"] if i["id"] == "fanny"]
    check(
        removed["elapsed_moves"] == 400
        and item["instance"] == serial
        and bag_ground(removed) == bag_ground(initial["removed"])
        and pet_bag(removed) == pet_bag(initial["removed"])
        and play("nonstop", ["--load", "before"], "_6" + select + "_6a.") == removed
        and (folder / "off").read_bytes() == (folder / "nonstop").read_bytes(),
        "empty bag round trip",
    )
    for name, target, cost in (
        ("attached", "removed", 200),
        ("loaded", "unpacked", 400),
    ):
        after = play("detached", ["--load", name], "_6a.")
        check(
            after["elapsed_moves"] == cost
            and bag_ground(after) == bag_ground(initial[target])
            and pet_bag(after) == pet_bag(initial[target])
            and leash_state(after) == leash_state(initial[target]),
            f"{name} remove original bag",
        )


def verify(stage):
    native_bag(stage.name, stage.report, stage.source, stage.cells)


def resume(run):
    continue_bag(run.play, run.initial, run.folder)
