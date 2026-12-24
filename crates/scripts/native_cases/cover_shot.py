"""One 9 mm round at each of a window, a house window, a door, a wall, a
table, a bookcase and a windshield, before and after BN shoots them."""

import json
import sqlite3
import zlib
from contextlib import closing

from native_shared.common import check, unpack
from native_shared.items import bn_ground, crt_ground, ground_ids

STAGES = ("cover_before", "cover_after")
GFX = True
# The health of the windshield, before and after the BN shot.
WINDSHIELD = {"cover_before": 50, "cover_after": 20}


def prepare(stage, avatar):
    """The BN test puts a windshield on a car without a frame, which no game
    can build and the importer refuses. Give the disposable copy a new frame
    under it, so that the damage that BN did to the windshield is imported."""
    with closing(sqlite3.connect(avatar.parent / "map.sqlite3")) as db:
        key = "maps/3.3.0/100.100.0.map"
        codec, data = db.execute(
            "SELECT compression,data FROM files WHERE path=?", (key,)
        ).fetchone()
        text = (zlib.decompress(data) if codec == "zlib" else data).decode()
        cells = unpack(text.encode())
        header = text.split("\n", 1)[0] + "\n" if text.startswith("#") else ""
        (vehicle,) = [v for cell in cells for v in cell.get("vehicles", [])]
        (glass,) = vehicle["parts"]
        check(glass["id"] == "windshield", f"{stage} vehicle part {glass['id']}")
        base = {key: glass["base"][key] for key in ("bday", "item_tags")}
        vehicle["parts"].insert(
            0, dict(glass, id="frame_vertical", base=dict(base, typeid="frame"))
        )
        data = (header + json.dumps(cells)).encode()
        db.execute(
            "UPDATE files SET data=? WHERE path=?",
            (zlib.compress(data) if codec == "zlib" else data, key),
        )
        db.commit()
        check(
            db.execute("PRAGMA wal_checkpoint(TRUNCATE)").fetchone()[0] == 0,
            "SQLite checkpoint failed",
        )


def runs(rows):
    """Expand the run lengths of a submap layer. BN writes a single tile bare."""
    for row in rows:
        kind, count = row if isinstance(row, list) else (row, 1)
        yield from [kind] * count


def tile(terrain, furniture, x, y):
    return (
        list(runs(terrain))[y * 12 + x],
        next((kind for fx, fy, kind in furniture if (fx, fy) == (x, y)), None),
    )


def verify(stage):
    px, py, pz = stage.source["player"]["abs_pos"]
    ox, oy, _ = stage.report["bn_import"]["world"]["origin"]
    state = json.loads(stage.slot.read_bytes())["game"]
    chunks = state["compatibility"]["imported"]["nearby"]["chunks"]
    for dy in range(-3, 4):
        x, y = px + 2, py + dy
        (cell,) = [
            c for c in stage.cells if c["coordinates"] == [x // 12, y // 12, pz]
        ]
        (chunk,) = [
            c
            for c in chunks
            if (c["at"]["x"], c["at"]["y"]) == ((x - ox) // 12 * 12, (y - oy) // 12 * 12)
        ]
        expected = tile(cell["terrain"], cell["furniture"], x % 12, y % 12)
        actual = tile(chunk["terrain"], chunk["furniture"], (x - ox) % 12, (y - oy) % 12)
        check(actual == expected, f"{stage.name} row {dy}: {actual}, BN {expected}")

    (vehicle,) = stage.report["vehicles"]
    health = {part["part"]: part["hp"] for part in vehicle["parts"]}
    check(
        health["windshield"] == WINDSHIELD[stage.name],
        f"{stage.name} windshield {health}",
    )
    # The volleys of the measurement leave heaps beside the tiles. Compare
    # which kinds lie where: BN stacks equal items in one row of the save.
    # The loaded cells reach only 24 squares around the survivor.
    ground = {
        row
        for row in ground_ids(crt_ground(stage.report))
        if ((px + row[1]) // 24, (py + row[2]) // 24) == (px // 24, py // 24)
    }
    expected = set(ground_ids(bn_ground(stage.source, stage.cells)))
    check(
        ground == expected,
        f"{stage.name} items only CRT {ground - expected}, BN {expected - ground}",
    )
