"""Smoke case for `b_monster_ecology_test.cpp` (`[crt_native_ecology]`)."""

STAGES = ("ecology", "ecology_after", "ecology_later")


def verify(stage):
    """Verify imported ecology stage completed without error."""
    assert stage.name in STAGES
    assert stage.world is not None
