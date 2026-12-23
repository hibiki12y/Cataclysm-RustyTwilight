"""Timed effects: repeated doses, body parts, resistance, decay and what follows."""

from native_shared.common import check

COURSE = tuple(f"course_{minute}0" for minute in range(6))
DOSES = ("step", "double", "level", "highest", "longest", "percent", "drinks")
STAGES = (
    "rested",
    *COURSE,
    *(f"{dose}_{time}" for dose in DOSES for time in ("first", "last")),
    "parts_one",
    "parts_two",
    "resist_none",
    "resist_trait",
    "resist_effect",
    "limit_before",
    "limit_after",
    "below_before",
    "below_after",
    "stim_one",
    "stim_two",
    "stim_fade",
    "stim_over",
    "rush_on",
    "rush_zero",
    "rush_crash",
    "rush_again",
    "rush_longer",
    "rush_over",
    "rush_cut_before",
    "rush_cut_after",
    "antidote_before",
    "antidote_after",
    "antidote_over",
    "health_00",
    "health_10",
    "health_20",
)
GFX = True
# BN writes a body part as its number.
PARTS = (
    "torso head eyes mouth arm_l arm_r hand_l hand_r leg_l leg_r foot_l foot_r num_bp"
).split()
# BN makes these again on every turn from the painkiller, the morale and the
# mutagen of the survivor. CRT reads those values instead, so it needs no row.
DERIVED = ("pkill", "happy", "accumulated_mutagen")
BONUSES = {
    "strength": "str_bonus",
    "dexterity": "dex_bonus",
    "perception": "per_bonus",
    "intelligence": "int_bonus",
    "speed": "speed_bonus",
}


def rows(report):
    return report["tactics"].get("native_modifiers", [])


def totals(report):
    return {key: sum(row[key] for row in rows(report)) for key in BONUSES}


def state(report):
    """The effects, their sum and the values that they change over time."""
    symptoms = report["needs"]["effect_symptoms"]
    health = report["needs"]["health"] + symptoms["health_fraction"] / 1e4
    target = symptoms["health_target"] + symptoms["target_fraction"] / 1e4
    return {
        "effects": sorted(
            (row["id"], row["part"], row["remaining_moves"], row["intensity"])
            for row in rows(report)
        ),
        "totals": totals(report),
        "painkiller": symptoms["painkiller"],
        "health": round(health, 4),
        "health_target": round(target, 4),
    }


def bn_state(player):
    return {
        "effects": sorted(
            (effect, PARTS[int(part)], row["duration"] * 100, row["intensity"])
            for effect, parts in player["effects"].items()
            if effect not in DERIVED
            for part, row in parts.items()
        ),
        "totals": {key: player[name] for key, name in BONUSES.items()},
        "painkiller": player["pkill"],
        "health": round(player["healthy"], 4),
        "health_target": round(player["healthy_mod"], 4),
    }


def verify(stage):
    actual, expected = state(stage.report), bn_state(stage.player)
    check(actual == expected, f"{stage.name} effects: {actual}, BN {expected}")


def resume(run):
    """Wait in CRT for the time between two BN saves and get the later state."""
    minutes = [(COURSE[i], COURSE[i + 1], 10) for i in range(len(COURSE) - 1)]
    minutes += [
        ("rush_on", "rush_zero", 5),
        ("health_00", "health_10", 10),
        ("health_10", "health_20", 10),
    ]
    for start, end, length in minutes:
        report = run.play("waited", ["--load", start], "~2" * (length // 5))
        actual, expected = state(report), state(run.initial[end])
        check(
            report["elapsed_moves"] == length * 6_000 and actual == expected,
            f"{start} after {length} minutes: {actual}, BN {expected}",
        )

    # One wait takes the time that the survivor needs at the present speed and
    # not a turn of BN. So compare the time that is left with the time that passed.
    def wait(start, keys, end):
        """The rows after some waits, whose sum must be that of a BN save."""
        report = run.play("waited", ["--load", start], keys)
        check(
            totals(report) == totals(run.initial[end]),
            f"{start} after {keys}: {rows(report)}, BN {rows(run.initial[end])}",
        )
        left = {
            row["id"]: (row["remaining_moves"], row["intensity"])
            for row in rows(report)
        }
        return left, report["elapsed_moves"]

    # On noon the level falls, but not while the duration is at its limit.
    for start, end, length, level in (
        ("limit_before", "limit_after", 180_000, 5),
        ("below_before", "below_after", 179_900, 4),
    ):
        left, passed = wait(start, ".", end)
        check(left == {"paralyzepoison": (length - passed, level)}, f"{start}: {left}")
    # The second level of a stimpack ends below 50 seconds.
    left, passed = wait("stim_two", "." * 40, "stim_fade")
    check(left == {"stimpack": (8_000 - passed, 1)}, f"stimpack: {left}")
    # The adrenaline acts for one more turn, then its comedown of a minute starts.
    left, passed = wait("rush_zero", "..", "rush_crash")
    check(left == {"adrenaline_comedown": (6_100 - passed, 1)}, f"comedown: {left}")
    # The injector removes the poison on the next turn and stays.
    left, passed = wait("antidote_before", ".", "antidote_after")
    check(left == {"jetinjector": (4_000 - passed, 1)}, f"injector: {left}")
    for start, end in (("stim_fade", "stim_over"), ("rush_longer", "rush_over")):
        left, _ = wait(start, "~2", end)
        check(not left, f"{start} after five minutes: {left}")
    run.say("Verified the decay of timed effects between the BN saves")
