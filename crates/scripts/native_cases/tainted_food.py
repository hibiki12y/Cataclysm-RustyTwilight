"""Poisoned, hallucinogenic, radioactive and dirty food, and tainted tanks."""

import json

from native_shared.common import check

STAGES = ("tainted", "eaten")

MARKS = {
    "DIRTY": "dirty",
    "HIDDEN_POISON": "hidden_poison",
    "HIDDEN_HALLU": "hidden_hallu",
    "RADIOACTIVE": "radioactive",
}


def taint(poison, tags):
    """BN's poison number and the flags of one item or liquid."""
    return poison or 0, tuple(sorted(MARKS[t] for t in tags if t in MARKS))


def bn_food(player):
    found = set()
    for item in player["inv"]:
        inside = item.get("contents", {}).get("items", [])
        for one in inside or [item]:
            row = taint(one.get("poison"), one.get("item_tags", []))
            if row != taint(0, []):
                found.add((one["typeid"], *row))
    return found


def crt_food(slot):
    world = json.loads(slot.read_bytes())["game"]["state"]["world"]
    found = set()
    for record in world["inventory"]["carried"]:
        item = record["object"]
        if liquid := item.get("liquid"):
            kind = liquid[1]
            poison = item.get("water_poison")
            marks = item.get("water_marks", {})
        else:
            kind = item["kind"]
            native = item.get("native") or {}
            poison = native.get("poison")
            marks = native.get("marks", {})
        row = poison or 0, tuple(sorted(name for name, on in marks.items() if on))
        if row != taint(0, []):
            found.add((kind, *row))
    return found


def bn_tanks(cells):
    return sorted(
        (i["charges"], *taint(i.get("poison"), i.get("item_tags", [])))
        for cell in cells
        for vehicle in cell.get("vehicles", [])
        for part in vehicle["parts"]
        if part["id"] == "tank_medium"
        for i in part["base"]["contents"]["items"]
    )


def crt_tanks(report):
    tanks = []
    for vehicle in report["vehicles"]:
        for part in vehicle["parts"]:
            if part["part"] != "tank_medium":
                continue
            liquid = part.get("liquid") or {}
            marks = liquid.get("marks", {})
            names = tuple(sorted(name for name, on in marks.items() if on))
            tanks.append((part["charges"], liquid.get("poison", 0), names))
    return sorted(tanks)


def verify(stage):
    bn, crt = bn_food(stage.player), crt_food(stage.slot)
    check(bn == crt, f"{stage.name} tainted food: BN {bn}, CRT {crt}")
    check(len(bn) == 6, f"{stage.name} capture holds {bn}")
    tanks, shown = bn_tanks(stage.cells), crt_tanks(stage.report)
    check(len(tanks) == 3, f"{stage.name} capture tanks {tanks}")
    # A tank of clean water holds no record of its own.
    check(tanks == shown, f"{stage.name} tanks: BN {tanks}, CRT {shown}")
