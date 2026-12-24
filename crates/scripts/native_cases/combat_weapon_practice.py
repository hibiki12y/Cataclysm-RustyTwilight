"""Skill exercise from single blows and attacks, at level caps and after kills."""

from native_shared.common import check

SKILLS = ("melee", "bashing", "cutting", "stabbing", "unarmed", "dodge")
# The range of exercise that BN gave for each skill, by stage. Each range is
# that of one blow at focus 100: melee_train draws rng(5, 10) for a hit and
# rng(2, 5) for a miss, and melee gets half of its draw.
HIT, MISS = (5, 10), (2, 5)
HALF_HIT, HALF_MISS = (3, 5), (1, 3)
STAGE_RANGES = {
    "bat_hit": {"melee": HALF_HIT, "bashing": (4, 10)},
    "bat_miss": {"melee": HALF_MISS, "bashing": (1, 5)},
    "knife_hit": {"melee": HALF_HIT, "stabbing": (4, 9), "bashing": (0, 1)},
    "knife_miss": {"melee": HALF_MISS, "stabbing": (1, 5), "bashing": (0, 1)},
    "fists_hit": {"melee": HALF_HIT, "unarmed": (4, 10)},
    "fists_miss": {"melee": HALF_MISS, "unarmed": (1, 5)},
    "knuckles_hit": {"melee": HALF_HIT, "unarmed": (4, 10)},
    "knuckles_miss": {"melee": HALF_MISS, "unarmed": (1, 5)},
    "zweihander_reach": {"melee": HALF_HIT, "stabbing": (3, 7), "bashing": (1, 4)},
    "armored_hit": {"melee": HALF_HIT, "unarmed": (4, 10)},
    "cap_five": {"melee": HALF_MISS, "bashing": (1, 5)},
    "cap_six": {},
    "kill": {"melee": HALF_HIT, "bashing": (4, 10)},
    "dodged": {"dodge": (8, 8)},
    "struck": {"dodge": (4, 4)},
    "grab_dodged": {"dodge": (20, 20)},
    "boomed": {"dodge": (10, 10)},
}
STAGES = tuple(STAGE_RANGES)
GFX = True


def verify(stage):
    """CRT keeps the exercise and the level of every skill of the BN save."""
    skills = stage.source["player"]["skills"]
    training = stage.report["training"]
    expected = STAGE_RANGES[stage.name]
    level = {"cap_five": 5, "cap_six": 6}.get(stage.name, 0)
    for skill in SKILLS:
        native = skills[skill]
        low, high = expected.get(skill, (0, 0))
        check(
            native["level"] == level and low <= native["exercise"] <= high,
            f"{stage.name} {skill}: BN gave {native['level']} {native['exercise']}",
        )
        check(
            training["skills"].get(skill, 0) == native["level"]
            and training["practice"].get(skill, 0) == native["exercise"],
            f"{stage.name} {skill}: the import changed the exercise",
        )
    return None
