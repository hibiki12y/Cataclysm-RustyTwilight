"""Plants that BN keeps as furniture with the seed under it."""

import json

from native_shared.common import check

STAGES = ("sown", "growing", "stale", "ripe")
GFX = True

# The squares of the capture, from the survivor, with the furniture that CRT
# shows for each stage of the capture. BN has updated only sown, growing and
# ripe. CRT brings the stale save to what BN shows after enough updates.
PLOTS = {
    (-2, -2): ("seed_zucchini", "f_plant", "seed seedling harvest harvest"),
    (0, -2): ("seed_carrot", "f_plant", "seed seed mature mature"),
    (2, -2): ("seed_zucchini", "f_planter", "seed seedling harvest harvest"),
    (-2, 2): ("mushroom_culture", "f_rack_mushroom", "seed seed seedling seedling"),
    (0, 2): ("seed_zucchini", "f_plant", "mature harvest harvest harvest"),
    (2, 2): ("seed_zucchini", "f_plant", "seed seedling harvest harvest"),
}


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
    for (dx, dy), (seed, family, names) in PLOTS.items():
        at = (x - ox + dx, y - oy + dy)
        label = f"{stage.name} plot {dx},{dy}"
        check(crops.get(at, {}).get("seed") == seed, f"{label} seed")
        check(furniture.get(at) == f"{family}_{names.split()[index]}", f"{label} stage")
        check(at not in ground, f"{label} ground items")
    check(
        stage.report["bn_import"]["world"]["crops"] == len(crops) >= len(PLOTS),
        f"{stage.name} number of crops",
    )
