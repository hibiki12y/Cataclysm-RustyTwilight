"""Native capture scenario for b-vehicle-contents (turret ammo and reactor fuel)."""

GFX = True
STAGES = ["loaded"]


def verify(stage):
    vehicles = stage.report.get("vehicles", [])
    assert vehicles, "expected imported CRT Gun Cart vehicle"
    return {"vehicles": len(vehicles)}
