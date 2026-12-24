"""UPS guns and a rifle with a loaded underbarrel shotgun from a BN save.

CRT reports the shots that the carried power pays for, so they show that
it read the charges of each UPS, the fitted capacitors and `bio_ups`.
"""

import json

from native_cases.bionic_survival import STORAGE, joules
from native_shared.common import check

STAGES = ("ups_loaded", "ups_fired", "ups_two", "ups_advanced", "ups_bionic")
GFX = True

# The power of one shot, by gun and fitted part.
DRAIN = {
    ("v29", ()): 20,
    ("laser_rifle", ()): 40,
    ("laser_rifle", ("high_density_capacitor",)): 60,
    ("laser_rifle", ("mod_makeshift_capacitor",)): 20,
}
# The power that one charge of each UPS gives.
EACH = {"UPS_off": 1, "adv_UPS_off": 2}


def prepare(stage, avatar):
    """The BN test gives the survivor 500 kJ of capacity without a storage
    module, and CRT holds power only in modules. Add five of 100 kJ."""
    if stage != "ups_bionic":
        return
    header, body = avatar.read_text("utf-8").split("\n", 1)
    save = json.loads(body)
    modules = save["player"].setdefault("my_bionics", [])
    modules.extend(dict(STORAGE) for _ in range(5))
    avatar.write_text(f"{header}\n{json.dumps(save)}", "utf-8")


def walk(node):
    """Every item record below a BN value."""
    if isinstance(node, dict):
        if "typeid" in node:
            yield node
        for value in node.values():
            yield from walk(value)
    elif isinstance(node, list):
        for value in node:
            yield from walk(value)


def charges(ups):
    """The battery charges in a BN UPS, also those in its cell."""
    inside = [n for n in walk(ups.get("contents", {})) if n["typeid"] == "battery"]
    if inside:
        return sum(n.get("charges", 0) for n in inside)
    return ups.get("charges", 0)


def bn_power(player):
    power = sum(
        charges(n) * EACH[n["typeid"]] for n in walk(player) if n["typeid"] in EACH
    )
    active = any(
        m["id"] == "bio_ups" and m.get("powered")
        for m in player.get("my_bionics", [])
    )
    return power + (int(joules(player)) // 1000 if active else 0)


def verify(stage):
    name = stage.name
    power = bn_power(stage.player)
    rows = [r for r in stage.report["item_instances"] if "gun" in r]
    guns = []
    for row in rows:
        gun = row["gun"]
        parts = tuple(sorted(m["item"] for m in gun["gun_mods"]))
        if row["id"] == "m4a1":
            check(
                gun["rounds"] == 20 or name != "ups_loaded",
                f"{name} rifle magazine: {gun['rounds']}",
            )
            continue
        guns.append((row["id"], parts))
        check(
            gun["rounds"] == power // DRAIN[row["id"], parts],
            f"{name} {row['id']} {parts}: {gun['rounds']} shots of {power} power",
        )
    check(sorted(guns) == sorted(DRAIN), f"{name} UPS guns: {guns}")
    if name == "ups_bionic":
        on = {m["id"]: m["active"] for m in stage.report["powers"]["installed"]}
        check(on.get("bio_ups") is True, f"{name} bio_ups: {on}")
