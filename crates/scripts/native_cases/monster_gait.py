"""Monsters on fences, in burrows, behind doors and after a push."""

import json

from native_shared.common import check

STAGES = ("gait_before", "gait_after")
GFX = True


def rows(value):
    """Every monster row of a checkpoint, wherever its zone keeps it."""
    if isinstance(value, dict):
        for key, child in value.items():
            if key == "monsters" and isinstance(child, list):
                yield from (row for row in child if isinstance(row, dict))
                yield from rows([row for row in child if not isinstance(row, dict)])
            else:
                yield from rows(child)
    elif isinstance(value, list):
        for child in value:
            yield from rows(child)


def verify(stage):
    """Compare every square, the debts of moves, the flights and the burrows."""
    report, source = stage.report, stage.source
    bx, by, _ = source["player"]["abs_pos"]
    x, y = report["player"]
    native = sorted(
        (m["pos_abs"][0] - bx, m["pos_abs"][1] - by, m["typeid"])
        for m in source["active_monsters"]
    )
    actual = sorted(
        (m["position"][0] - x, m["position"][1] - y, m["id"]) for m in report["monsters"]
    )
    check(actual == native, f"{stage.name} squares: {actual} {native}")
    saved = list(rows(json.loads(stage.slot.read_bytes())))
    debts, flights, burrows = 0, [], 0
    for row in saved:
        timers = row.get("timers", {})
        state = timers.get("state", {})
        debts += timers.get("pet_push_debt", 0)
        flights += [state["retreat"]["until"]] if "retreat" in state else []
        burrows += "buried" in state
    owed = sum(max(-m["moves"], 0) for m in source["active_monsters"])
    runs = [
        (m["effects"]["run"]) for m in source["active_monsters"] if "run" in m["effects"]
    ]
    underground = sum(
        m["underwater"]
        for m in source["active_monsters"]
        if m["typeid"] in ("mon_yugg", "mon_molebot")
    )
    after = stage.name == "gait_after"
    check(
        debts == owed * 100 == (15_000 if after else 0)
        # A run of 0 turns still lasts until its monster's next turn ends.
        and flights == ([100] if after else [])
        and len(runs) == len(flights)
        and burrows == underground
        and (underground > 0) == after,
        f"{stage.name} state: {debts} {flights} {runs} {burrows} {underground}",
    )
