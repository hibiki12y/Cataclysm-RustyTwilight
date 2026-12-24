"""Engine faults on gas and diesel carts (`tests/rusty_twilight/items_engine_faults_test.cpp`)."""

from native_shared.common import check

STAGES = ("faults", "gas_mended", "mended")
GFX = True

GAS_FAULTS = {
    "fault_engine_belt_drive",
    "fault_engine_filter_air",
    "fault_engine_filter_fuel",
    "fault_engine_pump_fuel",
}
DIESEL_FAULTS = {
    "fault_engine_glow_plug",
    "fault_engine_immobiliser",
    "fault_engine_pump_diesel",
    "fault_engine_pump_water",
    "fault_engine_starter",
}


def vehicle_faults(cells):
    """Map vehicle name to the set of engine faults across its parts."""
    found = {}
    for cell in cells:
        for veh in cell.get("vehicles", []):
            name = veh.get("name", "")
            faults = set()
            for part in veh.get("parts", []):
                base = part.get("base") or {}
                faults.update(base.get("faults", []))
            found[name] = faults
    return found


def verify(stage):
    """Verify the expected gas and diesel engine faults for each capture stage."""
    found = vehicle_faults(stage.cells)
    check(
        "CRT Gas Cart" in found and "CRT Diesel Cart" in found,
        f"{stage.name}: missing test carts in {sorted(found)}",
    )
    if stage.name == "faults":
        check(found["CRT Gas Cart"] == GAS_FAULTS, f"gas: {found['CRT Gas Cart']}")
        check(
            found["CRT Diesel Cart"] == DIESEL_FAULTS,
            f"diesel: {found['CRT Diesel Cart']}",
        )
    elif stage.name == "gas_mended":
        check(not found["CRT Gas Cart"], f"gas not mended: {found['CRT Gas Cart']}")
        check(
            found["CRT Diesel Cart"] == DIESEL_FAULTS,
            f"diesel: {found['CRT Diesel Cart']}",
        )
    elif stage.name == "mended":
        check(not found["CRT Gas Cart"], f"gas not mended: {found['CRT Gas Cart']}")
        check(
            not found["CRT Diesel Cart"],
            f"diesel not mended: {found['CRT Diesel Cart']}",
        )
    return {k: sorted(v) for k, v in found.items()}
