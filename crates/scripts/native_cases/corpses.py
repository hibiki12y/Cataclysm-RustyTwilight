"""Bodies on the ground, and what is left of them half an hour later."""

import json

from native_shared.common import check
from native_shared.items import floor_items

STAGES = ("before", "after")
GFX = True


def corpse_rows(report):
    """Every body on the ground around the survivor, from the game's own list."""
    x, y = report["player"]
    return {
        (c["position"]["x"] - x, c["position"]["y"] - y): c
        for c in report["tactics"]["corpses"]
    }


def risen_rows(report):
    x, y = report["player"]
    return sorted(
        (m["position"][0] - x, m["position"][1] - y, m["id"], m["hp"], m["base_speed"])
        for m in report["monsters"]
    )


def native_corpses(stage, report, source, cells, slot):
    """Compare species, birthday, rot, damage and tags of every BN body."""
    bodies = {
        (x, y): it
        for it, x, y in floor_items(source, cells)
        if it["typeid"] == "corpse"
    }
    lists = corpse_rows(report)
    world = json.loads(slot.read_bytes())["game"]["state"]["world"]
    zones = world["lifecycle"]["zones"].values()
    rows = [row for zone in zones for row in zone.get("bodies", [])]
    saved = {row["remains"]["slot"]: row["found"] for row in rows}
    down = {"FIELD_DRESS", "FIELD_DRESS_FAILED", "QUARTERED", "SKINNED", "PULPED"}
    check(
        len(bodies) == {"before": 9, "after": 7}[stage]
        and lists.keys() == bodies.keys()
        and len(saved) == len(bodies),
        f"{stage} number and places of the bodies",
    )
    for at, body in bodies.items():
        row, tags = lists[at], set(body.get("item_tags", []))
        found, damage = saved[row["slot"]], body.get("damaged", 0)
        rises = damage < 4000 and not tags & down and body["corpse"] == "mon_zombie"
        check(
            row["monster"] == found["monster"] == body["corpse"]
            and found.get("age", 0) == source["turn"] - body["bday"]
            and row["age_seconds"] == found.get("rot", 0) == body.get("rot", 0)
            and found.get("damage", 0) == damage
            and set(found.get("marks", [])) == tags
            and row["pulped"] == (damage == 4000)
            and (row["revive_at"] is not None) == rises,
            f"{stage} body at {at}: {row} {found} {body}",
        )
    x, y, _ = source["player"]["abs_pos"]
    actors = [
        (m["pos_abs"][0] - x, m["pos_abs"][1] - y, m["typeid"], m["hp"], m["speed"])
        for m in source["active_monsters"]
    ]
    check(
        risen_rows(report) == sorted(actors) and len(actors) == 9 - len(bodies),
        f"{stage} creatures {risen_rows(report)} {actors}",
    )


def continue_corpses(play, initial):
    """Let the first body rise without BN, and smash one before it can."""
    before, after = initial["before"], initial["after"]
    risen = {row[:2]: row[2:] for row in risen_rows(after)}
    start = "before"
    for minute in range(2 * 601 // 60 + 2):
        report = play(f"minute-{minute}", ["--load", start], "~1")
        start = f"minute-{minute}"
        if report["monsters"]:
            break
    left, origin = corpse_rows(report), corpse_rows(before)
    gone = origin.keys() - left.keys()
    stats = sorted((m["id"], m["hp"], m["base_speed"]) for m in report["monsters"])
    check(
        gone
        and gone <= risen.keys()
        and stats == sorted(risen[at] for at in gone)
        and {c["slot"] for c in left.values()}
        == {origin[at]["slot"] for at in origin.keys() - gone},
        f"revival of {gone}: {stats}",
    )
    # Two steps northeast the survivor reaches both bodies that rise in BN.
    smashed = play("smashed", ["--load", "before"], "uu@cx")
    slot = min(origin[at]["slot"] for at in risen)
    (body,) = [c for c in smashed["tactics"]["corpses"] if c["slot"] == slot]
    resumed = play("smashed-again", ["--load", "smashed"], "")
    check(
        body["pulped"]
        and body["revive_at"] is None
        and resumed["tactics"]["corpses"] == smashed["tactics"]["corpses"],
        "smashed body",
    )


def verify(stage):
    native_corpses(stage.name, stage.report, stage.source, stage.cells, stage.slot)


def resume(run):
    continue_corpses(run.play, run.initial)
