"""Native capture scenario for b-vehicle-contents (turret ammo and reactor fuel)."""

from native_shared.common import check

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
    for name, fuel, charges in (
        ("minireactor", "plut_cell", 1234),
        ("hydrogen_cell_part", "c_hydrogen_gas", 250),
    ):
        got = parts[name].get("fuel"), parts[name].get("charges")
        check(got == (fuel, charges), f"{name} holds {got}")
    for name, ammo, charges in (
        ("m249", "556", 137),
        ("mounted_m240", "762_51", 61),
        ("mounted_browning", "50bmg", 23),
        ("mounted_mk19", "40x53mm_m430a1", 7),
    ):
        got = parts[name].get("contents")
        check(got == [{"id": ammo, "charges": charges}], f"{name} holds {got}")
    return {"vehicles": len(vehicles), "parts": len(parts)}
