"""Dogs and other pets beside the survivor."""

from native_shared.common import check


def pet_bag(report):
    (dog,) = stair_dogs(report)
    return dog["bag"]


def bag_ground(report):
    x, y = report["player"]
    return sorted(
        (i["id"], i["position"][0] - x, i["position"][1] - y)
        for i in report["item_instances"]
        if i["position"] is not None
    )


def pet_duration(dog, effect):
    rows = dog["effects"].get(effect)
    if not rows:
        return 0
    (row,) = rows.values()
    return row["duration"]


def check_lesson(actual, expected, work):
    """The BN fixture advances the lesson alone. CRT also simulates cold exposure."""
    speed = actual["load"]["speed"]

    # At DEX 8 the current speed is also the amount of work per second.
    # On this cold night the trainer slows from 100 as the lesson progresses.
    def elapsed(moves):
        return (moves + speed - 1) // speed * 100

    reference = expected["mobility"]["training_preview"]
    check(
        work <= actual["elapsed_moves"] <= elapsed(work)
        and actual["elapsed_moves"] % 100 == 0
        and actual["mobility"]["training_preview"]
        == dict(reference, elapsed_moves=elapsed(reference["moves"])),
        "training work, elapsed time and next lesson estimate",
    )


def native_bag(stage, report, source, cells, armor_weight=0):
    """Read the bag, loose inventory, leash and ground from separate BN records."""
    x, y, z = source["player"]["abs_pos"]
    ground = []
    for cell in cells:
        sx, sy, sz = cell["coordinates"]
        pile = cell.get("items", [])
        for i in range(0, len(pile), 3):
            dx, dy, items = pile[i : i + 3]
            ground.extend(
                (it["typeid"], sx * 12 + dx - x, sy * 12 + dy - y)
                for it in items
                if sz == z
            )
    if stage == "crowded":
        # CRT places excess inventory at the owner's feet when only the jacket fits.
        (overflow,) = source["player"]["inv"]
        ground.append((overflow["typeid"], 0, 0))
    check(bag_ground(report) == sorted(ground), f"{stage} pet equipment and floor")
    if stage == "dead":
        check(
            not source["active_monsters"]
            and not stair_dogs(report)
            and len(ground) == 5,
            "pet death dropped gear, contents and corpse",
        )
        return
    (dog,) = source["active_monsters"]
    gear = dog.get("storage_item")
    bag = pet_bag(report)
    contents = [it["typeid"] for it in dog["inv"]]
    weight = {"rock": 500000, "rope_6": 216000}
    volume = {"rock": 250, "rope_6": 360}
    supplies = [it["typeid"] for it in source["player"]["inv"]]
    check(
        all(
            report["inventory"].get(kind, 0) == supplies.count(kind) for kind in weight
        ),
        f"{stage} player supplies",
    )
    check(
        bag["equipped"]
        == ("has_bag" in dog["effects"])
        == bag["native_bag"]
        == (gear is not None)
        and bag["bag"] is None
        and bag["kind"] == (gear["typeid"] if gear else None)
        and [it["kind"] for it in bag["contents"]] == contents
        and bag["capacity_ml"] == (3000 if gear else 0)
        and bag["capacity_mg"] == 9000000
        and bag["weight_mg"]
        == armor_weight + (272000 if gear else 0) + sum(weight[it] for it in contents)
        and bag["volume_ml"] == sum(volume[it] for it in contents)
        and leash_state(report)["native_rope"]
        and leash_state(report)["tied"]
        and dog["tied_item"]["typeid"] == "rope_6_plastic",
        f"{stage} independent bag and leash slots",
    )


def nearby_companions(report):
    """Match companions by position relative to the player, independent of load order."""
    x, y = report["player"]
    return sorted(
        (
            m["position"][0] - x,
            m["position"][1] - y,
            m["id"],
            m.get("name", ""),
            m["hp"],
            m.get("docile", False),
        )
        for m in report["monsters"]
    )


def leash_state(report):
    (dog,) = stair_dogs(report)
    return dog["leash"]


def stair_dogs(report):
    """Use the pet's proper name to distinguish it from the unnamed mission dog."""
    return [m for m in report["monsters"] if m["id"] == "mon_dog"]
