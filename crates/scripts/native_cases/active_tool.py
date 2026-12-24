"""Active tools and non-food timers imported from BN saves.

Matches `tests/rusty_twilight/active_tool_test.cpp`: saves running powered and
burning tools plus active non-food timers (`towel_wet`, `cig_lit`,
`smokebomb_act`) and unsupported active tools (`radio_on`, `noise_emitter_on`)
at `before`, `running` (10 turns later) and `after` (400 turns later).
"""

import json

from native_shared.common import check

STAGES = ("before", "running", "after")
GFX = True

SUPPORTED_RUNNING = {
    "flashlight_on",
    "torch_lit",
    "glowstick_lit",
    "oil_lamp_on",
    "electric_lantern_on",
}
TIMED_ITEMS = {"towel_wet", "cig_lit", "smokebomb_act"}
# CRT counts the seconds that have passed of these countdown_interval values.
CANISTERS = {"smokebomb_act": 100}
UNSUPPORTED_TOOLS = {"radio_on", "noise_emitter_on"}


def walk(value):
    """Every object in a tree of BN or CRT JSON."""
    if isinstance(value, dict):
        yield value
        for child in value.values():
            yield from walk(child)
    elif isinstance(value, list):
        for child in value:
            yield from walk(child)


def verify(stage):
    """Supported running tools stay active, timers keep their remaining count, and unsupported tools warn."""
    bn_items = list(walk([stage.source["player"], stage.cells]))
    world = json.loads(stage.slot.read_bytes())["game"]["state"]["world"]
    crt_items = [item for item in walk(world) if "id" in item and "kind" in item]

    bn_running = sorted(
        item["typeid"]
        for item in bn_items
        if item.get("active") and item.get("typeid") in SUPPORTED_RUNNING
    )
    crt_running = sorted(
        item["kind"]
        for item in crt_items
        if (item.get("native") or {}).get("running") is not None
        and item["kind"] in SUPPORTED_RUNNING
    )
    check(
        crt_running == bn_running,
        f"{stage.name}: running tools CRT {crt_running}, BN {bn_running}",
    )

    bn_timers = sorted(
        (item["typeid"], item["item_counter"])
        for item in bn_items
        if item.get("typeid") in TIMED_ITEMS and item.get("item_counter", 0) > 0
    )
    crt_timers = []
    for item in crt_items:
        state = item.get("native") or {}
        kind = item["kind"]
        if kind in CANISTERS and state.get("running") is not None:
            crt_timers.append((kind, CANISTERS[kind] - state["running"]))
        elif kind in TIMED_ITEMS and state.get("counter") is not None:
            crt_timers.append((kind, state["counter"]))
    crt_timers.sort()
    check(
        crt_timers == bn_timers,
        f"{stage.name}: timers CRT {crt_timers}, BN {bn_timers}",
    )

    bn_unsupported = sorted(
        item["typeid"]
        for item in bn_items
        if item.get("active") and item.get("typeid") in UNSUPPORTED_TOOLS
    )
    crt_unsupported = sorted(
        item["kind"] for item in crt_items if item["kind"] in UNSUPPORTED_TOOLS
    )
    check(
        all(kind in crt_unsupported for kind in bn_unsupported),
        f"{stage.name}: unsupported tools lost: CRT {crt_unsupported}, BN {bn_unsupported}",
    )
    return (crt_running, crt_timers, crt_unsupported)
