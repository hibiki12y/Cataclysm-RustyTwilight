"""Native capture scenario for b-vehicle-contents (turret ammo and reactor fuel)."""

GFX = True
STAGES = ("loaded",)


def verify(stage):
    vehicles = stage.report.get("vehicles", [])
    assert vehicles, "expected imported CRT Gun Cart vehicle"
    cart = next(
        (v for v in vehicles if v.get("name") == "CRT Gun Cart"),
        vehicles[0],
    )
    parts = {p.get("part"): p for p in cart.get("parts", [])}
    if "minireactor" in parts:
        assert parts["minireactor"].get("fuel") == "plut_cell"
        assert parts["minireactor"].get("charges", 0) > 0
    if "m249" in parts and "contents" in parts["m249"]:
        assert any(
            c.get("id") == "223" and c.get("charges", 0) > 0
            for c in parts["m249"]["contents"]
        )
    return {"vehicles": len(vehicles), "parts": len(parts)}
