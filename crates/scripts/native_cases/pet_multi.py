"""Several bandages for a pet with a full bag."""

from native_shared.common import check
from native_shared.pets import bag_ground, leash_state, pet_bag
from native_shared.treatment import multi_contents, multi_supplies, native_pet_multi

STAGES = ("before", "bandages", "mixed_4", "crowded", "partial_1")


def continue_pet_multi(play, initial, folder):
    """Drive one split, an unsorted batch and a bag with only 82 ml left."""

    def stash(start, stage, selected, cost, skip=()):
        opened = play("choose", ["--load", start], "_6am")
        menu = opened["mobility"]
        ids = {
            item["id"]: item["instance"]
            for item in opened["item_instances"]
            if not item["equipped"]
        }
        rows = [entry["id"] for entry in menu["stash_items"]]
        counts = {entry["id"]: entry["count"] for entry in menu["stash_items"]}
        index = rows.index(menu["stash"]["cursor"])
        keys = ""
        choices = []
        for kind, quantity in selected:
            item_id = ids[kind]
            target = rows.index(item_id)
            keys += "]" * (target - index) + "[" * (index - target)
            keys += "x" if counts[item_id] == quantity else str(quantity)
            choices.append({"id": item_id, "count": quantity})
            index = target
        pending = play("planned", ["--load", "choose"], keys)
        preview = pending["mobility"]["stash_preview"]
        original = pet_bag(opened)
        expected = initial[stage]
        bag = pet_bag(expected)
        skipped = [
            choice for choice in choices if choice["id"] in [ids[k] for k in skip]
        ]
        accepted = [choice for choice in choices if choice not in skipped]
        check(
            pending["mobility"]["stash"]["selected"] == choices
            and sorted(preview["accepted"], key=lambda item: item["id"])
            == sorted(accepted, key=lambda item: item["id"])
            and preview["skipped"] == skipped
            and preview["moves"] == cost
            and preview["weight_mg"] == bag["weight_mg"] - original["weight_mg"]
            and preview["volume_ml"] == bag["volume_ml"] - original["volume_ml"]
            and pet_bag(pending) == original
            and pending["elapsed_moves"] == opened["elapsed_moves"],
            f"{stage} preview changed cargo or miscalculated the selected amounts",
        )
        after = play("done-" + stage, ["--load", "planned"], ".")
        check(
            after["elapsed_moves"] == opened["elapsed_moves"] + cost
            and multi_contents(after) == multi_contents(expected)
            and multi_supplies(after) == multi_supplies(expected)
            and leash_state(after) == leash_state(expected)
            and not bag_ground(after),
            f"{stage} stash order, quantities or cost",
        )
        return "_6am" + keys + "."

    keys = stash("before", "bandages", [("bandages", 2)], 102)
    keys += stash(
        "done-bandages",
        "mixed_4",
        [("rope_6", 1), ("chocolate", 2), ("rock", 1), ("9mm", 7)],
        439,
    )
    straight = play("straight", ["--load", "before"], keys)
    check(
        straight["elapsed_moves"] == 541
        and (folder / "straight").read_bytes()
        == (folder / "done-mixed_4").read_bytes(),
        "saving the selection changed the completed batch",
    )
    stash(
        "crowded",
        "partial_1",
        [("9mm", 43), ("bandages", 1), ("chocolate", 1)],
        101,
        ("9mm", "chocolate"),
    )
    # The first and last native slots are both bandages, with different counts.
    retrieved = play("retrieved", ["--load", "partial_1"], "_6at" + "]" * 11 + ".")
    check(
        retrieved["elapsed_moves"] == 0
        and multi_supplies(retrieved) == multi_supplies(initial["crowded"])
        and multi_contents(retrieved) == multi_contents(initial["crowded"])
        and pet_bag(retrieved)["contents"][0]["slot"] == {"native": 0}
        and play("reloaded", ["--load", "retrieved"], "") == retrieved
        and (folder / "retrieved").read_bytes() == (folder / "reloaded").read_bytes(),
        "retrieving one bandage changed the first stack or lost the chosen slot",
    )


def verify(stage):
    native_pet_multi(stage.name, stage.report, stage.source)


def resume(run):
    continue_pet_multi(run.play, run.initial, run.folder)
