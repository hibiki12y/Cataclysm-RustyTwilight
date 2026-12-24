"""Hallucination monsters captured by tests/rusty_twilight/combat_hallucinations_test.cpp."""

from native_shared.common import check

STAGES = ("visions", "struck", "beside_wasp")


def verify(stage):
    report, name = stage.report, stage.name
    monsters = report.get("monsters", [])
    if name == "visions":
        hallu = [m for m in monsters if m.get("hallucination")]
        check(len(hallu) >= 1, f"{name}: expected imported hallucination(s), got {monsters}")
    elif name == "struck":
        check(report.get("kills", 0) == 0, f"{name}: hallucination must not add kill count")
    elif name == "beside_wasp":
        check(
            any(m.get("id") == "mon_wasp" for m in monsters),
            f"{name}: expected mon_wasp alongside hallucination",
        )
