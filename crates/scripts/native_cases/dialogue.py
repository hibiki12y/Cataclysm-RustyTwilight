"""Imported resident dialogue topics, meeting state, and npctalk variables."""

STAGES = ("strangers", "met")


def verify(stage):
    """Ensure imported dialogue state round-trips cleanly without reset warning."""
    warnings = stage.report.get("warnings", [])
    assert not any(
        "Other dialogue progress resets." in w for w in warnings
    ), f"unexpected dialogue reset warning: {warnings}"
    return stage.name
