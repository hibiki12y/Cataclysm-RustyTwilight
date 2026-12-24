"""Tools with a fitted modification: carried, on the ground and in a trunk."""

import json

from native_shared.common import check

STAGES = ("toolmods",)
GFX = True

FITTED = {
    "battery_ups",
    "magazine_battery_heavy_mod",
    "magazine_battery_medium_mod",
    "magazine_battery_mod",
}


def walk(value):
    """Every object in a tree of BN or CRT JSON."""
    if isinstance(value, dict):
        yield value
        for child in value.values():
            yield from walk(child)
    elif isinstance(value, list):
        for child in value:
            yield from walk(child)


def bn_mods(source, cells):
    """Each BN tool with the mods inside it and whether they can come out."""
    found = []
    for item in walk([source["player"], cells]):
        if "typeid" not in item:
            continue
        contents = item.get("contents", [])
        if isinstance(contents, dict):
            contents = contents.get("items", [])
        mods = [
            (child["typeid"], "IRREMOVABLE" in child.get("item_tags", []))
            for child in contents
            if child["typeid"] in FITTED
        ]
        if mods:
            found.append((item["typeid"], mods))
    return sorted(found)


def crt_mods(world):
    """The same from a CRT checkpoint, and every item that lies for itself."""
    tools, loose = [], []
    for row in walk(world):
        item = row.get("object")
        if not isinstance(item, dict) or "kind" not in item:
            continue
        loose.append(item["kind"])
        parts = (item.get("native") or {}).get("toolmods", [])
        if parts:
            mods = [(part["id"], part.get("fixed", False)) for part in parts]
            tools.append((item["kind"], mods))
    return sorted(tools), loose


def more_maps(names):
    """The trunk stands west of the survivor, in the next map record."""
    return [name for name in names if name != "maps/3.3.0/100.100.0.map"]


def verify(stage):
    """Every mod of the BN save stays in its tool, and none becomes an item."""
    expected = bn_mods(stage.source, stage.cells)
    check(len(expected) == 6, f"BN tool mods {expected}")
    world = json.loads(stage.slot.read_bytes())["game"]["state"]["world"]
    tools, loose = crt_mods(world)
    check(tools == expected, f"CRT tool mods {tools}, BN {expected}")
    check(not FITTED.intersection(loose), f"mods left loose: {loose}")
    check(loose.count("medium_battery_cell") == 1, f"the flashlight cell: {loose}")
    return expected
