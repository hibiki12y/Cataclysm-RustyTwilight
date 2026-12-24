"""Sealed tin cans with solid food, aging while sealed, unloading and eating."""

import json

from native_shared.common import check

STAGES = ("sealed", "aged", "opened", "opened_day", "eaten")
GFX = True
KEYS = ""
# CRT omits `loose` when a food pack holds its full default servings.
DEFAULT_CHARGES = {"can_beans": 2, "dogfood": 1}


def cans_in(rows):
    """(outer_id, ((child_id, charges), ...)) for every tin can in `rows`."""
    found = []
    for row in rows:
        if row["typeid"] not in ("can_medium", "can_medium_unsealed"):
            continue
        contents = row.get("contents") or {}
        items = contents.get("items", []) if isinstance(contents, dict) else contents
        inner = tuple(
            sorted((child["typeid"], child.get("charges", 1)) for child in items)
        )
        found.append((row["typeid"], inner))
    return sorted(found)


def crt_cans(slot):
    world = json.loads(slot.read_bytes())["game"]["state"]["world"]
    found = []

    def walk(value):
        if isinstance(value, dict):
            obj = value.get("object")
            if isinstance(obj, dict) and obj.get("kind") in (
                "can_medium",
                "can_medium_unsealed",
            ):
                inner = tuple(
                    sorted(
                        (
                            c["object"]["kind"],
                            c.get("loose")
                            or c["object"].get("charges")
                            or DEFAULT_CHARGES.get(c["object"]["kind"], 1),
                        )
                        for c in value.get("contents", [])
                    )
                )
                found.append((obj["kind"], inner))
            for part in value.values():
                walk(part)
        elif isinstance(value, list):
            for part in value:
                walk(part)

    walk(world)
    return sorted(found)


def bn_carried_cans(player):
    return cans_in(player.get("inv", []))


def verify(stage):
    bn_inv = bn_carried_cans(stage.player)
    bn_floor = cans_in(
        [
            item
            for cell in stage.cells
            for row in cell.get("items", [])
            if isinstance(row, list)
            for item in row
        ]
    )
    bn_all = sorted(bn_inv + bn_floor)
    crt_all = crt_cans(stage.slot)
    check(bn_all == crt_all, f"{stage.name} cans: BN {bn_all}, CRT {crt_all}")
    if stage.name in ("sealed", "aged"):
        check(
            all(kind == "can_medium" and len(inner) == 1 for kind, inner in crt_all),
            f"{stage.name} expected sealed cans: {crt_all}",
        )
        check(len(crt_all) == 4, f"{stage.name} expected 4 cans: {crt_all}")
