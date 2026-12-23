"""One cloud of every kind, and how each one spreads."""

from pathlib import Path

from native_shared.blasts import bn_fields, saved_fields
from native_shared.common import check

# These kinds keep the minute tick and the random stream of older campaigns.
CLASSIC_FIELDS = {
    "fd_fire",
    "fd_smoke",
    "fd_toxic_gas",
    "fd_nuke_gas",
    "fd_web",
    "fd_fungal_haze",
    "fd_acid",
    "fd_electricity",
    "fd_fog",
    "fd_cold_air2",
    "fd_water",
    "fd_fungicidal_gas",
    "fd_bile",
    "fd_milk",
}
STAGES = (
    "every",
    *(
        f"cells_{level}_{time}"
        for level in (1, 2, 3)
        for time in ("start", "minute", "ten")
    ),
    "plume_start",
    "plume_minute",
    "plume_ten",
    "sources_start",
    "sources_burst",
    "sources_minute",
)
GFX = True
# The usual seed starts in a storm, and rain washes open fields away.
SEED = "42"


def native_field_kinds(stage, report, source, cells, slot):
    """Compare the tile, intensity and age of every field in the imported area."""
    expected = bn_fields(cells, source["player"]["abs_pos"][2])
    actual = saved_fields(slot, report)
    wrong = sorted(expected.items() ^ actual.items())
    kinds = {kind for _, _, kind in expected}
    check(
        expected
        and not wrong
        and (stage != "every" or len(kinds) == len(expected) == 85)
        and not report["weather"]["precipitation"]
        and not report["monsters"],
        f"{stage} changed a BN field during import: {wrong[:8]}",
    )


def continue_field_kinds(play, initial, folder, say):
    """Let the fields of BN age in CRT and meet each later BN save on its turn."""

    def later(slot, start, keys, moves):
        report = play(slot, ["--load", start], keys)
        check(report["elapsed_moves"] == moves, f"{start} waited for the wrong time")
        return saved_fields(folder / slot, report)

    def native(stage):
        return saved_fields(folder / stage, initial[stage])

    def levels(fields):
        return {at: n for at, (n, _) in fields.items() if at[2] not in CLASSIC_FIELDS}

    # In a closed cell only the half-life and the outdoor age count.
    for level in (1, 2, 3):
        stage = f"cells_{level}"
        for start, keys, moves, end in (
            (f"{stage}_start", "~1", 6_000, "minute"),
            (f"{stage}_minute_crt", "~1" * 9, 60_000, "ten"),
        ):
            actual = levels(later(f"{stage}_{end}_crt", start, keys, moves))
            expected = levels(native(f"{stage}_{end}"))
            wrong = sorted(actual.items() ^ expected.items())
            check(expected and not wrong, f"{stage} after {end}: {wrong[:8]}")
    # A gas in an open pen moves by chance. BN and CRT may lose a level of it
    # on different turns, but none of it may leave the pen or grow.
    pens = {kind: (x, y) for x, y, kind in native("plume_start")}
    for start, keys, moves, end in (
        ("plume_start", "~1", 6_000, "minute"),
        ("plume_minute_crt", "~1" * 9, 60_000, "ten"),
    ):
        actual, expected = (
            levels(fields)
            for fields in (
                later(f"plume_{end}_crt", start, keys, moves),
                native(f"plume_{end}"),
            )
        )
        for kind, (x, y) in pens.items():
            if kind in CLASSIC_FIELDS:
                continue
            mine, theirs = (
                sum(n for (*_, name), n in cloud.items() if name == kind)
                for cloud in (actual, expected)
            )
            check(
                abs(mine - theirs) <= 1
                and all(
                    max(abs(px - x), abs(py - y)) <= 1
                    for px, py, name in actual
                    if name == kind
                ),
                f"{kind} plume after {end} at ({x}, {y}): {mine}, BN {theirs}",
            )
    # A vent waits for one turn and then fills 25 tiles. The bolts of a shock
    # vent are random, and CRT moves a swarm of bees instead of copying it. The
    # new gas can be a second older in BN, which visits the tiles in its order.
    check(
        later("vents", "sources_start", ".", 100).keys()
        == native("sources_start").keys(),
        "a vent opened on its first turn",
    )
    actual, expected = (
        {
            at: n
            for at, (n, _) in cloud.items()
            if at[2] not in ("fd_electricity", "fd_bees")
        }
        for cloud in (later("vents", "vents", ".", 200), native("sources_burst"))
    )
    wrong = sorted(actual.items() ^ expected.items())
    check(len(expected) == 79 and not wrong, f"the vents differ: {wrong[:8]}")
    say("Verified the age and spread of imported fields for ten minutes")


def more_maps(names):
    """The clouds drift from the south over the rest of the area that CRT imports."""
    around = []
    for name in names:
        x, y, _ = map(int, Path(name).stem.split("."))
        if (x, y) != (100, 100) and max(abs(x - 100), abs(y - 100)) <= 2:
            around.append(name)
    return around


def verify(stage):
    native_field_kinds(stage.name, stage.report, stage.source, stage.cells, stage.slot)


def resume(run):
    continue_field_kinds(run.play, run.initial, run.folder, run.say)
