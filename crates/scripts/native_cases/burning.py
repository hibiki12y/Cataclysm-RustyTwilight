"""A burning monster until the fire goes out or it explodes."""

from native_shared.blasts import native_burst, resume_bursts
from native_shared.common import check

STAGES = (
    "burn_4",
    "burn_3",
    "burn_2",
    "burn_1",
    "burn_0",
    "burn_out",
    "smother_4",
    "smother_out",
    "ember_alive",
    "ember",
)
GFX = True


def continue_burning(play, initial, folder, say):
    """Burn on from the first BN save and meet each later one on its own turn."""

    def target(report):
        (monster,) = report["monsters"]
        return monster["id"], monster["position"], monster.get("burning_moves")

    for fire, stages in (
        ("burn_4", ("burn_3", "burn_2", "burn_1", "burn_0", "burn_out")),
        ("smother_4", ("smother_out",)),
    ):
        start, before = fire, initial[fire]["monsters"][0]["hp"]
        for stage in stages:
            result = play("tick_" + stage, ["--load", start], ".")
            loss = before - result["monsters"][0]["hp"]
            check(
                target(result) == target(initial[stage])
                and loss in (range(5, 11) if fire == "burn_4" else range(1)),
                f"{stage} is {target(result)} after losing {loss}",
            )
            start, before = "tick_" + stage, result["monsters"][0]["hp"]
        result = play("cold", ["--load", start], ".")
        check(result["monsters"][0]["hp"] == before, f"{fire} burned one turn too long")
        check(
            play("nonstop", ["--load", fire], "." * (len(stages) + 1)) == result
            and (folder / "nonstop").read_bytes() == (folder / "cold").read_bytes(),
            f"{fire} depends on where it was saved",
        )
    # The last tick kills the gasoline zombie, which is still alight then.
    result = play("consumed", ["--load", "ember_alive"], ".")
    check(
        not result["monsters"]
        and result["kills"] == 0
        and [f["outcome"] for f in result["flame_deaths"]] == ["exploded"],
        "the last tick must explode the fuel and credit nobody",
    )
    say("Verified six ticks of a 4-turn fire and one of a stopped fire")


def verify(stage):
    native_burst(stage.name, stage.report, stage.source, stage.cells, stage.slot)


def resume(run):
    resume_bursts(run, ["ember"])
    continue_burning(run.play, run.initial, run.folder, run.say)
