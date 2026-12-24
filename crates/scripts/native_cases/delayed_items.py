"""Native BN save-import case for items-furnaces-delayed (I06:furnaces.delayed)."""

GFX = True
STAGES = ("burning", "finished")


def verify(stage):
    """Ensure BN delayed_transform captures loaded cleanly."""
    assert stage.source.get("player") is not None, f"missing player in {stage.name}"
