"""Damage in thousandths: a gun, its magazine, a vessel with water, a jacket and knives.

BN keeps damage as an integer in thousandths of one step. CRT keeps the whole
step in the item and what lies beyond it in `native.wear`, so the exact value
is `damage * 1000 + wear`. The capture hurts items, takes the magazine out of
the gun and the water out of the bottle, hurts them again and repairs a jacket.
"""

import json

from native_shared.common import check

STAGES = ("partial", "separated", "damaged", "repaired")
GFX = True

KINDS = {"glock_19", "glockmag", "bottle_plastic", "jacket_leather", "knife_combat"}


def walk(value):
    """Every object in a tree of BN or CRT JSON."""
    if isinstance(value, dict):
        yield value
        for child in value.values():
            yield from walk(child)
    elif isinstance(value, list):
        for child in value:
            yield from walk(child)


def bn_damage(source, cells):
    """Each hurt BN item of the capture, with its damage in thousandths.

    A negative value is a reinforcement, which CRT keeps apart from damage.
    """
    found = []
    for item in walk([source["player"], cells]):
        kind = item.get("typeid")
        damage = item.get("damaged", 0)
        if kind in KINDS and damage > 0:
            found.append((kind, damage))
    return sorted(found)


def crt_damage(world):
    """The same from a CRT checkpoint: one entry for each physical id."""
    found = {}
    for item in walk(world):
        if item.get("kind") not in KINDS or "id" not in item:
            continue
        wear = (item.get("native") or {}).get("wear", 0)
        damage = item.get("damage", 0) * 1000 + wear
        if damage > 0:
            found[item["id"]] = (item["kind"], damage)
    return sorted(found.values())


def verify(stage):
    """Every thousandth of the BN save is in the import, also off the gun and the bottle."""
    expected = bn_damage(stage.source, stage.cells)
    check(expected, f"{stage.name}: the capture hurt nothing")
    world = json.loads(stage.slot.read_bytes())["game"]["state"]["world"]
    found = crt_damage(world)
    check(found == expected, f"{stage.name}: CRT damage {found}, BN {expected}")
    check(
        any(damage % 1000 for _, damage in found),
        f"{stage.name}: no partial wear came through: {found}",
    )
    return expected
