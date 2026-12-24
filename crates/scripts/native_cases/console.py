"""Console command preservation, security levels, and lockout state."""

from native_shared.common import check

STAGES = ("before", "tripped")


def _computers(cells):
    """Collect all computer records from captured submap cells."""
    found = {}
    for cell in cells:
        rows = cell.get("computers")
        if not isinstance(rows, list):
            continue
        for i in range(0, len(rows) - 1, 2):
            rec = rows[i + 1]
            if isinstance(rec, dict) and "name" in rec:
                found[rec["name"]] = rec
    return found


def verify(stage):
    """Verify captured console records contain expected commands and lock state."""
    check(stage.name in STAGES, f"unexpected console stage {stage.name}")
    computers = _computers(stage.cells)
    every = computers.get("CRT Every Command")
    check(every is not None, f"{stage.name}: missing CRT Every Command")
    check(
        len(every.get("options", [])) == 49,
        f"{stage.name}: expected 49 options on CRT Every Command",
    )
    check(
        len(every.get("failures", [])) == 10,
        f"{stage.name}: expected 10 failures on CRT Every Command",
    )
    secured = computers.get("Lab Terminal Omega")
    check(
        secured is not None and secured.get("security") == 5,
        f"{stage.name}: expected Lab Terminal Omega with security 5",
    )
    tripped = computers.get("Tripped Terminal")
    check(tripped is not None, f"{stage.name}: missing Tripped Terminal")
    if stage.name == "tripped":
        check(
            tripped.get("alerts") == 1,
            f"{stage.name}: expected Tripped Terminal alerts == 1",
        )
        check(
            tripped.get("next_attempt", 0) > 0,
            f"{stage.name}: expected Tripped Terminal next_attempt > 0",
        )
    check(stage.slot is not None, f"{stage.name}: missing checkpoint slot")
