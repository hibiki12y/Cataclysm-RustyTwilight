"""Stages of vitamin deficiency and excess, a day later and at the boundaries."""

import json

from native_shared.common import check

STAGES = ("levels", "levels_day", "boundaries")
GFX = True
# The stored levels of BN, without zeroes.
EFFECTS = (
    "anemia",
    "hypervitaminosis",
    "hypocalcemia",
    "hypovitA",
    "hypovitB",
    "scurvy",
    "toxin_buildup",
)


def verify(stage):
    player = stage.player
    saved = {k: v for k, v in player["vitamin_levels"].items() if v}
    stomach = {k: v for k, v in player["stomach"].get("vitamins", {}).items() if v}
    world = json.loads(stage.slot.read_bytes())["game"]["state"]["world"]
    kept = world.get("vitamins", {})
    check(
        kept.get("levels", {}) == saved and kept.get("stomach", {}) == stomach,
        f"{stage.name} vitamin levels: {saved} {kept}",
    )
    expected = {
        (name, part.get("intensity", 1))
        for name in EFFECTS
        for part in player["effects"].get(name, {}).values()
    }
    actual = [
        (e["id"], e["intensity"])
        for e in stage.report.get("dormant_effects", [])
        if e["id"] in EFFECTS
    ]
    check(
        sorted(actual) == sorted(expected),
        f"{stage.name} vitamin effects: {expected} {actual}",
    )
    check(any(name == "hypocalcemia" for name, _ in expected), f"{stage.name} no stage to compare")
