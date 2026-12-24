"""Lit charges on the ground, in the hand and thrown."""

from native_shared.common import check
from native_shared.items import bn_ground, carried, crt_ground, floor_items, ground_ids

STAGES = (
    "ground_lit",
    "ground_late",
    "ground_out",
    "reloaded_lit",
    "reloaded_out",
    "carried_lit",
    "carried_late",
    "carried_out",
    "thrown_held",
    "thrown_down",
    "thrown_out",
    "zero_lit",
    "zero_once",
    "zero_out",
)
GFX = True


def native_explosive(stage, report, source, cells):
    """A lit stick explodes in the turn that finds its charges used up."""
    player = source["player"]
    held = [*player.get("inv", []), *filter(None, [player.get("weapon")])]
    sticks = [
        (it, x, y)
        for it, x, y in [
            *((it, 0, 0) for it in held),
            *floor_items(source, cells),
        ]
        if it["typeid"] == "dynamite_act"
    ]
    check(len(sticks) == (not stage.endswith("_out")), f"{stage} BN sticks")
    x, y = report["player"]
    ids = {i["instance"] for i in report["item_instances"] if i["id"] == "dynamite_act"}
    fuses = [
        (
            bomb["item"] in ids,
            bomb["position"]["x"] - x,
            bomb["position"]["y"] - y,
            bomb["detonate_at"],
        )
        for bomb in report["active_explosives"]
    ]
    check(
        fuses
        == [
            (
                True,
                dx,
                dy,
                100 * max(1, it.get("charges", 0) + 1 - it.get("turns_active", 0)),
            )
            for it, dx, dy in sticks
        ]
        and len(ids) == len(sticks)
        and report["inventory"] == carried(source)
        and ground_ids(crt_ground(report)) == ground_ids(bn_ground(source, cells))
        # The fish that BN spawns in a river are far outside the imported map.
        and zombie_health(report)
        == sorted(
            (*m["pos_abs"], m["hp"])
            for m in source["active_monsters"]
            if m["typeid"] == "mon_zombie"
        ),
        f"{stage} fuse, place, equipment or creature health",
    )


def zombie_health(report):
    """BN positions, because a blast in the hand also throws the survivor."""
    x, y, z = report["bn_import"]["world"]["origin"]
    return sorted(
        (x + m["position"][0], y + m["position"][1], z, m["hp"])
        for m in report["monsters"]
    )


def dealt(attack):
    return sum(unit["dealt"] for unit in attack["damage"])


def pressure(report):
    """What the blast itself took from each creature."""
    return sorted(
        dealt(a)
        for a in report["combat_report"]["attacks"]
        if a.get("source") == "blast" and a["defender"] != "player"
    )


def continue_explosives(play, initial, say):
    """Burn each imported fuse down without BN and compare it with BN's blast."""
    for stage, keys, end in (
        ("ground_lit", "", "ground_out"),
        ("ground_late", "", "ground_out"),
        ("reloaded_lit", "", "reloaded_out"),
        # The survivor carries the stick two squares before it goes off.
        ("carried_late", "66", "carried_out"),
        ("thrown_held", None, "thrown_out"),
        ("thrown_down", "", "thrown_out"),
        ("zero_lit", "", "zero_once"),
    ):
        start = ["--load", stage]
        (bomb,) = initial[stage]["active_explosives"]
        deadline = bomb["detonate_at"]
        if keys is None:
            # The cursor starts on the nearest zombie, five squares east.
            keys = f";{bomb['item']}@44444."
        burning = play("burning", start, keys)
        waits = (deadline - 1 - burning["elapsed_moves"]) // 100
        burning = play("burning", start, keys + "." * waits)
        (live,) = burning["active_explosives"]
        check(
            live["detonate_at"] == deadline
            and live["item"] == bomb["item"]
            and 0 < deadline - burning["elapsed_moves"] <= 100
            and all(m["hp"] == 80 for m in burning["monsters"]),
            f"{stage} changed the fuse or exploded early",
        )
        after = play("after", ["--load", "burning"], ".")
        native = initial[end]
        check(
            after == play("direct", start, keys + "." * (waits + 1))
            and not after["active_explosives"]
            and "dynamite_act" not in after["inventory"]
            and not crt_ground(after)
            # BN's capture holds the zombies still; here they stumble until the
            # blast, so only its wounds are compared. A nearer zombie is also
            # thrown against something, which costs it more.
            and pressure(after)
            == sorted(80 - m["hp"] for m in native["monsters"] if m["hp"] < 80)
            and sum(80 - m["hp"] for m in after["monsters"])
            == sum(
                dealt(a)
                for a in after["combat_report"]["attacks"]
                if a["defender"] != "player"
            ),
            f"{stage} blast differs from BN or changes across a save",
        )
        rest = play("rest", ["--load", "after"], "...")
        check(
            [m["hp"] for m in rest["monsters"]] == [m["hp"] for m in after["monsters"]]
            and not rest["active_explosives"],
            f"{stage} exploded twice",
        )
        say(f"Verified {stage} until its only blast")


def verify(stage):
    native_explosive(stage.name, stage.report, stage.source, stage.cells)


def resume(run):
    continue_explosives(run.play, run.initial, run.say)
