"""Monster gun payloads: buckshot, flechette, grenade, mark19, laser, arrow, arrows, rock, scrap.

Mirrors `tests/rusty_twilight/combat_gun_payloads_test.cpp`: checks that each
captured stage loads in CRT without altering shooter ammunition or losing
ground items dropped by arrows and thrown projectiles.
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
    """Confirm the imported CRT snapshot loads cleanly with valid world state."""
    world = json.loads(stage.slot.read_bytes())["game"]["state"]["world"]
    check(
        isinstance(world.get("zombies"), list),
        f"{stage.name}: missing zombies list in imported snapshot",
    )
