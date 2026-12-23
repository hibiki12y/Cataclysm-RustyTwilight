"""Dogs on a leash that follow on stairs."""

import json

from native_shared.common import check
from native_shared.pets import stair_dogs

STAGES = (
    "start",
    "up",
    "waited",
    "one",
    "paused",
    "two",
    "beside",
    "summit",
    "down",
    "reverse_one",
    "reverse_two",
    "loose",
    "below",
    "blocked",
    "behind",
)


def native_led_stairs(stage, report, source, slot):
    """Check the original lead and absolute position on either floor."""
    (dog,) = source["active_monsters"]
    imported = json.loads(slot.read_bytes())["game"]["compatibility"]["imported"]
    ((origin, pet),) = [
        (area["origin"], m)
        for area in [imported["nearby"], *imported["floors"]]
        for m in area["actors"].get("states", [])
        if m["kind"] == "mon_dog"
    ]
    x, y, z = origin
    pos = pet["position"]
    leading = "led_by_leash" in dog["effects"]
    check(
        [x + pos["x"], y + pos["y"], z] == dog["pos_abs"]
        and pet["name"] == dog["unique_name"] == "Cedar"
        and pet["mood"]["friendly"]
        and pet["evolution"]["effect_pet"]
        and pet["leashed"]
        and pet.get("led_by_leash", False)
        == leading
        == (stage not in ("loose", "below"))
        and pet["items"][pet["tied_index"]]["id"]
        == dog["tied_item"]["typeid"]
        == "rope_6",
        f"{stage} imported dog and original rope",
    )
    residents = stair_dogs(report)
    check(
        len(residents) == int(z == source["player"]["abs_pos"][2]),
        f"{stage} active dog count",
    )
    if residents:
        (m,) = residents
        check(
            m["name"] == pet["name"]
            and m["position"] == [pos["x"], pos["y"]]
            and m["visible"] == (stage != "blocked"),
            f"{stage} pet position and sight",
        )
        check(
            (m["leash"]["leading"] == leading and m["leash"]["native_rope"])
            if m["visible"]
            else "leash" not in m,
            f"{stage} visible lead",
        )


def continue_led_stairs(play, initial, folder):
    """Compare both directions with BN, including waits, a loose lead and walls."""

    def check_walk(start, steps):
        previous = start
        keys = ""
        for stage, action in steps:
            keys += action
            slot = "walk-" + stage
            actual = play(slot, ["--load", previous], action)
            expected = initial[stage]
            check(
                actual["elapsed_moves"] == 100 * len(keys)
                and actual["bn_import"]["current_position"]
                == expected["bn_import"]["current_position"]
                and [(m["name"], m["position"], m["leash"]) for m in stair_dogs(actual)]
                == [
                    (m["name"], m["position"], m["leash"]) for m in stair_dogs(expected)
                ],
                f"{stage} landing, dog and lead",
            )
            previous = slot
        if len(steps) > 1:
            check(
                play("nonstop", ["--load", start], keys) == actual
                and (folder / slot).read_bytes() == (folder / "nonstop").read_bytes(),
                f"{start} uninterrupted and resumed stair walks",
            )

    check_walk(
        "start",
        (
            ("up", "]"),
            ("waited", "...."),
            ("one", "h"),
            ("paused", "...."),
            ("two", "h"),
            ("beside", "h"),
        ),
    )
    check_walk("summit", (("down", "["), ("reverse_one", "h"), ("reverse_two", "h")))
    check_walk("loose", (("below", "]hh...."),))
    check_walk("blocked", (("behind", "[hh...."),))


def verify(stage):
    native_led_stairs(stage.name, stage.report, stage.source, stage.slot)


def resume(run):
    continue_led_stairs(run.play, run.initial, run.folder)
