"""Devices of a grid, a cabled car and jump pads, before and after BN's update."""

import json

from native_shared.common import check

STAGES = ("tiles_before", "tiles_after")
MODS = ("jump_pad",)


def saved(cells):
    """The banks and the countdowns that BN saved, from the active furniture."""
    banks, pads = 0, []
    for cell in cells:
        for kind, tile in cell.get("active_furniture", [])[1::2]:
            if kind == "battery":
                banks += tile["stored"]
            elif kind == "countdown":
                pads.append(tile["ticks"])
    return banks, sorted(pads)


def verify(stage):
    report, name = stage.report, stage.name
    banks, pads = saved(stage.cells)
    grid = report["grid"]
    (car,) = report["vehicles"]
    checkpoint = json.loads(stage.slot.read_bytes())["game"]["state"]["world"]
    zone = checkpoint["settlement"]["zones"][report["active_zone"]]
    # BN measured 1530 kJ in the car, before and after.
    check(car["battery_j"] == 1_530_000, f"{name} car")
    check(grid["vehicles_kj"] == grid["stored_kj"] + 1530, f"{name} grid with car")
    if name == "tiles_before":
        # BN's update takes 36 kJ for the lamp and adds one solar tick. CRT has
        # its own weather and daylight, so that tick is 0 to 48 kJ; BN got 41.
        check((banks, pads) == (100, [-1, 3, 3]), f"{name} BN values")
        check(64 <= grid["stored_kj"] <= 112, f"{name} bank")
        # Each pad has run one second, and the late one is gone.
        check(sorted(zone["timers"].values()) == [2, 4], f"{name} countdowns")
    else:
        check((banks, pads) == (105, [2, 4]), f"{name} BN values")
        check(grid["stored_kj"] == banks, f"{name} bank")
        check(sorted(zone["timers"].values()) == pads, f"{name} countdowns")
