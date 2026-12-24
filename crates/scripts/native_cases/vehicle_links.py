"""Racked, towed, ringing, crewed, zoned and summoned vehicles."""

from native_shared.common import check

GFX = True
STAGES = ("rack_before", "links", "summon_4", "rack_unloaded", "tow_released")


def verify(stage):
    vehicles = stage.report.get("vehicles", [])
    names = [v.get("identity", {}).get("name") or v.get("name") for v in vehicles]
    systems = [v.get("systems", {}) for v in vehicles]
    racked = sum("racked" in s for s in systems)
    check(
        "Carrier" in names and "Racked bicycle" in names,
        f"{stage.name}: carrier and bicycle expected, got {names}",
    )
    check(
        racked == (1 if stage.name in ("links", "summon_4") else 0),
        f"{stage.name}: {racked} racked vehicles",
    )
    if stage.name in ("links", "summon_4"):
        ringing = sum(s.get("ignition", {}).get("alarm", False) for s in systems)
        summoned = sum("summoned" in s for s in systems)
        check(ringing == 1, f"{stage.name}: {ringing} ringing alarms")
        check(summoned == 1, f"{stage.name}: {summoned} summoned vehicles")
    return {"vehicles": len(vehicles), "racked": racked}
