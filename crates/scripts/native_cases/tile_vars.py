"""Texts that BN keeps on furniture and terrain."""

import json

from native_shared.common import check

STAGES = ("tile_vars", "tile_vars_changed")
GFX = True


def native_tile_vars(stage, report, cells, slot):
    """Match every text on every square, and expect no text anywhere else."""
    imported = json.loads(slot.read_bytes())["game"]["compatibility"]["imported"]
    area = imported["nearby"]
    ox, oy, _ = area["origin"]
    counts = {}
    for layer in ("furniture", "terrain"):
        native = {}
        for cell in cells:
            x, y, _ = cell["coordinates"]
            rows = cell[f"{layer}_vars"]
            for (dx, dy), texts in zip(rows[::2], rows[1::2]):
                native[x * 12 + dx, y * 12 + dy] = texts
        kept = area["extras"][f"{layer}_vars"]
        check(
            {(ox + p["x"], oy + p["y"]): texts for p, texts in kept} == native,
            f"{stage} {layer} variables",
        )
        counts[layer] = len(native)
    furniture, terrain = (7, 5) if stage == "tile_vars" else (5, 4)
    check(
        counts == {"furniture": furniture, "terrain": terrain}
        and report["bn_import"]["world"]["tile_vars"] == counts,
        f"{stage} number of squares with variables",
    )


def continue_tile_vars(play, initial, folder):
    """The texts stay as BN wrote them while the game goes on."""

    def extras(slot):
        game = json.loads((folder / slot).read_bytes())["game"]
        return game["compatibility"]["imported"]["nearby"]["extras"]

    for stage in initial:
        waited = play("waited", ["--load", stage], "..")
        check(
            waited["elapsed_moves"] > 0
            and extras("waited") == extras(stage)
            and play("again", ["--load", "waited"], "") == waited,
            f"{stage} variables after waiting and a reload",
        )


def more_maps(names):
    """The room covers four map records. Two more tiles lie south of it."""
    around = ("99.99", "100.99", "99.100", "100.101")
    return [f"maps/3.3.0/{name}.0.map" for name in around]


def verify(stage):
    native_tile_vars(stage.name, stage.report, stage.cells, stage.slot)


def resume(run):
    continue_tile_vars(run.play, run.initial, run.folder)
