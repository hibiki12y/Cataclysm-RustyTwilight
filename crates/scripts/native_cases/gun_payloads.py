"""Monster gun payloads: buckshot, flechette, grenade, mark19, laser, arrow, arrows, rock, scrap.

Mirrors `tests/rusty_twilight/combat_gun_payloads_test.cpp`: checks that each
captured stage loads in CRT with valid `zones`/`monsters` state matching the
`WorldSnapshot` schema.
"""

import json

from native_shared.common import check

STAGES = (
    "buckshot_ready",
    "buckshot",
    "flechette_ready",
    "flechette",
    "grenade_ready",
    "grenade",
    "mark19_ready",
    "mark19",
    "laser_ready",
    "laser",
    "arrow_ready",
    "arrow",
    "arrows_ready",
    "arrows",
    "rock_ready",
    "rock",
    "scrap_ready",
    "scrap",
)
GFX = True


def verify(stage):
    """Confirm the imported CRT snapshot loads cleanly with zones and monsters."""
    world = json.loads(stage.slot.read_bytes())["game"]["state"]["world"]
    zones = world.get("zones")
    check(
        isinstance(zones, list) and len(zones) > 0,
        f"{stage.name}: missing zones list in imported snapshot",
    )
    monsters = [m for z in zones for m in z.get("monsters", [])]
    check(
        isinstance(monsters, list) and len(monsters) > 0,
        f"{stage.name}: expected monsters in imported snapshot",
    )
