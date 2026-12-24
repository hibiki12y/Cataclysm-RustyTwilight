"""The zone manager: one zone of each kind, switched off step by step and edited."""

import json

from native_shared.common import check

# The zones that each save has switched off, from the full list to the last one.
OFF = {
    "zoned": (),
    "second": ("Fruit", "Woodpile", "Morgue", "Cooler", "Cart"),
    "third": ("Bar", "Planks", "Shed", "Rocks"),
    "food": ("Cellar",),
    "dump": ("Kitchen",),
    "none": ("Dump",),
}
STAGES = ("empty", *OFF, "edited", "straight", "turned")
GFX = True


def zones(slot):
    """The zones of a checkpoint in their order. CRT adds a number to each one."""
    world = json.loads(slot.read_bytes())["game"]["state"]["world"]
    rows = world.get("loot_zones", {}).get("zones", [])
    ids = {row.pop("id") for row in rows}
    check(len(ids) == len(rows), "two zones with one number")
    return rows


def number(slot, name):
    world = json.loads(slot.read_bytes())["game"]["state"]["world"]
    (row,) = [row for row in world["loot_zones"]["zones"] if row["name"] == name]
    return row["id"]


def options(row):
    """What a zone asks besides its squares. BN writes it beside the other fields."""
    fields = {
        "LOOT_CUSTOM": lambda: {"filter": row["mark"]},
        "FARM_PLOT": lambda: {"plot": {key: row[key] for key in ("seed", "mark")}},
        "CONSTRUCTION_BLUEPRINT": lambda: {
            "blueprint": {key: row[key] for key in ("group", "index", "mark", "layout")}
        },
        "LOOT_CATEGORIES": lambda: {"categories": row["categories"]},
    }.get(row["type"])
    return {"options": fields()} if fields else {}


def bn_zones(world):
    """The zones that BN keeps beside the save. The cart keeps its own zone."""
    files = list(world.glob("*.zones.json"))
    if not files:
        return []
    (file,) = files
    rows = json.loads(file.read_bytes())
    check(
        not any(row["is_vehicle"] or row["invert"] or row["dimension"] for row in rows),
        "a kind of BN zone that this scenario does not compare",
    )
    return [as_crt(row) for row in rows]


def as_crt(row):
    return {
        "name": row["name"],
        "kind": row["type"],
        **{key: row[key] for key in ("faction", "enabled", "start", "end")},
        **options(row),
    }


def verify(stage):
    # BN keeps the zone of the cart in the vehicle. CRT lists it after the others.
    carried = [
        as_crt(row["zone"])
        for cell in stage.cells
        for vehicle in cell["vehicles"]
        for row in vehicle["zones"]
    ]
    actual, expected = zones(stage.slot), bn_zones(stage.world) + carried
    check(actual == expected, f"{stage.name} zones: {actual}, BN {expected}")
    count = {"empty": 0, "edited": 13, "straight": 15, "turned": 15}
    check(len(actual) == count.get(stage.name, 15), f"{stage.name} number of zones")
    carts = [(row["name"], row["enabled"]) for row in carried]
    gone = stage.name in ("empty", "edited", "straight", "turned")
    check(
        carts == ([] if gone else [("Cart", stage.name == "zoned")]),
        f"{stage.name} zone on the cart: {carts}",
    )


def resume(run):
    """Make the changes of the BN test in the zone manager and get the same lists."""

    def change(start, keys, slot):
        report = run.play(slot, ["--load", start], keys)
        check(report["elapsed_moves"] == 0, f"{slot}: a zone change took time")
        return zones(run.folder / slot)

    first = run.folder / "zoned"
    start = "zoned"
    for stage, names in OFF.items():
        keys = "".join(f"{{zones:{number(first, name)}:a}}" for name in names)
        actual, expected = (
            change(start, keys, f"off_{stage}"),
            zones(run.folder / stage),
        )
        check(actual == expected, f"{stage} in CRT: {actual}, BN {expected}")
        start = f"off_{stage}"

    x, y = run.initial["zoned"]["player"]
    keys = "".join(
        f"{{zones:{number(first, name)}:{deed}}}"
        for name, deed in (
            ("Kitchen", f"name={b'Pantry'.hex()}"),
            ("Field", f"kind={b'NO_AUTO_PICKUP'.hex()}"),
            ("Rocks", "u"),
            ("Morgue", f"@{x + 2}.{y - 3}-{x + 3}.{y - 3}"),
            ("Dump", "x"),
            ("Cart", "x"),
        )
    )
    actual, expected = change("zoned", keys, "changed"), zones(run.folder / "edited")
    check(actual == expected, f"edited in CRT: {actual}, BN {expected}")

    waited = run.play("waited", ["--load", "changed"], "..")
    check(
        waited["elapsed_moves"] > 0 and zones(run.folder / "waited") == expected,
        "zones after waiting",
    )
    run.say("Verified the same zone changes in CRT and BN")
