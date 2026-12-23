"""Monsters that BN angered or frightened, and monsters that regenerate."""

import json

from native_shared.common import check

HEALS = {"heal_shoggoth_00": 50, "heal_nemesis_00": 15, "heal_radiation_00": 5}
# What the monsters think of the survivor, from the anger and morale that BN saved.
ATTITUDES = {
    "goose_before": ["ignore", "ignore", "ignore"],
    "goose_hit": ["attack", "ignore", "ignore"],
    "beasts_hit": ["flee", "flee", "attack", "ignore"],
    "wolf_died": ["ignore"],
    "memory_hit": ["attack"],
    "sound_heard": ["flee"],
    "fire_seen": ["ignore"],
}
# A darkman with 400 HP under five skies: what becomes of it in CRT.
DARK = ("dark_midnight_00", "dark_dawn_00")
LIGHT = ("dark_morning_00", "dark_noon_roofed_00")
SUN = "dark_noon_00"
# Saves in the middle of a burn, of corrosion and after an absence.
LATER = (
    "heal_burn10_01",
    "heal_acid_01",
    "heal_molerat_burn_01",
    "heal_molerat_acid_01",
    "away100",
    "away200",
    "away400",
)
STAGES = (*ATTITUDES, *HEALS, *DARK, *LIGHT, SUN, *LATER)
GFX = True
# CRT rolls its own weather. With this seed the noon is sunny, as in BN.
SEEDS = {SUN: "3"}


def monsters(report):
    return [(m["id"], m["hp"]) for m in report["monsters"]]


def verify(stage):
    """Compare the health and mood of each monster and what it does about the survivor."""
    source = stage.source["active_monsters"]
    actors = [(m["typeid"], m["hp"]) for m in source]
    check(
        monsters(stage.report) == actors,
        f"{stage.name} monsters {monsters(stage.report)}, BN {actors}",
    )
    saved = json.loads(stage.slot.read_bytes())["game"]["compatibility"]
    moods = [
        (row["mood"]["anger"], row["mood"]["morale"])
        for row in saved["imported"]["nearby"]["actors"]["states"]
    ]
    wanted = [(m["anger"], m["morale"]) for m in source]
    check(moods == wanted, f"{stage.name} anger and morale {moods}, BN {wanted}")
    if stage.name in ATTITUDES:
        attitudes = [m["attitude"] for m in stage.report["monsters"]]
        check(
            attitudes == ATTITUDES[stage.name],
            f"{stage.name} attitudes {attitudes}",
        )


def resume(run):
    """Each second of a wait in CRT heals or hurts by what BN measured."""

    def wait(stage, keys):
        ((_, hp),) = monsters(run.initial[stage])
        after = run.play("healed", ["--load", stage], keys)
        seconds = after["elapsed_moves"] // 100
        check(seconds > 0, f"{stage} did not wait")
        return hp, seconds, [m["hp"] for m in after["monsters"]]

    for stage, amount in HEALS.items():
        hp, seconds, after = wait(stage, ".")
        check(after == [hp + amount * seconds], f"{stage} healed from {hp} to {after}")
    # BN heals 50 on half of the dark seconds, by its own random numbers.
    for stage in DARK:
        hp, seconds, after = wait(stage, "..")
        (healed,) = after
        check(
            hp < healed <= hp + 50 * seconds and (healed - hp) % 50 == 0,
            f"{stage} healed from {hp} to {healed}",
        )
    for stage in LIGHT:
        hp, _, after = wait(stage, "..")
        check(after == [hp], f"{stage} changed from {hp} to {after}")
    # The sun takes 100 each second, so the darkman is gone after the fourth.
    hp, seconds, after = wait(SUN, ".")
    left = hp - 100 * seconds
    check(after == ([left] if left > 0 else []), f"{SUN} changed from {hp} to {after}")
    run.say("Verified healing, darkness and sunlight")
