"""Sleep debt, lack of sleep, rest, the calorie limit and what a save keeps."""

from native_shared.common import check, unpack

DEBTS = (0, 2880, 4320, 5760, 7200, 8640)
TIRED = (382, 383, 575, 700)
BEDS = ("bed", "makeshift_bed", "floor")
# The limits of BN with EATDEAD, EATHEALTH and both.
LIMITS = {"none": 17_500, "eatdead": 20_125, "eathealth": 22_750, "both": 22_750}
STAGES = (
    *(f"debt_{debt}{drug}" for debt in DEBTS for drug in ("", "_meth")),
    *(f"tired_{fatigue}{when}" for fatigue in TIRED for when in ("_before", "")),
    *(f"rest_{bed}_{time}" for bed in BEDS for time in ("start", "hour", "woke")),
    *(f"kcal_{name}" for name in LIMITS),
    "try_sleep",
    "asleep",
    "coughed",
)
GFX = True
BONUSES = {
    "strength": "str_bonus",
    "dexterity": "dex_bonus",
    "perception": "per_bonus",
    "intelligence": "int_bonus",
    "speed": "speed_bonus",
}
ASLEEP = "The survivor was asleep in BN and wakes up."


def effect(player, name):
    """The duration and level of a BN effect on the whole body."""
    rows = player["effects"].get(name)
    if not rows:
        return None
    (row,) = rows.values()
    return row["duration"], row["intensity"]


def lack_sleep(report):
    for row in report["tactics"].get("native_modifiers", []):
        if row["id"] == "lack_sleep":
            return row
    return None


def saved_player(folder):
    (avatar,) = folder.glob("*.sav")
    return unpack(avatar.read_bytes())["player"]


def debt_penalties(stage, needs):
    """Compare the derived penalties with what BN adds to the same survivor."""
    _, debt, *drug = stage.name.split("_")
    actual = needs.get("sleep_deprived")
    if int(debt) == 0:
        check(actual is None, f"{stage.name}: a penalty without debt: {actual}")
        return
    base = saved_player(stage.raw / "_".join(("debt_0", *drug)))
    expected = {key: stage.player[bn] - base[bn] for key, bn in BONUSES.items()}
    expected["level"] = effect(stage.player, "sleep_deprived")[1]
    check(actual == expected, f"{stage.name}: {actual}, BN {expected}")


def verify(stage):
    player, needs = stage.player, stage.report["needs"]
    warnings = stage.report["bn_import"]["warnings"]
    check(
        (needs["fatigue"], needs["sleep_deprivation"])
        == (player["fatigue"], player["sleep_deprivation"]),
        f"{stage.name} fatigue and debt: {needs}",
    )
    asleep = effect(player, "sleep") is not None
    check(
        asleep == any(ASLEEP in text for text in warnings),
        f"{stage.name} warnings: {warnings}",
    )
    if stage.name.startswith("debt_"):
        debt_penalties(stage, needs)
    elif stage.name.startswith("tired_"):
        row, expected = lack_sleep(stage.report), effect(player, "lack_sleep")
        if expected is None:
            check(row is None, f"{stage.name}: {row}")
        else:
            actual = {key: row[key] for key in BONUSES}
            bonuses = {key: player[bn] for key, bn in BONUSES.items()}
            check(
                row["remaining_moves"] == expected[0] * 100 and actual == bonuses,
                f"{stage.name}: {row}, BN {expected} {bonuses}",
            )
    elif stage.name.startswith("kcal_"):
        limit = LIMITS[stage.name.removeprefix("kcal_")]
        check(
            (needs["healthy_kcal"], needs["stored_kcal"])
            == (limit, player["stored_calories"])
            and player["stored_calories"] == limit,
            f"{stage.name} reserve: {needs}",
        )
    elif stage.name == "try_sleep":
        since = stage.source["turn"] - player["last_sleep_check"]
        check(
            0 <= since < 1800
            and needs["sleep"] == {"next_try": 1800 - since},
            f"{stage.name}: {needs.get('sleep')} after {since} s",
        )
    elif stage.name == "coughed":
        duration, _ = effect(player, "recently_coughed")
        check(
            needs["sleep"] == {"cough_until": duration},
            f"{stage.name}: {needs.get('sleep')}",
        )


def resume(run):
    """The first half hour of CRT gives lack_sleep from fatigue 383 alone."""
    for fatigue in (382, 383):
        report = run.play("waited", ["--load", f"tired_{fatigue}_before"], "~2")
        row = lack_sleep(report)
        check(
            (row is not None) == (fatigue >= 383),
            f"fatigue {fatigue} at the half hour: {row}",
        )
    run.say("Verified lack_sleep at the half hour")
