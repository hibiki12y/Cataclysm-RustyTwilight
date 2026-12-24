"""Containers in containers, and contents of items without a container slot.

The CRT report lists only the outer items, so the trees are read from the CRT
checkpoint and compared with the BN records, level by level.
"""

import json

from native_shared.common import check

STAGES = ("nested_contents",)
GFX = True
KEYS = ""
HOLDERS = {
    "bag_canvas",
    "bottle_plastic",
    "flashlight",
    "jar_glass_sealed",
    "sheath",
    "sw_610",
}
LIQUIDS = {"water_clean"}


def bn_node(row):
    """(type, charge, liquid, contents) of a BN record. Counted goods carry their
    number as the charge and a cell carries its power."""
    contents = row.get("contents") or []
    if isinstance(contents, dict):
        contents = contents.get("items", [])
    kind, charge, liquid, inside = row["typeid"], None, None, []
    for child in contents:
        if child["typeid"] in LIQUIDS:
            liquid = (child["typeid"], child["charges"])
        elif child["typeid"] == "battery":
            charge = child["charges"]
        elif child["typeid"] == "40_casing":
            # Casings do not stack in CRT.
            casing = (child["typeid"], None, None, ())
            inside += [casing] * child.get("charges", 1)
        else:
            inside.append(bn_node(child))
    if kind == "aspirin":
        charge = row["charges"]
    return kind, charge, liquid, tuple(inside)


def crt_node(record):
    row = record["object"]
    kind, liquid = row["kind"], row.get("liquid")
    charge = row.get("charges")
    if kind == "aspirin":
        # A stack of counted goods keeps its number beside the object.
        charge = record.get("loose")
    return (
        kind,
        charge,
        (liquid[1], liquid[2]) if liquid else None,
        tuple(map(crt_node, record.get("contents", []))),
    )


def find(value, matches, node, found):
    """Every outermost holder below `value`."""
    if isinstance(value, dict):
        if matches(value):
            found.append(node(value))
            return
        value = list(value.values())
    if isinstance(value, list):
        for part in value:
            find(part, matches, node, found)


def crt_trees(slot):
    found = []
    find(
        json.loads(slot.read_bytes())["game"]["state"]["world"],
        lambda v: isinstance(v.get("object"), dict)
        and v["object"].get("kind") in HOLDERS,
        crt_node,
        found,
    )
    return sorted(found, key=repr)


def verify(stage):
    expected = []
    find(
        [stage.source["player"], stage.cells],
        lambda v: v.get("typeid") in HOLDERS,
        bn_node,
        expected,
    )
    expected.sort(key=repr)
    kinds = sorted(node[0] for node in expected)
    check(
        kinds
        == sorted([*HOLDERS, "bag_canvas", "bottle_plastic"]),
        f"BN holders: {kinds}",
    )
    found = crt_trees(stage.slot)
    check(found == expected, f"contents differ\nBN {expected}\nCRT {found}")
    warnings = stage.report["bn_import"]["warnings"]
    check(
        not any("separated" in text for text in warnings),
        f"separated contents: {warnings}",
    )
    return expected


def resume(run):
    """Pass some turns, save, load and compare the trees again."""
    (stage,) = STAGES
    later = run.play("later", ["--load", stage], "..........")
    check(later["elapsed_moves"] > 0, "no time passed")
    again = run.play("reopened", ["--load", "later"], "")
    check(again == later, "reload changed the report")
    check(
        crt_trees(run.folder / "reopened") == run.expected[stage],
        "contents changed in play",
    )
