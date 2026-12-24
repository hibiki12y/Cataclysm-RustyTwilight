"""Native BN save-import case for sm-stat-growth (S12)."""

GFX = True
STAGES = ["one_hulk", "earned", "spent_two", "spent_all", "overspent"]


def verify(stage):
    """Ensure BN stat growth upgrade counters are present in the capture."""
    source = stage.source
    player = source.get("player", {})
    if stage.name in ("spent_two", "spent_all", "overspent"):
        spent = (
            player.get("str_upgrade", 0)
            + player.get("dex_upgrade", 0)
            + player.get("int_upgrade", 0)
            + player.get("per_upgrade", 0)
        )
        assert spent > 0, f"expected spent upgrades in {stage.name}"
