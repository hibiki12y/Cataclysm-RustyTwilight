"""Native BN save-import case for b-map-records (B10:marks, B12:records)."""

GFX = True
STAGES = ("records", "records_10", "records_100", "records_later")


def verify(stage):
    """Ensure BN map record captures load cleanly."""
    assert stage.source.get("player") is not None, f"missing player in {stage.name}"
