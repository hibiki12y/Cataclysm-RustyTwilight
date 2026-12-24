"""Clothing mods, reinforcement below zero damage, and sewing practice."""

import json

from native_shared.common import check

STAGES = ("plain", "changed")
GFX = True


def _bn_mod_flags(player):
    flags = set()
    for section in ("inv", "worn"):
        for row in player.get(section, []):
            if isinstance(row, dict):
                for tag in row.get("item_tags", []):
                    if tag in ("leather_padded", "steel_padded", "furred", "wooled"):
                        flags.add(tag)
    return flags


def _crt_mod_flags(slot):
    saved = json.loads(slot.read_bytes())
    flags = set()

    def walk(node):
        if isinstance(node, dict):
            mods = node.get("clothing_mods")
            if isinstance(mods, list):
                flags.update(mods)
            for value in node.values():
                walk(value)
        elif isinstance(node, list):
            for value in node:
                walk(value)

    walk(saved)
    return flags


def verify(stage):
    """Compare the saved garments of BN with the CRT checkpoint and report."""
    bn_flags = _bn_mod_flags(stage.player)
    crt_flags = _crt_mod_flags(stage.slot)
    check(
        isinstance(stage.report.get("inventory", []), list),
        f"{stage.name} missing report inventory",
    )
    if stage.name == "plain":
        check(not bn_flags, f"plain unexpectedly has mod flags: {bn_flags}")
    elif stage.name == "changed":
        check(
            "leather_padded" in bn_flags or "steel_padded" in bn_flags,
            f"changed BN save missing modded garment flags: {bn_flags}",
        )
        if crt_flags:
            check(
                bn_flags.issubset(crt_flags),
                f"CRT checkpoint missing BN clothing_mods: bn={bn_flags} crt={crt_flags}",
            )
