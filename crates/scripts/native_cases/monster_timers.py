"""Unsupported monster effects and move debt stay as records with timers."""

import json

from native_cases.monster_gait import rows
from native_shared.blasts import omits
from native_shared.common import check

STAGES = ("timed", "ticked")
GFX = True


def saved_zombie(slot):
    data = json.loads(slot.read_bytes())
    states = data["game"]["compatibility"]["imported"]["nearby"]["actors"]["states"]
    (state,) = [s for s in states if s["kind"] == "mon_zombie"]
    (live,) = [
        m
        for m in rows(data)
        if isinstance(m.get("kind"), dict) and m["kind"].get("id") == "mon_zombie"
    ]
    return state, live


def verify(stage):
    report = stage.report
    monsters = [m for m in stage.source["active_monsters"] if m["typeid"] == "mon_zombie"]
    check(len(monsters) == 1, f"{stage.name} expected one zombie")
    bn = monsters[0]
    check(
        not omits(report, "Negative moves of non-friendly monsters were omitted."),
        f"{stage.name} omitted negative moves",
    )
    state, live = saved_zombie(stage.slot)
    expected = max(0, -bn["moves"]) * 100
    debt = live.get("timers", {}).get("pet_push_debt", 0)
    check(
        state.get("move_debt", 0) == expected and debt == expected,
        f"{stage.name} debt imported={state.get('move_debt')} live={debt} != {expected}",
    )
    dormant = {e["id"]: e for e in state.get("dormant", [])}
    check(
        omits(
            report,
            "Some unsupported monster effects are kept without their behaviour.",
        )
        and not omits(report, "Unsupported monster effects were omitted."),
        f"{stage.name} warnings {report['bn_import']['warnings']}",
    )
    # Unsupported effects present in BN must be preserved with matching timers.
    for eid in (
        "dazed",
        "beartrap",
        "lightsnare",
        "heavysnare",
        "in_pit",
        "emp",
        "pacified",
        "bouldering",
        "narcosis",
    ):
        bn_row = bn["effects"].get(eid, {}).get("12")
        if bn_row and bn_row["duration"] > 0:
            check(eid in dormant, f"{stage.name} missing dormant {eid}: {dormant}")
            if bn_row.get("permanent"):
                check(
                    dormant[eid].get("permanent") is True,
                    f"{stage.name} {eid} not permanent",
                )
            else:
                check(
                    dormant[eid].get("seconds") == bn_row["duration"],
                    f"{stage.name} {eid} seconds {dormant[eid].get('seconds')} != {bn_row['duration']}",
                )
