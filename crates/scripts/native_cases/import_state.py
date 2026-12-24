"""Native capture scenario for `items-import-state` (`import_state_test.cpp`)."""

import json

from native_cases.item_vars import rows
from native_shared.common import check

GFX = True
SEED = "317"

STAGES = ("kept", "disassembled")


def _checkpoint_items(stage):
    world = json.loads(stage.slot.read_bytes())["game"]["state"]["world"]
    return list(rows(world))


def verify(stage):
    check(stage.report is not None, f"{stage.name}: missing CRT import report")
    items = _checkpoint_items(stage)
    if stage.name == "kept":
        by_id = {}
        for row in items:
            by_id.setdefault(row.get("kind"), []).append(row)
        # Verify sheet components, burnt jeans, knife bonuses/techniques,
        # gun bonuses, radio frequency, rad_badge irradiation and rock light.
        sheet = [r for r in by_id.get("sheet", []) if r.get("native", {}).get("components")]
        check(sheet, "kept: missing imported sheet components")
        comps = {c["id"]: c["count"] for c in sheet[0]["native"]["components"]}
        check(comps == {"rag": 3, "felt_patch": 1}, f"kept: unexpected components {comps}")
        burnt = [r for r in by_id.get("jeans", []) if r.get("native", {}).get("burnt") == 3]
        check(burnt, "kept: missing burnt=3 jeans")
        knife_bonus = [
            r
            for r in by_id.get("knife_combat", [])
            if r.get("native", {}).get("bonuses", {}).get("melee_damage")
        ]
        check(knife_bonus, "kept: missing knife melee_damage bonuses")
        gun_bonus = [
            r
            for r in by_id.get("glock_19", [])
            if r.get("native", {}).get("bonuses", {}).get("range") == 3
        ]
        check(gun_bonus, "kept: missing glock_19 range bonus")
        radio = [r for r in by_id.get("radio_on", []) if r.get("native", {}).get("frequency") == 7]
        check(radio, "kept: missing radio frequency=7")
        badge = [
            r for r in by_id.get("rad_badge", []) if r.get("native", {}).get("irradiation") == 45
        ]
        check(badge, "kept: missing rad_badge irradiation=45")
        glow = [
            r
            for r in by_id.get("rock", [])
            if r.get("native", {}).get("light", {}).get("intensity") == 300
        ]
        check(glow, "kept: missing rock light=300")
    elif stage.name == "disassembled":
        kinds = {row.get("kind") for row in items}
        check("rag" in kinds and "felt_patch" in kinds, f"disassembled: missing parts in {kinds}")
