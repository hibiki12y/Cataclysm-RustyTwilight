"""Natural armor and attacks of an imported mutant beside a zombie."""

import json

from native_shared.common import check

STAGES = ("natural_body",)
# The BN test builds a real map.
GFX = True
# Strength 8 with curled horns in the BN capture: 36 bashing damage.
HORNS = [{"kind": "bash", "raw": 36}]


def world(slot):
    return json.loads(slot.read_bytes())["game"]["state"]["world"]


def verify(stage):
    traits = stage.player["mutations"]
    check({"SCALES", "HORNS_CURLED"} <= set(traits), f"BN traits {list(traits)}")
    check(world(stage.slot)["mutations"].get("body"), "no natural body rules")
    (zombie,) = stage.report["monsters"]
    check(zombie["hp"] == 80, f"zombie health {zombie['hp']}, BN 80")


def resume(run):
    """Strike the zombie until the horns hit, then wait for a blow on the scales."""
    previous, horns, scales = "natural_body", False, False
    for turn in range(60):
        name = f"strike_{turn}"
        run.play(name, ["--load", previous], "." if horns else "d")
        previous = name
        report = world(run.folder / name)["combat"].get("report") or {}
        for attack in report.get("attacks", []):
            rows = attack.get("damage", [])
            if (made := attack.get("mutation")) and rows:
                check(made["id"] == "HORNS_CURLED", f"natural attack {made}")
                found = [{k: row[k] for k in ("kind", "raw")} for row in rows]
                check(found == HORNS, f"horns {found}, BN {HORNS}")
                horns = True
            # BN takes 3 from each physical type on the torso and the arms.
            # The guard of the arms can take more before the scales do.
            if attack["defender"] == "player" and attack.get("part") in (
                "torso",
                "arm_l",
                "arm_r",
            ):
                for row in rows:
                    blocked = row["blocked"]
                    # Scaled contact attacks (e.g. zombie bite) apply
                    # share.factor after natural armor, so blocked can round
                    # down to 2; still require an unscaled blocked == 3 blow.
                    check(blocked >= min(row["raw"], 2), f"scales on {row}")
                    scales = scales or blocked == 3
        if horns and scales:
            break
    check(horns and scales, f"horns {horns}, scales {scales}")
    run.say("Verified the horns and the scales of BN after the import")
