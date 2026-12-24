"""Faction food_supply and relations round-trip across BN import."""

import json

from native_shared.common import check, unpack

STAGES = ("start", "changed")
GFX = True


def verify(stage):
    """Compare BN master.gsav faction records against CRT's imported checkpoint."""
    master = unpack((stage.world / "master.gsav").read_bytes())
    bn_factions = {row["id"]: row for row in master.get("factions", [])}
    saved = json.loads(stage.slot.read_bytes())["game"]["compatibility"]["imported"]
    missions = saved.get("missions", {})
    crt_records = missions.get("faction_records", {})
    crt_factions = missions.get("factions", {})

    if stage.name == "changed":
        check(
            crt_records.get("free_merchants", {}).get("food_supply") == 4321,
            f"free_merchants food_supply mismatch: {crt_records.get('free_merchants')}",
        )
        check(
            crt_records.get("old_guard", {}).get("food_supply") == -7,
            f"old_guard food_supply mismatch: {crt_records.get('old_guard')}",
        )
        rel = crt_records.get("free_merchants", {}).get("relations", {})
        check(
            rel.get("old_guard", {}).get("kill on sight") is True,
            f"free_merchants->old_guard relation mismatch: {rel}",
        )
        guard_rel = crt_records.get("old_guard", {}).get("relations", {})
        check(
            "crt_missing_faction" not in guard_rel,
            f"undefined faction relation should be omitted: {guard_rel}",
        )
    for fid in ("free_merchants", "old_guard"):
        if fid in bn_factions and fid in crt_factions:
            check(
                crt_factions[fid]["likes"] == bn_factions[fid]["likes_u"],
                f"{fid} likes mismatch",
            )
            check(
                crt_factions[fid]["respect"] == bn_factions[fid]["respects_u"],
                f"{fid} respect mismatch",
            )
