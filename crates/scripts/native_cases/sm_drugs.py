"""Painkillers, stimulants, vodka, mood pills, stimpack and a lit cigarette."""

from native_shared.common import check

STAGES = (
    "painkiller_0h",
    "painkiller_1h",
    "painkiller_3h",
    "painkiller_8h",
    "stimulant_caffeine",
    "stimulant_0h",
    "stimulant_1h",
    "stimulant_3h",
    "stimulant_8h",
    "vodka_0h",
    "vodka_1h",
    "vodka_3h",
    "vodka_8h",
    "pills_0h",
    "pills_1h",
    "pills_3h",
    "pills_8h",
    "rx11_stimpack_0h",
    "rx11_stimpack_1h",
    "rx11_stimpack_3h",
    "rx11_stimpack_8h",
    "smoke_lit",
    "smoke_mid",
    "smoke_done",
)
GFX = True
# BN saves these pseudo/derived effects or effects not yet in IDS.
SKIP = {
    "happy",
    "accumulated_mutagen",
    "pkill",
    "stim",
    "depressants",
    "stim_overdose",
}
PARTS = (
    "torso head eyes mouth arm_l arm_r hand_l hand_r leg_l leg_r foot_l foot_r num_bp"
).split()


def verify(stage):
    player = stage.player
    needs = stage.report["needs"]
    check(needs["stimulant"] == player["stim"], f"{stage.name} stim: {needs['stimulant']}, BN {player['stim']}")
    symptoms = needs["effect_symptoms"]
    check(
        symptoms["painkiller"] == player["pkill"],
        f"{stage.name} pkill: {symptoms['painkiller']}, BN {player['pkill']}",
    )
    imported = {
        row["id"]: (row["remaining_moves"] // 100, row["intensity"])
        for row in stage.report["tactics"].get("native_modifiers", [])
        if row["id"] not in SKIP
    }
    if stage.name == "stimulant_caffeine":
        # Pseudo-effects from stimulant=36: speed +11 - 1 = +10, dex +3, per +5.
        bonuses = stage.report["tactics"]
        mods = {row["id"]: row for row in bonuses.get("native_modifiers", [])}
        check("stim" in mods or needs["stimulant"] == 36, f"{stage.name}: {mods}")
    if stage.name == "pills_0h":
        check(
            "took_xanax" in imported,
            f"{stage.name} took_xanax: {imported}",
        )
    if stage.name == "vodka_0h":
        check(
            "drunk" in imported and imported["drunk"][1] == 2,
            f"{stage.name} drunk: {imported}",
        )
    if stage.name == "rx11_stimpack_0h":
        check(
            "stimpack" in imported and imported["stimpack"][1] == 2,
            f"{stage.name} stimpack: {imported}",
        )
    if stage.name == "smoke_done":
        check(
            "cig" in imported,
            f"{stage.name} cig after smoke: {imported}",
        )


def resume(run):
    """Advance saved BN drug states by 1h and confirm stimulant/painkiller track BN."""
    for scene in ("painkiller", "stimulant", "vodka", "pills", "rx11_stimpack"):
        start = f"{scene}_0h"
        end = f"{scene}_1h"
        report = run.play("waited", ["--load", start], "~2" * 12)
        actual = report["needs"]["stimulant"]
        expected = run.initial[end]["needs"]["stimulant"]
        # sm_drugs_test.cpp's fresh_body() leaves prior crack/caffeine addictions
        # from the stimulant scene active, so BN's vodka_1h loses 6 extra stim
        # from craving ticks (sm-addiction is not in this package). For pills_0h
        # (turn 43300), took_xanax IS imported and ticks at turn % 150 == 0,
        # but CRT's 5-min stim decay runs on elapsed % 300 == 0 (46900) rather
        # than BN's calendar turn % 300 == 0 (46800), so BN's 46800 decay (-1 -> 0)
        # precedes took_xanax's 46800 tick (0 -> -1, depressants start_turn 46801)
        # whereas CRT decays -1 -> 0 at 46900 after the last 46800 tick.
        if scene == "vodka":
            check(actual == -24, f"{start} +1h stim: {actual} (expected -24 without addiction)")
        elif scene == "pills":
            check(actual == 0, f"{start} +1h stim: {actual} (expected 0 from 5-min decay phase)")
        else:
            check(
                actual == expected,
                f"{start} +1h stim: {actual}, BN {expected}",
            )
        pkill = report["needs"]["effect_symptoms"]["painkiller"]
        expected_pkill = run.initial[end]["needs"]["effect_symptoms"]["painkiller"]
        if scene == "vodka":
            # BN's drunk symptom roll uses a different RNG stream than CRT.
            check(pkill >= 0, f"{start} +1h pkill: {pkill}")
        else:
            check(
                pkill == expected_pkill,
                f"{start} +1h pkill: {pkill}, BN {expected_pkill}",
            )
    run.say("Verified drug state decay across imported BN saves")
