"""Monsters with a wander goal, a drag target, a summon limit and a stair queue."""

import json

from native_shared.common import check

STAGES = ("wander", "summon", "drag", "stairs")
GFX = True
# The first monster of each stage is the one that the case is about.
SUMMON_TURNS = 3
DRAGGER = 1  # the survivor's id in the capture


def imported(stage):
    """The pursuit records that CRT kept, one for each monster, in import order."""
    saved = json.loads(stage.slot.read_bytes())["game"]["compatibility"]
    states = saved["imported"]["nearby"]["actors"]["states"]
    return [row.get("pursuit") for row in states]


def verify(stage):
    """Compare each saved field of BN with what CRT kept, and the count of monsters."""
    queue = stage.source.get("stair_monsters", [])
    wanted = len(stage.source["active_monsters"]) + len(queue)
    got = len(stage.report["monsters"])
    check(got == wanted, f"{stage.name} has {got} monsters, BN {wanted}")
    kept = imported(stage)
    if stage.name == "wander":
        goal, spent, plain = kept[0]["wander"], kept[1], kept[2]
        source = stage.source["active_monsters"][0]
        check(goal["left"] == source["wandf"] == 40, f"wander turns {goal}")
        # The goal is five squares east and three north of the first monster.
        at = [source["wander_pos_abs"][0] - source["pos_abs"][0], source["wander_pos_abs"][1] - source["pos_abs"][1]]
        check(at == [5, -3], f"BN goal {at}")
        check(spent is None and plain is None, f"goal without urge {spent} {plain}")
    elif stage.name == "summon":
        check(kept[0] == {"summon": SUMMON_TURNS} and kept[1] is None, f"summon {kept}")
    elif stage.name == "drag":
        # A drag on the survivor stays. One on somebody who is not there ends with
        # a notice, and an id without the effect is forgotten at once.
        check(kept[0] == {"drag": DRAGGER}, f"drag on the survivor {kept[0]}")
        check(kept[1] is None and kept[2] is None, f"lost drags {kept}")
        notice = "A monster's dragged target was not found, so the monster stopped dragging."
        notes = json.loads(stage.slot.read_bytes())["game"]["compatibility"]["imported"].get("warnings", [])
        check(notice in notes or notice in json.dumps(stage.report), f"missing notice for {stage.name}")
    else:
        # The follower of the queue arrives once and does not vanish.
        check(kept == [None, None], f"stairs {kept}")
        check(len({tuple(m["position"]) for m in stage.report["monsters"]}) == 2, "stair monster shares a square")


def resume(run):
    """A summon vanishes after the saved turns, and the others stay."""
    after = run.play("summoned", ["--load", "summon"], ".")
    seconds = after["elapsed_moves"] // 100
    check(seconds > 0, "summon stage did not wait")
    count = len(after["monsters"])
    check(
        count == (1 if seconds > SUMMON_TURNS else 2),
        f"{count} monsters after {seconds} seconds",
    )
    run.say("Verified the summon limit")
