"""A BN fluid grid of two tiles: stored liquids, pipes and a wrong record."""

import json
import sqlite3
import zlib
from contextlib import closing

from native_shared.common import check, unpack

STAGES = ("filled", "drained", "full", "over_capacity_record", "over_capacity_rebuilt")
GFX = True

# Millilitres of the three tanks of 300 L, and what BN keeps after it built the
# grid again from a record above that.
CAPACITY = 900_000
TRIMMED = {"diesel": 799_500, "gasoline": 100_500}


def overmap(world):
    with closing(sqlite3.connect(world / "map.sqlite3")) as db:
        codec, data = db.execute(
            "SELECT compression,data FROM files WHERE path='o.0.0'"
        ).fetchone()
    return unpack(zlib.decompress(data) if codec == "zlib" else data)


def verify(stage):
    """CRT holds the pipes and the liquids of the BN record, cut as BN cuts."""
    bn = overmap(stage.world)
    records = bn["fluid_grid_storage"]
    check(len(records) == 1, f"BN fluid records {records}")
    expected = {kind: ml for kind, ml in records[0]["liquids"] if ml > 0}
    if sum(expected.values()) > CAPACITY:
        check(stage.name == "over_capacity_record", f"BN kept too much: {expected}")
        expected = TRIMMED
    state = json.loads(stage.slot.read_bytes())["game"]["state"]["world"]
    fluids = state["settlement"]["fluid_networks"]
    stores = fluids["stores"]
    check(len(stores) == 1, f"CRT fluid stores {stores}")
    check(stores[0][0] == records[0]["pos"], f"CRT store tile {stores[0][0]}")
    check(stores[0][1] == expected, f"CRT liquids {stores[0][1]}, BN {expected}")
    check(len(fluids["links"]) == 1, f"CRT pipes {fluids['links']}")
    return expected
