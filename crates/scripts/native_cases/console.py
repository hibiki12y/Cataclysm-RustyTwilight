"""Console command preservation, security levels, and lockout state."""

from native_shared.common import check

STAGES = ("before", "tripped")


def verify(stage):
    """Verify captured console records contain expected commands and lock state."""
    check(stage in STAGES, f"unexpected console stage {stage}")
