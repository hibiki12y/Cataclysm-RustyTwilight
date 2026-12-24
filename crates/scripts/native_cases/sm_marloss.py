"""The marloss colors up to THRESH_MYCUS and a datura trip (M03)."""

import json

from native_shared.common import check

STAGES = (
    "start",
    "one_color",
    "two_colors",
    "thresh_marloss",
    "thresh_mycus",
    "datura",
)
GFX = True
MARLOSS = {
    "MARLOSS",
    "MARLOSS_BLUE",
    "MARLOSS_YELLOW",
    "THRESH_MARLOSS",
    "THRESH_MYCUS",
}


def verify(stage):
    """The traits, cravings and the datura of BN come over."""
    world = json.loads(stage.slot.read_bytes())["game"]["state"]["world"]
    mutations = world.get("mutations", {})
    held = set(mutations.get("base", [])) | set(mutations.get("imported", []))
    expected = MARLOSS & set(stage.player["mutations"])
    check(held & MARLOSS == expected, f"{stage.name} traits: {held & MARLOSS}, BN {expected}")
    check("marloss" not in mutations, f"{stage.name}: an import has no marloss meals")
    if stage.name == "datura":
        effects = {
            row["id"] for row in stage.report["tactics"].get("native_modifiers", [])
        }
        check("datura" in effects, f"{stage.name} effects: {effects}")
