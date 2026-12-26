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
# Timed waits halt after 1 s when a nearby hostile is visible (WAIT_DANGER_INTERRUPT),
# so repeat `~1` enough times for both fast hulks (130 speed) and slower zombie crowds
# (70 speed) to clear their initial move debt and land a bash.
WAITS = "~1" * 5


def state(slot):
    """The vehicles in a checkpoint, as part (id, hp) pairs and origins."""
    world = json.loads(slot.read_bytes())["game"]["state"]["world"]
    fleet = world["vehicles"]["vehicles"]
    parts = [(part["part"], part["hp"]) for car in fleet for part in car["parts"]]
    return parts, [car["origin"] for car in fleet]


def places(report):
    return sorted(tuple(m["position"]) for m in report["monsters"])


def verify(stage):
    before, origin = state(stage.slot)
    moved = stage.slot.with_name(f"{stage.name}_moved")
    later = stage.play(moved, ["--load", stage.slot], WAITS)
    after, moved_origin = state(moved)
    lost = sum(hp for _, hp in before) - sum(hp for _, hp in after)
    door_lost = sum(
        b_hp - a_hp
        for (name, b_hp), (_, a_hp) in zip(before, after)
        if name.startswith(("door", "frame"))
    )
    for report in (stage.report, later):
        squares = places(report)
        check(
            len(set(squares)) == len(squares) and tuple(report["player"]) not in squares,
            f"{stage.name}: two creatures on one square {squares}",
        )
    if stage.name in ("closed", "crowd"):
        check(lost > 0, f"{stage.name}: the door lost nothing")
    elif stage.name == "weak":
        # With combat-monster-gait a lone zombie beside a car door may also
        # hit the adjacent windshield (resistance 0), but never a door or frame.
        check(door_lost == 0, f"weak: a zombie broke {door_lost} of a car door or frame")
    elif stage.name == "shove":
        check(origin != moved_origin, f"shove: the motorcycle stayed at {origin}")
    again = stage.play(moved.with_name(f"{stage.name}_again"), ["--load", moved], "")
    check(again == later, f"{stage.name} changed after a reload")
