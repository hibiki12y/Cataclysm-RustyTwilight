"""Monsters against the vehicles of the survivor.

The capture calls the BN actions and saves directly after each of them: a hulk
that hit a closed car door, a zombie too weak for it, six zombies that add
their force, a zombie that climbed onto the bed of a pickup and a brute that
shoved a motorcycle. CRT imports each save, waits, and the monster goes on as
BN's would.
"""

import json

from native_shared.common import check

STAGES = ("closed", "weak", "crowd", "bed", "shove")
GFX = True
WAITS = "........"


def state(slot):
    """The vehicles in a checkpoint, as the health of each part and the origin."""
    world = json.loads(slot.read_bytes())["game"]["state"]["world"]
    fleet = world["vehicles"]["vehicles"]
    health = [part["hp"] for car in fleet for part in car["parts"]]
    return health, [car["origin"] for car in fleet]


def places(report):
    return sorted(tuple(m["position"]) for m in report["monsters"])


def verify(stage):
    before, origin = state(stage.slot)
    moved = stage.slot.with_name(f"{stage.name}_moved")
    later = stage.play(moved, ["--load", stage.slot], WAITS)
    after, moved_origin = state(moved)
    lost = sum(before) - sum(after)
    for report in (stage.report, later):
        squares = places(report)
        check(
            len(set(squares)) == len(squares) and tuple(report["player"]) not in squares,
            f"{stage.name}: two creatures on one square {squares}",
        )
    if stage.name in ("closed", "crowd"):
        check(lost > 0, f"{stage.name}: the door lost nothing")
    elif stage.name == "weak":
        check(lost == 0, f"weak: a zombie broke {lost} of a car door")
    elif stage.name == "shove":
        check(origin != moved_origin, f"shove: the motorcycle stayed at {origin}")
    again = stage.play(moved.with_name(f"{stage.name}_again"), ["--load", moved], "")
    check(again == later, f"{stage.name} changed after a reload")
