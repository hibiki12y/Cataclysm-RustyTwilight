"""The record of meals and the food mood that BN's meals left behind."""

import json

from native_shared.common import check

# BN logged these meals. diet_bored holds two old apples around newer meals.
STAGES = (
    "diet_empty",
    "diet_bored",
    "diet_vegetarian",
    "diet_cannibal",
    "diet_rotten",
    "diet_saprophage_rotten",
    "diet_saprophage_fresh",
)
# The number of meals in the record of each save, and one mood BN showed.
MEALS = dict(zip(STAGES, (0, 9, 1, 1, 1, 1, 1)))
MOODS = {
    "diet_bored": ("morale_food_good", None),
    "diet_vegetarian": ("morale_vegetarian", -75),
    "diet_cannibal": ("morale_cannibal", 20),
    "diet_rotten": ("morale_food_bad", -10),
    "diet_saprophage_rotten": ("morale_food_good", 3),
    "diet_saprophage_fresh": ("morale_no_digest", -75),
}


def verify(stage):
    world = json.loads(stage.slot.read_bytes())["game"]["state"]["world"]
    record = world.get("features", {}).get("diet", {}).get("meals", [])
    turn = stage.source["turn"]
    bn = [
        (row["type_id"], row["time"] - turn)
        for row in stage.player.get("consumption_history", [])
    ]
    actual = [(row["item"], row["at"]) for row in record]
    check(actual == bn, f"{stage.name} meals: {actual}, BN {bn}")
    check(len(actual) == MEALS[stage.name], f"{stage.name} meal count {len(actual)}")
    entries = world.get("training", {}).get("ledger", {}).get("entries", [])
    moods = {row["kind"]: row["bonus"] for row in entries}
    expected = {row["type"]: row["bonus"] for row in stage.player["morale"]}
    check(moods == expected, f"{stage.name} moods: {moods}, BN {expected}")
    if stage.name in MOODS:
        kind, points = MOODS[stage.name]
        check(
            kind in moods and (points is None or moods[kind] == points),
            f"{stage.name} {kind}: {moods.get(kind)}",
        )
