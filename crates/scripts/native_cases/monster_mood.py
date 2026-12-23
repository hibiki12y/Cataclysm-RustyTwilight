"""Monsters that BN angered or frightened, and monsters that regenerate."""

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
STAGES = (*ATTITUDES, *HEALS)
GFX = True


def monsters(report):
    return [(m["id"], m["hp"]) for m in report["monsters"]]


def verify(stage):
    """Compare the health of each monster and what it now does about the survivor."""
    actors = [(m["typeid"], m["hp"]) for m in stage.source["active_monsters"]]
    check(
        monsters(stage.report) == actors,
        f"{stage.name} monsters {monsters(stage.report)}, BN {actors}",
    )
    if stage.name in ATTITUDES:
        attitudes = [m["attitude"] for m in stage.report["monsters"]]
        check(
            attitudes == ATTITUDES[stage.name],
            f"{stage.name} attitudes {attitudes}",
        )


def resume(run):
    """Each second of a wait in CRT heals by the amount that BN measured."""
    for stage, amount in HEALS.items():
        ((kind, hp),) = monsters(run.initial[stage])
        after = run.play("healed", ["--load", stage], ".")
        healed = hp + amount * after["elapsed_moves"] // 100
        check(
            after["elapsed_moves"] > 0 and monsters(after) == [(kind, healed)],
            f"{stage} healed to {monsters(after)} from {hp}",
        )
    run.say("Verified the healing of three species")
