"""A hostile zombie without a gun keeps negative moves and pays them off."""

import json

from native_cases.monster_gait import rows
from native_shared.blasts import omits
from native_shared.common import check

STAGES = ("debt", "debt_3", "paid")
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
