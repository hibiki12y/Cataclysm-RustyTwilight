"""Clothing mods, reinforcement below zero damage, and sewing practice."""

from native_shared.common import check

STAGES = ("plain", "changed")
GFX = True


def verify(stage):
    """Compare the saved garments of BN with the CRT import."""
    items = stage.player.get("inv", [])
    check(isinstance(items, list), f"{stage.name} missing inventory")
    if stage.name == "changed":
        flags = {
            f
            for row in items
            if isinstance(row, dict)
            for f in row.get("item_tags", [])
        }
        check(
            "leather_padded" in flags or "steel_padded" in flags,
            f"{stage.name} missing modded garment flags: {flags}",
        )
