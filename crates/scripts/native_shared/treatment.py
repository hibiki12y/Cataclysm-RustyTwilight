"""Bandages and other work on a pet with a full bag."""

from native_shared.common import check
from native_shared.pets import pet_bag, pet_duration


def multi_supplies(report):
    """Ammo uses rounds, food uses portions and bandages use ordinary charges."""
    return sorted(
        (it["id"], it["pack_charges"])
        for it in report["item_instances"]
        if not it["equipped"] and it["position"] is None
    )


def multi_contents(report):
    return [
        (it["kind"], it["count"], it["weight_mg"], it["volume_ml"])
        for it in pet_bag(report)["contents"]
    ]


def native_pet_multi(stage, report, source, ground=()):
    """Use BN charge counts to check every slot, including duplicate items."""
    (dog,) = source["active_monsters"]
    bag = pet_bag(report)
    weight = {
        "fanny": 272000,
        "bandages": 70000,
        "9mm": 7000,
        "chocolate": 34000,
        "rope_6": 216000,
        "rock": 500000,
    }
    stack = {"bandages": 9, "9mm": 50, "chocolate": 3}
    expected = []
    for item in dog["inv"]:
        kind = item["typeid"]
        n = 1 if kind == "fanny" else item["charges"]
        batch = stack.get(kind, 1)
        ml = 360 if kind == "rope_6" else (250 * n + batch - 1) // batch
        expected.append((kind, n, weight[kind] * n, ml))
    check(
        multi_contents(report) == expected
        and bag["kind"] == dog["storage_item"]["typeid"] == "fanny"
        and bag["native_bag"]
        and bag["capacity_ml"] == 3000
        and bag["weight_mg"] == 272000 + sum(row[2] for row in expected)
        and bag["volume_ml"] == sum(row[3] for row in expected)
        and [entry["slot"] for entry in bag["contents"]]
        == [{"native": i} for i in range(len(expected))]
        and multi_supplies(report)
        == sorted((it["typeid"], it["charges"]) for it in source["player"]["inv"])
        and stash_floor(report) == sorted(ground),
        f"{stage} partial stacks, cargo weight, volume and remaining supplies",
    )


def stash_floor(report):
    x, y = report["player"]
    return sorted(
        (
            item["id"],
            item["pack_charges"],
            item["position"][0] - x,
            item["position"][1] - y,
        )
        for item in report["item_instances"]
        if item["position"] is not None
    )


def native_pet_activity(stage, report, source, cells):
    """Resolve each queued BN item reference and compare the exact live balance."""
    player = source["player"]
    (dog,) = source["active_monsters"]
    x, y, z = player["abs_pos"]
    ground = []
    for cell in cells:
        sx, sy, sz = cell["coordinates"]
        pile = cell.get("items", [])
        for index in range(0, len(pile), 3):
            dx, dy, items = pile[index : index + 3]
            ground.extend(
                (item["typeid"], item["charges"], sx * 12 + dx - x, sy * 12 + dy - y)
                for item in items
                if sz == z
            )
    native_pet_multi(stage, report, source, ground)
    job = player["activity"]
    task = report["movement"].get("pet_stash_activity")
    if stage in ("done", "overflow", "finished"):
        check(
            task is None
            and job["type"] == "ACT_NULL"
            and not pet_duration(dog, "ai_waiting"),
            f"{stage} finished stash",
        )
        return
    actor = job["actor"]["actor_data"]
    target = [
        n + offset for n, offset in zip(player["abs_pos"], actor["relpos"], strict=True)
    ]
    # Each inventory stack in this fixture has a different kind. BN safe
    # references are u64 values, independent of the IDs assigned by CRT.
    source_items = player["inv"] + player["worn"]
    by_id = {item["id"]: item["typeid"] for item in source_items if "id" in item}
    carried = {
        item["id"]: item["instance"]
        for item in report["item_instances"]
        if item["position"] is None
    }
    items = [
        dict(id=carried[by_id[ref]], kind=by_id[ref], quantity=quantity, moves=moves)
        for ref, quantity, moves in actor["items"]
    ]
    check(
        job["type"] == job["actor"]["actor_type"] == "ACT_STASH"
        and target == dog["pos_abs"]
        and len(carried) == len(source_items)
        and task
        == dict(
            at=target,
            credit=player["moves"],
            waiting_seconds=pet_duration(dog, "ai_waiting"),
            remaining_moves=sum(item["moves"] for item in items),
            items=items,
        ),
        f"{stage} queued stacks, target, credit or waiting duration",
    )
