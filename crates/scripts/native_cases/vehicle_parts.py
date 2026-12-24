"""Doors, lamps, labels and blood of a vehicle."""

from native_shared.common import check

STAGES = ("lit", "drained", "dead", "dark", "closed")
# The setting of the test: nothing else on the vehicle is a lamp or a door.
LAMPS = {"headlight": "battery", "dashboard": "battery", "atomic_lamp": "own"}
DOORS = ("door_opaque", "v_curtain")
NAME = "CRT Lamp Cart"
GFX = True


def cart(cells):
    (found,) = (
        car for c in cells for car in c.get("vehicles", []) if car["name"] == NAME
    )
    return found


def expected(car):
    """What CRT has to keep of each BN part, by mount and part id."""
    charges = sum(
        i["charges"]
        for p in car["parts"]
        if p["id"] == "storage_battery"
        for i in p["base"].get("contents", {}).get("items", [])
        if i["typeid"] == "battery"
    )
    px, py = car.get("pivot", [0, 0])[:2]
    labels = {
        (row["x"], row["y"]): row["text"]
        .replace("<color_red>", "")
        .replace("</color>", "")
        for row in car.get("labels", [])
        if row["text"]
    }
    rows = []
    for p in car["parts"]:
        mount = (p["mount_dx"], p["mount_dy"])
        systems = {}
        if p["open"] and p["id"] in DOORS:
            systems["open"] = True
        lamp = LAMPS.get(p["id"])
        if lamp and p["enabled"] and (lamp == "own" or charges):
            systems["lit"] = lamp
        if p["blood"]:
            systems["blood"] = p["blood"]
        if p["id"].startswith("frame") and mount in labels:
            systems["label"] = labels[mount]
        rows.append(((mount[0] - px, mount[1] - py), p["id"], systems))
    return sorted(rows, key=repr), 1000 * charges


def kept(report):
    (car,) = (
        v
        for v in report["vehicles"]
        if (v.get("identity") or {}).get("name") == NAME
    )
    rows = [
        (tuple(p["offset"]), p["part"], p.get("systems", {})) for p in car["parts"]
    ]
    return sorted(rows, key=repr), car["battery_j"]


def verify(stage):
    native, crt = expected(cart(stage.cells)), kept(stage.report)
    check(crt == native, f"{stage.name} parts {crt}, BN {native}")
    marks = [key for _, _, systems in crt[0] for key in systems]
    # An import that kept nothing must not pass because BN saved nothing.
    wanted = {
        "lit": (3, 1, 2, 2),
        "drained": (3, 1, 2, 2),
        "dead": (1, 1, 2, 2),
        "dark": (1, 1, 2, 2),
        "closed": (0, 0, 0, 0),
    }[stage.name]
    found = tuple(marks.count(k) for k in ("lit", "open", "blood", "label"))
    check(found == wanted, f"{stage.name} lit, open, blood and labels {found}")


def without_blood(state):
    """The weather of CRT may wash the blood in the meantime, `power_parts` not."""
    rows, charge = state
    return [
        (at, part, {k: v for k, v in systems.items() if k != "blood"})
        for at, part, systems in rows
    ], charge


def resume(run):
    """40 seconds of the lit cart cost what BN `power_parts(40)` took."""
    waited = run.play("waited", ["--load", "lit"], "." * 40)
    found, native = kept(waited), kept(run.initial["drained"])
    check(
        without_blood(found) == without_blood(native),
        f"after 40 s {found}, BN {native}",
    )
