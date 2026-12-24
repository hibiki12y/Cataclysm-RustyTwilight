"""Groups that wait on an overmap, and the creatures that BN makes from them."""

import json
import sqlite3
import zlib
from contextlib import closing

from native_shared.common import check, unpack

SUBMAP = 12


def saved_groups(world):
    """The horde groups of the first overmap as (group, [submap, ...])."""
    path = world / "map.sqlite3"
    with closing(
        sqlite3.connect(path.as_uri() + "?mode=ro&immutable=1", uri=True)
    ) as db:
        codec, data = db.execute(
            "SELECT compression,data FROM files WHERE path='o.0.0'"
        ).fetchone()
    overmap = unpack(zlib.decompress(data) if codec == "zlib" else data)
    return [
        (group, places)
        for group, places in overmap.get("monster_groups", [])
        if group.get("horde")
        and (group.get("monsters") or group.get("population", 0) > 0)
    ]


def native_overmap_horde(stage, report, source, cells, world, slot):
    """A horde on a saved submap spawns once. A spawned group is not spawned again."""
    origin = report["bn_import"]["world"]["origin"]
    saved = {tuple(c["coordinates"]) for c in cells}
    waiting = [
        (group, tuple(place))
        for group, places in saved_groups(world)
        for place in places
        if tuple(place) in saved
    ]
    imported = json.loads(slot.read_bytes())["game"]["compatibility"]["imported"]
    records = imported["nearby"]["actors"].get("hordes", [])
    actual = [
        (m["id"], (origin[0] + m["position"][0]) // SUBMAP, (origin[1] + m["position"][1]) // SUBMAP)
        for m in report["monsters"]
    ]
    active = sorted(
        (m["typeid"], m["pos_abs"][0] // SUBMAP, m["pos_abs"][1] // SUBMAP)
        for m in source["active_monsters"]
    )
    check(len(records) == len(waiting), f"{stage} kept {len(records)} of {len(waiting)} hordes")
    made = 0
    for record, (group, place) in zip(
        sorted(records, key=lambda r: (r["at"]["x"], r["at"]["y"])),
        sorted(waiting, key=lambda w: (w[1][0], w[1][1])),
    ):
        roster = [m["typeid"] for m in group.get("monsters", [])]
        check(
            record["kind"] == group["type"]
            and record["size"] == (len(roster) or group["population"])
            and record.get("target", [0, 0, 0]) == (group["target"] or [0, 0, 0])
            and record.get("interest", 0) == group["interest"],
            f"{stage} horde record {record}",
        )
        here = sorted(k for k, x, y in actual if (x, y) == place[:2])
        if roster:
            check(here == sorted(roster), f"{stage} saved roster {here} != {roster}")
        else:
            check(record["placed"] >= 1, f"{stage} an empty population")
        made += record["placed"]
    # BN has already spawned its near groups here. Nothing may come twice.
    check(
        len(actual) == len(active) + made
        and (waiting or sorted(a[0] for a in actual) == [a[0] for a in active]),
        f"{stage} {len(actual)} monsters for {len(active)} saved and {made} spawned",
    )
    return {"waiting": len(waiting), "made": made}
