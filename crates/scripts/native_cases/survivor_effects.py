"""Effects without behaviour: what CRT keeps, what ends and what stays."""

from native_shared.common import check

STAGES = ("dormant_applied", "dormant_10", "dormant_100")
# BN writes a body part as its number.
PARTS = (
    "torso head eyes mouth arm_l arm_r hand_l hand_r leg_l leg_r foot_l foot_r num_bp"
).split()
# BN saves no flag for the effects whose type is permanent.
PERMANENT = ("beartrap", "dermatik")
# The mood of Prozac is in the mood ledger. BN makes sleep_deprived again each
# turn from the lack of sleep, which this capture never does.
# BN adds visuals while the hallucinations last. CRT has a rule for that
# effect, so it is one of the timed effects and not in this list.
# A dressing goes with the wounds, and the haze of exhaustion runs in play.
# So does the attention of the nether.
PLAYING = (
    "took_prozac",
    "took_flumed",
    "sleep_deprived",
    "visuals",
    "disinfected",
    "hallu",
    "grabbed",
    "attention",
)


def kept(report):
    return sorted(
        (e["id"], e["part"], e["intensity"], e["seconds"])
        for e in report.get("dormant_effects", [])
    )


def verify(stage):
    expected = sorted(
        (
            effect,
            PARTS[int(part)],
            row["intensity"],
            None if effect in PERMANENT else row["duration"],
        )
        for effect, parts in stage.player["effects"].items()
        if effect not in PLAYING
        for part, row in parts.items()
    )
    actual = kept(stage.report)
    check(actual == expected, f"{stage.name} effects: {actual}, BN {expected}")


def resume(run):
    """Wait in CRT for the time between two BN saves and get the later list."""
    # `grabbed` level 2 reduces speed to 80, so each wait takes 125 moves
    # until its lingering turn ends (31s = 25 waits = 3125 moves after
    # dormant_10, then 59 waits at speed 100 = 9025 moves).
    for start, end, waits, moves in (
        ("dormant_applied", "dormant_10", 8, 1000),
        ("dormant_10", "dormant_100", 84, 9025),
    ):
        report = run.play("waited", ["--load", start], "." * waits)
        actual, expected = kept(report), kept(run.initial[end])
        check(
            report["elapsed_moves"] == moves and actual == expected,
            f"{start} after {waits} waits: moves={report['elapsed_moves']} {actual}, BN {expected}",
        )
    run.say("Verified the end of effects without behaviour between the BN saves")
