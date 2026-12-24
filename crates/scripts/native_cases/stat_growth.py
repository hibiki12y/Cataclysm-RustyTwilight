"""Native BN save-import case for sm-stat-growth (S12)."""

GFX = True
STAGES = ("one_hulk", "earned", "spent_two", "spent_all", "overspent")


def verify(stage):
    """Ensure BN stat growth upgrade counters match the imported CRT state."""
    source = stage.source
    player = source.get("player", {})
    if stage.name in ("spent_two", "spent_all", "overspent"):
        str_u = player.get("str_upgrade", 0)
        dex_u = player.get("dex_upgrade", 0)
        int_u = player.get("int_upgrade", 0)
        per_u = player.get("per_upgrade", 0)
        assert str_u + dex_u + int_u + per_u > 0, f"expected spent upgrades in {stage.name}"
        growth = stage.slot.get("training", {}).get("stat_growth")
        assert growth is not None, f"missing training.stat_growth in {stage.name}"
        assert growth.get("str_upgrade", 0) == abs(str_u)
        assert growth.get("dex_upgrade", 0) == abs(dex_u)
        assert growth.get("int_upgrade", 0) == abs(int_u)
        assert growth.get("per_upgrade", 0) == abs(per_u)
