"""Barding on a dog that also carries a bag."""

from native_shared.common import check
from native_shared.items import check_supplies
from native_shared.pets import bag_ground, leash_state, native_bag, pet_bag, stair_dogs

LEATHER_BARDING = "leather_armor_small_quadruped"
ACID_BARDING = "acidchitin_armor_small_quadruped"
STAGES = ("crowded", "before", "equipped", "removed", "resistant", "dead")
GFX = True


def pet_armor(report):
    (dog,) = stair_dogs(report)
    return dog["pet_armor"]


def native_armor(stage, report, source, cells):
    """Check the worn slot, pack and resistance values measured by the native test."""
    if stage == "dead":
        native_bag(stage, report, source, cells)
        check_supplies(report, {ACID_BARDING: 1}, carried=True)
        return
    (dog,) = source["active_monsters"]
    gear = dog.get("armor_item")
    kind = gear["typeid"] if gear else None
    weight, protection = {
        None: (0, {}),
        LEATHER_BARDING: (3000000, {"bash": 8, "cut": 8, "stab": 6, "bullet": 8}),
        ACID_BARDING: (
            5362000,
            {"bash": 15, "cut": 15, "stab": 12, "bullet": 15, "acid": 7, "heat": 2},
        ),
    }[kind]
    native_bag(stage, report, source, cells, weight)
    armor = pet_armor(report)
    check(
        armor["kind"] == kind
        and armor["equipped"]
        == armor["native_armor"]
        == ("monster_armor" in dog["effects"])
        == (gear is not None)
        and (not gear or gear["item_vars"]["pet_armor"] == "true")
        and armor["armor"] is None
        and armor["protection"] == protection
        and armor["weight_mg"] == pet_bag(report)["weight_mg"] == 772000 + weight
        and armor["capacity_mg"] == 9000000
        and pet_bag(report)["volume_ml"] == 250,
        f"{stage} separate armor, cargo and protection",
    )


def continue_armor(play, initial, folder):
    """Equip from inventory or the floor. Removing armor leaves it with the dog."""
    choice = "_6i."
    armor = pet_armor(initial["equipped"])
    for stage in ("crowded", "before", "removed"):
        ((_, serial),) = check_supplies(
            initial[stage], {LEATHER_BARDING: 1}, carried=stage == "before"
        )
        fitted = play("fitted", ["--load", stage], choice)
        check(
            fitted["elapsed_moves"] == 200
            and pet_armor(fitted) == {**armor, "native_armor": False, "armor": serial}
            and pet_bag(fitted) == pet_bag(initial["equipped"])
            and leash_state(fitted) == leash_state(initial["equipped"])
            and not bag_ground(fitted),
            f"{stage} fit the selected suit",
        )
        removed = play("unfitted", ["--load", "fitted"], choice)
        check(
            removed["elapsed_moves"] == 400
            and pet_armor(removed) == pet_armor(initial["removed"])
            and pet_bag(removed) == pet_bag(initial["removed"])
            and bag_ground(removed) == bag_ground(initial["removed"])
            and check_supplies(removed, {LEATHER_BARDING: 1}, carried=False)
            == {(LEATHER_BARDING, serial)},
            f"{stage} drop the same suit at the pet's feet",
        )
    check(
        play("nonstop", ["--load", "removed"], choice * 2) == removed
        and (folder / "nonstop").read_bytes() == (folder / "unfitted").read_bytes(),
        "resumed armor change",
    )
    dropped = play("drop-native", ["--load", "equipped"], choice)
    check(
        dropped["elapsed_moves"] == 200
        and bag_ground(dropped) == bag_ground(initial["removed"])
        and pet_armor(dropped) == pet_armor(initial["removed"])
        and pet_bag(dropped) == pet_bag(initial["removed"]),
        "detach the native suit while keeping the loaded bag",
    )


def verify(stage):
    native_armor(stage.name, stage.report, stage.source, stage.cells)


def resume(run):
    continue_armor(run.play, run.initial, run.folder)
