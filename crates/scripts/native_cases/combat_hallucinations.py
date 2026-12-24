"""Hallucination monsters captured by tests/rusty_twilight/combat_hallucinations_test.cpp."""

import json

from native_shared.common import check

STAGES = ("visions", "struck", "beside_wasp")


def checkpoint_monsters(stage):
    world = json.loads(stage.slot.read_bytes())["game"]["state"]["world"]
    monsters = []
    for zone in world.get("zones", {}).values():
        monsters.extend(zone.get("monsters", []))
    return monsters


def verify(stage):
    name = stage.name
    monsters = checkpoint_monsters(stage)
    if name == "visions":
        hallu = [m for m in monsters if m.get("hallucination") is not None]
        check(len(hallu) >= 1, f"{name}: expected imported hallucination(s), got {monsters}")
    elif name == "struck":
        check(stage.report.get("kills", 0) == 0, f"{name}: hallucination must not add kill count")
    elif name == "beside_wasp":
        check(
            any(m.get("kind") == "mon_wasp" for m in monsters),
            f"{name}: expected mon_wasp alongside hallucination",
        )
