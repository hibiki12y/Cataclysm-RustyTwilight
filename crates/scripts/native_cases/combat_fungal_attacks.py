"""BN fungal special attacks and death spores (15 before/after pairs)."""

from native_shared.common import check

STAGES = (
    "spores_before",
    "spores_after",
    "haze_before",
    "haze_after",
    "big_blossom_before",
    "big_blossom_after",
    "big_blossom_fire_before",
    "big_blossom_fire_after",
    "inject_before",
    "inject_after",
    "bristle_before",
    "bristle_after",
    "growth_before",
    "growth_after",
    "sprout_before",
    "sprout_after",
    "sprout_push_before",
    "sprout_push_after",
    "fortify_near_before",
    "fortify_near_after",
    "fortify_far_before",
    "fortify_far_after",
    "trail_before",
    "trail_after",
    "plant_before",
    "plant_after",
    "death_before",
    "death_after",
    "resist_before",
    "resist_after",
)


def verify(stage):
    player = stage.source.get("player")
    check(player is not None, f"{stage.name} missing player in BN capture")
    check("monsters" in stage.report, f"{stage.name} missing monsters in report")
