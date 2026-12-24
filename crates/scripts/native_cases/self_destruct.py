"""Native capture scenario for `combat-self-destruct` (`combat_self_destruct_test.cpp`)."""

GFX = True
SEED = "317"

STAGES = tuple(
    [
        f"{case}_{phase}"
        for case in ("grenade", "flashbang", "emp", "c4", "gas", "grub")
        for phase in ("before", "lit", "after")
    ]
    + ["grenade_killed"]
    + [
        f"{det}_{phase}"
        for det in (
            "det_full",
            "det_grenade",
            "det_flash",
            "det_gas",
            "det_c4",
            "det_empty",
            "det_elite",
        )
        for phase in ("before", "dropped", "ticking", "after")
    ]
)


def verify(stage):
    assert stage.report is not None, f"{stage.name}: missing CRT import report"
