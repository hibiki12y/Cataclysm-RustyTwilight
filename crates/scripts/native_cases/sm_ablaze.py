"""Survivor fire, rolling/dousing, water extinguishing, and burning clothes."""

from native_shared.common import check

HEAT_AMOUNTS = (1, 5, 20, 50)
HEAT_GARMENTS = ("jacket_leather", "tshirt")
STAGES = (
    "fire_start",
    "fire_later",
    "pat_before",
    "pat_standing",
    "pat_rolling",
    "water_before",
    "water_after",
    *(
        stage
        for amount in HEAT_AMOUNTS
        for garment in HEAT_GARMENTS
        for stage in (f"heat_{amount}_{garment}_before", f"heat_{amount}_{garment}")
    ),
)
GFX = True


def _effects(report, eff_id):
    return [
        row
        for row in report["tactics"].get("native_modifiers", [])
        if row["id"] == eff_id
    ]


def verify(stage):
    onfire = _effects(stage.report, "onfire")
    downed = stage.report["tactics"]["conditions"].get("downed", 0)
    if stage.name in ("fire_start", "pat_before", "water_before"):
        check(bool(onfire), f"{stage.name} expected onfire, got {onfire}")
    elif stage.name == "pat_standing":
        check(downed > 0, f"{stage.name} expected downed, got {downed}")
    elif stage.name == "water_after":
        check(not onfire, f"{stage.name} expected water to clear onfire: {onfire}")
    elif stage.name.startswith("heat_") and stage.name.endswith("_before"):
        check(not onfire, f"{stage.name} expected clean torso before heat: {onfire}")
