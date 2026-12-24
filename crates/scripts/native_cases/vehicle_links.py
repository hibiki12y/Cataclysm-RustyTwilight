"""Racked, towed, ringing, crewed, zoned and summoned vehicles."""

from native_shared.common import check

GFX = True
STAGES = ("rack_before", "links", "summon_4", "rack_unloaded", "tow_released")


def verify(stage):
    # A racked vehicle is not listed, and its parts are not on the carrier.
    vehicles = stage.report.get("vehicles", [])
    named = {(v.get("identity") or {}).get("name"): v for v in vehicles}
    loaded = stage.name in ("links", "summon_4")
    check("Carrier" in named, f"{stage.name}: carrier expected, got {list(named)}")
    check(
        ("Racked bicycle" in named) != loaded,
        f"{stage.name}: unexpected bicycle among {list(named)}",
    )
    if loaded:
        parts = len(named["Carrier"]["parts"])
        check(parts == 6, f"{stage.name}: the carrier has {parts} parts")
        systems = [v.get("systems", {}) for v in vehicles]
        ringing = sum(s.get("ignition", {}).get("alarm", False) for s in systems)
        summoned = sum("summoned" in s for s in systems)
        check(ringing == 1, f"{stage.name}: {ringing} ringing alarms")
        check(summoned == 1, f"{stage.name}: {summoned} summoned vehicles")
    return {"vehicles": len(vehicles)}
