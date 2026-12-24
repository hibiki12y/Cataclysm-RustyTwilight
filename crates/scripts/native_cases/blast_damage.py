"""What a grenade and dynamite leave of walls, items, a car and a resident.

CRT reads each BN scene before and after the blast. It does not set off the
blast itself: the saves hold no lit charge. The values of the CRT blast are
checked against these scenes in the tests of crt-core.
"""

import json
from collections import Counter

from native_shared.blasts import bn_fields, saved_fields
from native_shared.common import check
from native_shared.items import bn_ground, crt_ground

SCENES = ("grenade", "dynamite", "items", "vehicle", "resident")
STAGES = tuple(scene + suffix for scene in SCENES for suffix in ("_alive", ""))
GFX = True
# The captures clear the items this far around a blast.
REACH = 45


def more_maps(names):
    """The car and most of the thrown debris lie outside the first record."""
    return [name for name in names if not name.endswith("/100.100.0.map")]


def prepare(stage, avatar):
    """The fragments of the grenade can kill the survivor, who stands beside
    the blast. CRT refuses a dead survivor, so heal the copy."""
    head, body = avatar.read_bytes().split(b"\n", 1)
    save = json.loads(body)
    for part in save["player"]["body"].values():
        if "hp_max" in part:
            part["hp_cur"] = part["hp_max"]
    avatar.write_bytes(head + b"\n" + json.dumps(save).encode())


def runs(rows):
    """Expand a list of BN's ids, where a repeated id is [id, count]."""
    out = []
    for row in rows:
        out.extend([row] if isinstance(row, str) else [row[0]] * row[1])
    return out


def tiles(chunks, floor):
    """The terrain and furniture of 12x12 chunks by absolute position."""
    out = {}
    for (x, y, z), terrain, furniture in chunks:
        if z != floor:
            continue
        for index, name in enumerate(runs(terrain)):
            out[x + index % 12, y + index // 12] = [name, None]
        for dx, dy, name in furniture:
            out[x + dx, y + dy][1] = name
    return out


def terrain(stage):
    imported = json.loads(stage.slot.read_bytes())["game"]["compatibility"]["imported"]
    nearby = imported["nearby"]
    ox, oy, floor = nearby["origin"]
    crt = tiles(
        (
            (
                (ox + c["at"]["x"], oy + c["at"]["y"], floor),
                c["terrain"],
                [(f[0], f[1], f[2]) for f in c["furniture"]],
            )
            for c in nearby["chunks"]
        ),
        floor,
    )
    bn = tiles(
        (
            (
                (
                    c["coordinates"][0] * 12,
                    c["coordinates"][1] * 12,
                    c["coordinates"][2],
                ),
                c["terrain"],
                c["furniture"],
            )
            for c in stage.cells
        ),
        floor,
    )
    saved = crt.keys() & bn.keys()
    wrong = sorted((p, crt[p], bn[p]) for p in saved if crt[p] != bn[p])
    check(len(saved) > 1000 and not wrong, f"{stage.name} terrain {wrong[:5]}")


def piles(rows):
    """Count charges by item and square. CRT splits a BN stack of boards or
    splinters into single items."""
    out = Counter()
    for kind, x, y, charges in rows:
        # CRT imports a smaller part of the map than BN's records cover.
        if max(abs(x), abs(y)) <= REACH:
            out[kind, x, y] += charges or 1
    return out


def car(stage):
    """The hit points of each CRT part and the damage of each BN part."""
    crt = [
        (tuple(p["offset"]), p["part"], p["hp"])
        for v in stage.report["vehicles"]
        if v["identity"]["name"] == "Car"
        for p in v["parts"]
    ]
    bn = [
        ((p["mount_dx"], p["mount_dy"]), p["id"], p["base"].get("damaged", 0))
        for cell in stage.cells
        for v in cell["vehicles"]
        if v["name"] == "Car"
        for p in v["parts"]
    ]
    return sorted(crt), sorted(bn)


def verify(stage):
    report, source = stage.report, stage.source
    terrain(stage)
    ox, oy, z = report["bn_import"]["world"]["origin"]
    x, y, _ = source["player"]["abs_pos"]

    def near(p):
        return p[2] == z and max(abs(p[0] - x), abs(p[1] - y)) <= REACH

    victims = sorted(
        (m["pos_abs"], m["typeid"], m["hp"])
        for m in source["active_monsters"]
        if near(m["pos_abs"])
    )
    found = sorted(
        (at, m["id"], m["hp"])
        for m in report["monsters"]
        if near(at := [ox + m["position"][0], oy + m["position"][1], z])
    )
    check(found == victims, f"{stage.name} creatures {found}, BN {victims}")
    ground = piles(crt_ground(report))
    native = piles(bn_ground(source, stage.cells))
    check(
        ground == native,
        f"{stage.name} CRT only {ground - native}, BN only {native - ground}",
    )
    crt_fields, fields = (
        {at: n for at, n in found.items() if near((at[0], at[1], z))}
        for found in (saved_fields(stage.slot, report), bn_fields(stage.cells, z))
    )
    check(
        crt_fields == fields,
        f"{stage.name} fields {crt_fields.items() ^ fields.items()}",
    )
    if stage.name.startswith("resident"):
        (resident,) = report["npcs"]
        (person,) = stage.people
        # A resident is as well as the worse of head and torso.
        body = person["body"]
        parts = [
            body[part]["hp_cur"]
            for part in ("torso", "head", "arm_l", "arm_r", "leg_l", "leg_r")
        ]
        found = [part["hp"] for part in resident["features"]["profile"]["parts"]]
        check(
            found == parts and resident["hp"] == min(parts[:2]),
            f"{stage.name} resident {resident['hp']} {found}, BN {parts}",
        )
        return resident["hp"]
    if stage.name.startswith("vehicle"):
        return car(stage)
    return None


def resume(run):
    """Each blast left its marks, and CRT reads the same marks as BN saved."""
    whole, _ = run.expected["vehicle_alive"]
    parts, damaged = run.expected["vehicle"]
    check(len(whole) == len(parts) == len(damaged) > 0, "parts of the car")
    hurt = 0
    for (at, part, full), (_, _, hp), (_, _, damage) in zip(whole, parts, damaged):
        check(abs(hp - full * (4000 - damage) / 4000) <= 1, f"{part} at {at}: {hp}")
        hurt += hp < full
    check(hurt > 0, "the grenade left the car whole")
    check(run.expected["resident"] < run.expected["resident_alive"], "resident")
