"""Native capture scenario for `combat-self-destruct` (`combat_self_destruct_test.cpp`)."""

import json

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


def prepare(stage, avatar):
    """A blast can kill the survivor, who stands beside it. CRT refuses a dead
    survivor, so heal the copy."""
    head, body = avatar.read_bytes().split(b"\n", 1)
    save = json.loads(body)
    for part in save["player"]["body"].values():
        if "hp_max" in part:
            part["hp_cur"] = part["hp_max"]
    avatar.write_bytes(head + b"\n" + json.dumps(save).encode())


def verify(stage):
    assert stage.report is not None, f"{stage.name}: missing CRT import report"
