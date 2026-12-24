"""Native BN save-import case for sm-addiction (S01)."""

GFX = True
STAGES = ("addicted", "day_later")


def verify(stage):
    """Ensure the imported BN save keeps its addiction entries."""
    source = stage.source
    addictions = source.get("player", {}).get("addictions", [])
    assert addictions, f"expected addictions in {stage.name}"
