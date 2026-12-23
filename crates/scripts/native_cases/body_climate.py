"""Body climate: the temperature, wetness and frostbite of each body part."""

from native_shared.common import check

STAGES = ("plain", "set", "half_minute", "ten_minutes")
GFX = True
# The parts of CRT and the drench capacity of BN. CRT has no eyes, whose
# temperature BN never changes.
CAPACITY = {
    "torso": 40,
    "head": 7,
    "arm_l": 10,
    "arm_r": 10,
    "leg_l": 11,
    "leg_r": 11,
    "mouth": 1,
    "hand_l": 3,
    "hand_r": 3,
    "foot_l": 3,
    "foot_r": 3,
}
EXTREMITIES = ("mouth", "hand_l", "hand_r", "foot_l", "foot_r")


def expected(player):
    """BN's values in the units of CRT: 5000 of BN is 37 °C, 500 more is 1 °C."""
    rows = {}
    for part, capacity in CAPACITY.items():
        body = player["body"][part]
        units = body["temp_cur"]
        # A value past a threshold of BN must stay past it, away from 37 °C.
        centi = 2700 + (-(-units // 5) if units > 5000 else units // 5)
        frost = body["frostbite_timer"] if part in EXTREMITIES else 0
        rows[part] = (
            min(max(centi, 1500), 5500),
            100 * min(max(body["wetness"], 0), capacity) // capacity,
            min(max(frost, 0), 4200),
        )
    return rows


def parts(report):
    return {
        row["part"]: (row["centi_c"], row["wetness"], row["frostbite_timer"])
        for row in report["exposure"]["parts"]
    }


def verify(stage):
    actual, wanted = parts(stage.report), expected(stage.player)
    check(actual == wanted, f"{stage.name} body parts: {actual}, BN {wanted}")
    return wanted


def resume(run):
    """Save before the first minute and load again. Nothing changes until then."""
    for stage in STAGES:
        report = run.play(f"{stage}-waited", ["--load", stage], ".")
        check(0 < report["elapsed_moves"] < 6000, f"{stage} waited too long")
        again = run.play(f"{stage}-again", ["--load", f"{stage}-waited"], "")
        for after in (report, again):
            # A fire or rain could wet or dry a part within this turn.
            cold = {part: (row[0], row[2]) for part, row in parts(after).items()}
            wanted = {
                part: (row[0], row[2]) for part, row in run.expected[stage].items()
            }
            check(cold == wanted, f"{stage} after one wait: {cold}, BN {wanted}")
        check(again == report, f"{stage}: the save after one wait changed")
    run.say("Verified the body parts before the first minute")
