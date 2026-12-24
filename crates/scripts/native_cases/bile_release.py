"""Boomers that burst beside a survivor with and without goggles."""

from collections import Counter

from native_shared.blasts import native_burst, omits, saved_fields
from native_shared.common import bn_effect, check
from native_shared.items import crt_ground

BILE = ("boomer", "huge", "boomer_goggles", "huge_goggles")
STAGES = tuple(name + suffix for name in BILE for suffix in ("_alive", ""))
GFX = True


def native_bile(stage, report, source, cells, slot):
    """Compare the blindness, the goo and the bile right after a boomer burst."""
    native_burst(stage, report, source, cells, slot)
    player = source["player"]
    expected = {
        name: 100 * effect["duration"]
        for name, effect in (
            ("blinded", bn_effect(player, "boomered")),
            ("glowing", bn_effect(player, "glowing")),
        )
        if effect
    }
    worn = [it["typeid"] for it in player["worn"]]
    monsters = source["active_monsters"]
    check(
        report["tactics"]["conditions"] == expected
        and all(report["inventory"].get(kind) == 1 for kind in worn)
        # CRT keeps glowing on monsters as a record without behaviour.
        and omits(
            report,
            "Some unsupported monster effects are kept without their behaviour.",
        )
        == any("glowing" in m["effects"] for m in monsters)
        and not omits(report, "Unsupported monster effects were omitted.")
        # A dazed monster still owes the time that the burst took from it.
        and not omits(report, "Negative moves of non-friendly monsters were omitted.")
        # The report tells it of the monsters in sight.
        and Counter(m.get("move_debt_hundredths", 0) for m in report["monsters"])[25000]
        <= [m["moves"] for m in monsters].count(-250)
        and any(m["moves"] < 0 for m in monsters) == (not stage.endswith("_alive")),
        f"{stage} conditions {report['tactics']['conditions']}, BN {expected}",
    )


def continue_bile(play, initial, folder, say):
    """Kill each boomer after deleting BN, then let the effects of BN run out."""

    def actors(report):
        return sorted((m["position"], m["id"], m["hp"]) for m in report["monsters"])

    for stage in BILE:
        native = initial[stage]
        result = play("burst", ["--load", stage + "_alive"], "d")
        left = {
            name: moves - result["elapsed_moves"]
            for name, moves in native["tactics"]["conditions"].items()
        }
        check(
            result["kills"] == 1
            and actors(result) == actors(native)
            and result["tactics"]["conditions"] == left
            and result["injuries"]["parts"] == native["injuries"]["parts"]
            and not result["tactics"]["corpses"]
            and not crt_ground(result),
            f"{stage} left {actors(result)} and {result['tactics']['conditions']}",
        )
        # Both games fill the first ring and scatter the rest over the second.
        ox, oy, _ = native["bn_import"]["world"]["origin"]
        x, y = ox + native["player"][0] + 1, oy + native["player"][1]
        clouds = [
            {
                (px - x, py - y, kind): density
                for (px, py, kind), (density, _) in saved_fields(folder / at, r).items()
            }
            for at, r in (("burst", result), (stage, native))
        ]
        inner, outer = (
            [
                {p: n for p, n in cloud.items() if (max(map(abs, p[:2])) <= 1) == near}
                for cloud in clouds
            ]
            for near in (True, False)
        )
        peak = 2 if stage.startswith("huge") else 1
        check(
            inner[0] == inner[1]
            and len(inner[0]) == 9
            and set(inner[0].values()) == {peak}
            and all(0 < sum(ring.values()) <= 6 * peak for ring in outer)
            and all(
                kind == "fd_bile" and max(abs(px), abs(py)) == 2 and n <= peak
                for ring in outer
                for (px, py, kind), n in ring.items()
            ),
            f"{stage} bile {clouds[0]}, BN {clouds[1]}",
        )
        check(play("again", ["--load", "burst"], "") == result, f"{stage} reload")
    # The zombies are still stunned when the eyes are clean again.
    for stage in ("boomer", "huge"):
        conditions = initial[stage]["tactics"]["conditions"]
        turns = conditions["blinded"] // 100
        last = play("blind", ["--load", stage], "." * (turns - 1))
        clear = play("clear", ["--load", "blind"], ".")
        goo = {k: n - 100 * turns for k, n in conditions.items() if k == "glowing"}
        check(
            last["tactics"]["conditions"].get("blinded") == 100
            and clear["elapsed_moves"] == 100 * turns
            and clear["tactics"]["conditions"] == goo,
            f"{stage} effects end at the wrong time",
        )
    say("Verified four bile bursts on both sides of the killing blow")


def verify(stage):
    native_bile(stage.name, stage.report, stage.source, stage.cells, stage.slot)


def resume(run):
    continue_bile(run.play, run.initial, run.folder, run.say)
