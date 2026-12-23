"""Items that a BN save and a CRT report hold."""

import json

from native_shared.common import check


def equipment(slot, actor, source):
    """Match physical gear by the live NPC's item IDs, including fitted clothing."""
    inventory = json.loads(slot.read_bytes())["game"]["state"]["world"]["inventory"]
    items = {item["object"]["id"]: item for item in inventory["cargo"]}
    gear = actor["gear"]
    clothing = [items[i]["object"] for i in gear["worn"]]
    check(
        sorted(
            (item["kind"], item.get("alterations", {}).get("fitted", False))
            for item in clothing
        )
        == sorted(
            (item["typeid"], "FIT" in item.get("item_tags", []))
            for item in source["worn"]
        ),
        "resident clothing or fit",
    )
    gun, raw = items[gear["weapon"]], source["weapon"]
    check(gun["object"]["kind"] == raw["typeid"], "resident weapon")
    check(gun["gun_condition"]["dirt"] == int(raw["item_vars"]["dirt"]), "weapon dirt")
    contents = raw["contents"]["items"]
    if "curammo" in raw:
        load = [raw["curammo"], raw["charges"]]
        check(
            [mod["kind"] for mod in gun["gun_mods"]] == [i["typeid"] for i in contents],
            "installed gun mods",
        )
    else:
        (magazine,) = contents
        check(gun["magazine"]["kind"] == magazine["typeid"], "installed magazine")
        (ammo,) = magazine["contents"]["items"]
        load = [ammo["typeid"], ammo["charges"]]
    check(gun["load"] == load, "resident ammunition")


def check_supplies(report, expected, carried):
    """Compare BN supply counts independently of the live CRT instance IDs."""
    instances = set()
    for kind, count in expected.items():
        objects = [item for item in report["item_instances"] if item["id"] == kind]
        check(len(objects) == count, f"physical {kind} count")
        if carried:
            check(
                report["inventory"].get(kind, 0) == count
                and all(
                    item["position"] is None and not item["equipped"]
                    for item in objects
                ),
                f"{kind} not delivered to inventory",
            )
        instances.update((kind, item["instance"]) for item in objects)
    return instances


def single_item(report, kind):
    (target,) = [it for it in report["item_instances"] if it["id"] == kind]
    return target


def carried(source):
    """BN carried and worn item counts, as CRT reports its inventory."""
    player = source["player"]
    rows = player.get("inv", []) + player.get("worn", [])
    if player.get("weapon"):
        rows.append(player["weapon"])
    counts = {}
    for row in rows:
        counts[row["typeid"]] = counts.get(row["typeid"], 0) + 1
    return counts


def floor_items(source, cells):
    """Yield individual BN items with positions relative to the survivor."""
    x, y, z = source["player"]["abs_pos"]
    for cell in cells:
        sx, sy, sz = cell["coordinates"]
        if sz != z:
            continue
        pile = cell.get("items", [])
        for i in range(0, len(pile), 3):
            dx, dy, items = pile[i : i + 3]
            for it in items:
                yield it, sx * 12 + dx - x, sy * 12 + dy - y


def bn_ground(source, cells):
    """Every BN floor item as (id, dx, dy, charges) around the survivor."""
    return sorted(
        (
            (it["typeid"], x, y, it.get("charges"))
            for it, x, y in floor_items(source, cells)
        ),
        key=str,
    )


def crt_ground(report):
    x, y = report["player"]
    return sorted(
        (
            i["id"],
            i["position"][0] - x,
            i["position"][1] - y,
            i.get("pack_charges"),
        )
        for i in report["item_instances"]
        if i["position"] is not None
    )


def ground_ids(rows):
    return sorted(row[:3] for row in rows)
