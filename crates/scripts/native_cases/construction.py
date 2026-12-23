"""Constructions that BN had begun, with their progress and materials."""

import json

from native_shared.common import check

STAGES = (
    "construction_started",
    "construction_half",
    "construction_finished",
    "construction_cancelled",
)
GFX = True


def stacks(rows):
    """Pieces or rounds by item id."""
    found = {}
    for name, count in rows:
        found[name] = found.get(name, 0) + count
    return found


def game(slot):
    return json.loads(slot.read_bytes())["game"]


def more_maps(names):
    """The pit and the grave lie in the map records north and west."""
    return [f"maps/3.3.0/{name}.0.map" for name in ("100.99", "99.100")]


def verify(stage):
    """Match every record of BN: where, how far, which plan and what is in it."""
    native = {}
    for cell in stage.cells:
        x, y, _ = cell["coordinates"]
        rows = cell.get("partial_constructions", [])
        for i in range(0, len(rows), 6):
            dx, dy, _, counter, plan, items = rows[i : i + 6]
            parts = stacks((it["typeid"], it.get("charges", 1)) for it in items)
            native[x * 12 + dx, y * 12 + dy] = (counter, plan, parts)
    area = game(stage.slot)["compatibility"]["imported"]["nearby"]
    ox, oy, _ = area["origin"]
    kept = {}
    for at, site in area.get("extras", {}).get("sites", []):
        parts = stacks(
            (it["id"], it.get("charges") or it.get("count", 1))
            for it in site.get("parts", [])
        )
        kept[ox + at["x"], oy + at["y"]] = (site["counter"], site.get("plan"), parts)
    check(kept == native, f"{stage.name} unfinished constructions")
    sites = {
        "construction_started": 1,
        "construction_half": 3,
        "construction_finished": 2,
        "construction_cancelled": 2,
    }[stage.name]
    check(
        len(native) == sites
        and stage.report["bn_import"]["world"]["unfinished"] == sites,
        f"{stage.name} number of unfinished constructions",
    )


def resume(run):
    """The half wall east of the survivor is finished, and taken down."""

    def works(slot):
        zones = game(run.folder / slot)["state"]["world"]["settlement"]["zones"]
        return sorted(
            json.dumps(row)
            for floor in zones.values()
            for row in floor.get("works", {}).values()
        )

    done = run.play("done", ["--load", "construction_half"], "|6>|6>|6>")
    check(
        done["elapsed_moves"] == 135_000 and works("done") == ['"gone"'],
        "the half wall is finished in the moves that BN had left",
    )
    taken = run.play("taken", ["--load", "construction_half"], "|6--")
    boards = [it for it in taken["item_instances"] if it["id"] == "2x4"]
    check(
        taken["elapsed_moves"] == 0
        and works("taken") == ['"gone"']
        and len(boards) == 10
        and run.play("again", ["--load", "taken"], "") == taken,
        "the half wall is taken down and its materials are on the floor",
    )
