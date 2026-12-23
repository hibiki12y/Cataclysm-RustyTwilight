"""Hearing: the deafness that BN gives to shots and blasts survives the import."""

from native_shared.common import check

STAGES = (
    "rested",
    "shot_bare",
    "shot_twice",
    "shot_plugs",
    "tac50_plugs",
    "deafened",
    "deafened_again",
    "boom_bare",
)
GFX = True


def deaf(report):
    """The moves and the level of the deafness, if there is one."""
    rows = report["tactics"].get("native_modifiers", [])
    found = [
        (row["remaining_moves"], row["intensity"])
        for row in rows
        if row["id"] == "deaf"
    ]
    return found[0] if found else None


def bn_deaf(player):
    for row in player["effects"].get("deaf", {}).values():
        return row["duration"] * 100, row["intensity"]
    return None


def verify(stage):
    actual, expected = deaf(stage.report), bn_deaf(stage.player)
    check(actual == expected, f"{stage.name} deaf: {actual}, BN {expected}")
    # BN is deaf from the third level on.
    silent = expected is not None and expected[1] > 2
    check(
        stage.report["senses"].get("deaf", False) == silent,
        f"{stage.name} hears: {stage.report['senses']}",
    )
    return expected


def resume(run):
    """The deafness of an imported survivor goes on to fade."""
    for stage in ("shot_bare", "deafened"):
        report = run.play("waited", ["--load", stage], ".")
        moves, _ = run.expected[stage]
        left = deaf(report)
        check(
            left is not None and left[0] == moves - report["elapsed_moves"],
            f"{stage} after a wait: {left}",
        )
    run.say("Verified that imported deafness fades")
