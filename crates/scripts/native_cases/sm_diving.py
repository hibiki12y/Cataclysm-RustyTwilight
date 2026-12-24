"""Diving tanks, oxygen bottles, and imported underwater breath (S14)."""

import json

from native_shared.common import check

STAGES = (
    "breath_start",
    "breath_20",
    "breath_60",
    "tank_off",
    "tank_switched_on",
    "tank_on_130",
    "tank_last_charge",
    "tank_empty",
    "bottle_asthma_before",
    "bottle_asthma",
    "bottle_smoke_before",
    "bottle_smoke",
    "bottle_tired_before",
    "bottle_tired",
    "bottle_again_before",
    "bottle_again",
    "bottle_full_before",
    "bottle_full",
)


def verify(stage):
    data = json.loads(stage.slot.read_bytes())
    imported = data["game"]["compatibility"]["imported"]
    bn = stage.source["player"]
    str_max = max(0, int(bn.get("str_max", 8)))
    max_oxygen = 30 + 2 * str_max
    if bn.get("underwater", False):
        saved = imported.get("underwater")
        check(isinstance(saved, dict), f"{stage.name} missing imported underwater state")
        expected = max(0, min(max_oxygen, int(bn.get("oxygen", 0))))
        check(
            saved.get("oxygen") == expected,
            f"{stage.name} oxygen {saved.get('oxygen')} != {expected}",
        )
    else:
        check(
            "underwater" not in imported,
            f"{stage.name} unexpected underwater state on dry land",
        )
