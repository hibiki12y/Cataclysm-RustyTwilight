"""The morale list of BN: how entries fade, stack and add up to one level."""

import json

from native_shared.common import check

# The level that BN showed at each save. sm_morale_ledger_test.cpp checks it.
LEVELS = {
    "fade_none": 0,
    "fade_0": -91,
    "fade_50": -99,
    "fade_70": -99,
    "fade_100": -106,
    "fade_240": -107,
    "fade_600": -107,
    "fade_1080": -92,
    "fade_1920": -29,
    "fade_2879": 0,
    "fade_2880": 0,
    "stack_first": 7,
    "stack_before": 5,
    "stack_after": 21,
    "stack_100": 18,
    "stack_150": -13,
    "stack_270": -9,
    "optimist_start": -8,
    "optimist_later": -4,
    "grouch_start": -28,
    "grouch_later": -22,
    "both_start": -16,
    "both_later": -12,
    "drunk_start": 25,
    "drunk_later": 25,
    "prozac_before": -70,
    "prozac_bad_mood": -17,
    "prozac_good_mood": 30,
    "prozac_reaction": 7,
    "types_start": 84,
    "types_240": 69,
    "types_360": 33,
}
STAGES = tuple(LEVELS)
GFX = True
# From one save to the next only time passes. The times are in minutes. The waits
# stop at the night of the second day. drunk_later is not here: its save holds the
# drink of drunk_start, because the BN test updates morale but not the effects.
WAITS = (
    ("fade_0", "fade_50", 50),
    ("fade_50", "fade_70", 20),
    ("fade_70", "fade_100", 30),
    ("fade_100", "fade_240", 140),
    ("fade_240", "fade_600", 360),
    ("fade_600", "fade_1080", 480),
    ("fade_2879", "fade_2880", 1),
    ("stack_first", "stack_before", 90),
    ("stack_after", "stack_100", 100),
    ("stack_100", "stack_150", 50),
    ("stack_150", "stack_270", 120),
    ("optimist_start", "optimist_later", 240),
    ("grouch_start", "grouch_later", 240),
    ("both_start", "both_later", 240),
    ("types_start", "types_240", 240),
    ("types_240", "types_360", 120),
)


def ledger(slot):
    """The entries of a checkpoint in their order, and the effects that change them."""
    training = json.loads(slot.read_bytes())["game"]["state"]["world"]["training"]
    kept = training.get("ledger", {})
    entries = [
        (
            row["kind"],
            row.get("subject"),
            *(row[key] for key in ("bonus", "duration", "decay_start", "age")),
        )
        for row in kept.get("entries", [])
    ]
    drugs = [
        (row["effect"], row["seconds"], row["intensity"])
        for row in kept.get("drugs", [])
    ]
    return entries, sorted(drugs)


def bn_ledger(player):
    """The same lists in a BN save. The entry of a drink belongs to its effect."""
    entries = []
    for row in player["morale"]:
        about = row["subtype"]
        if about["subtype_type"] == "by_effect":
            check(
                about["eff_type"] in player["effects"],
                f"{row['type']} without its effect",
            )
            continue
        subject = {
            "by_item": lambda: {"item": about["item_type"]},
            "single": lambda: None,
        }
        entries.append(
            (
                row["type"],
                subject[about["subtype_type"]](),
                *(row[key] for key in ("bonus", "duration", "decay_start", "age")),
            )
        )
    drugs = [
        (effect, row["duration"], row["intensity"])
        for effect, parts in player["effects"].items()
        for row in parts.values()
    ]
    return entries, sorted(drugs)


def verify(stage):
    actual, expected = ledger(stage.slot), bn_ledger(stage.player)
    check(actual == expected, f"{stage.name} morale list: {actual}, BN {expected}")
    level = stage.report["training"]["morale"]
    check(
        level == LEVELS[stage.name],
        f"{stage.name} morale {level}, BN {LEVELS[stage.name]}",
    )


def waiting(minutes):
    """The keys of the clock menu: an hour, five minutes or one minute."""
    keys = ""
    for key, length in (("~3", 60), ("~2", 5), ("~1", 1)):
        keys += key * (minutes // length)
        minutes %= length
    return keys


def resume(run):
    """Wait in CRT for the time between two BN saves and get the later list."""
    for start, end, minutes in WAITS:
        report = run.play("waited", ["--load", start], waiting(minutes))
        actual, expected = ledger(run.folder / "waited"), ledger(run.folder / end)
        level = report["training"]["morale"]
        check(
            report["elapsed_moves"] == minutes * 6_000
            and actual == expected
            and level == LEVELS[end],
            f"{start} after {minutes} minutes: {level} {actual}, "
            f"BN {LEVELS[end]} {expected}",
        )
    run.say(f"Verified {len(WAITS)} waits between two morale lists of BN")
