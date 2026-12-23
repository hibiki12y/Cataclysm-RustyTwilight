"""Plants that BN keeps as furniture with the seed under it."""

import json

from native_shared.common import check

STAGES = ("sown", "growing", "stale", "ripe")
GFX = True

# The squares of the capture, from the survivor, with the furniture that CRT
# shows for each stage of the capture. BN has updated only sown, growing and
# ripe, where CRT must show what BN saved. CRT brings the stale save to what
# BN shows after enough updates, which is the ripe save.
PLOTS = {
    (-2, -2): ("seed_zucchini", "f_plant", "seed seedling harvest harvest"),
    (0, -2): ("seed_carrot", "f_plant", "seed seed mature mature"),
    (2, -2): ("seed_zucchini", "f_planter", "seed seedling harvest harvest"),
    (-2, 2): ("mushroom_culture", "f_rack_mushroom", "seed seed seedling seedling"),
    (0, 2): ("seed_zucchini", "f_plant", "mature harvest harvest harvest"),
    (2, 2): ("seed_zucchini", "f_plant", "seed seedling harvest harvest"),
}


def more_maps(names):
    """The plots lie in four map records around the survivor."""
    around = ("99.99", "100.99", "99.100")
    return [f"maps/3.3.0/{name}.0.map" for name in around]


def verify(stage):
    imported = json.loads(stage.slot.read_bytes())["game"]["compatibility"]["imported"]
    area = imported["nearby"]
    ox, oy, _ = area["origin"]
    x, y, _ = stage.player["abs_pos"]
    index = STAGES.index(stage.name)
    crops = {(p["x"], p["y"]): crop for p, crop in area["extras"]["crops"]}
    furniture = {
        (c["at"]["x"] + dx, c["at"]["y"] + dy): name
        for c in area["chunks"]
        for dx, dy, name in c["furniture"]
    }
    ground = {(p["x"], p["y"]) for p, _ in area["ground"]}
    native = {}
    born = {}
    for cell in stage.cells:
        cx, cy, _ = cell["coordinates"]
        for dx, dy, name in cell["furniture"]:
            native[cx * 12 + dx, cy * 12 + dy] = name
        for dx, dy, items in zip(*[iter(cell["items"])] * 3):
            for item in items:
                born[cx * 12 + dx, cy * 12 + dy] = item.get("bday")
    bn = {}
    for (dx, dy), (seed, family, names) in PLOTS.items():
        at = (x - ox + dx, y - oy + dy)
        label = f"{stage.name} plot {dx},{dy}"
        check(crops.get(at, {}).get("seed") == seed, f"{label} seed")
        check(furniture.get(at) == f"{family}_{names.split()[index]}", f"{label} stage")
        check(at not in ground, f"{label} ground items")
        square = (x + dx, y + dy)
        bn[dx, dy] = native.get(square)
        check(
            stage.name == "stale" or furniture.get(at) == bn[dx, dy],
            f"{label} differs from BN",
        )
        check(
            square in born and crops[at].get("born") == born[square],
            f"{label} birthday",
        )
    check(
        stage.report["bn_import"]["world"]["crops"] == len(crops) >= len(PLOTS),
        f"{stage.name} number of crops",
    )
    shown = {
        plot: furniture[x - ox + plot[0], y - oy + plot[1]] for plot in PLOTS
    }
    return {"crt": shown, "bn": bn}


def resume(run):
    """The stale save is brought to BN's ripe one. Harvest only once."""
    check(
        run.expected["stale"]["crt"] == run.expected["ripe"]["bn"],
        "stale differs from the updated BN save",
    )

    def state(slot):
        return json.loads((run.folder / slot).read_bytes())["game"]["state"]["world"]

    def crops(slot):
        zones = state(slot)["settlement"]["zones"]
        return sum(len(zone.get("crops", {})) for zone in zones.values())

    # The mature plot is ripe in this stage, two squares south.
    beside = run.play("beside", ["--load", "growing"], "2")
    harvested = run.play("harvested", ["--load", "beside"], "|2h.")
    check(
        crops("harvested") == crops("beside") - 1
        and harvested["elapsed_moves"] > beside["elapsed_moves"]
        and run.play("reopened", ["--load", "harvested"], "") == harvested,
        "harvest after the import",
    )
    # The client refuses the whole replay, so nothing can be spent or made.
    try:
        run.play("again", ["--load", "reopened"], "|2h.")
    except RuntimeError as error:
        check("crop not ready" in str(error), f"a second harvest: {error}")
    else:
        check(False, "a second harvest was accepted")
