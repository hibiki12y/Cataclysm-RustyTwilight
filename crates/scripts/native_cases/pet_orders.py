"""Names, orders and the quiet of a dog."""

from native_shared.common import check
from native_shared.pets import nearby_companions

STAGES = (
    "before",
    "named",
    "friendly",
    "quiet",
    "later",
    "alert",
    "wide",
    "limit",
)
GFX = True


def native_orders(stage, report, source):
    x, y, z = source["player"]["abs_pos"]
    native = source["active_monsters"]
    check(
        len(native) == 4
        and all(m["friendly"] == -1 and m["pos_abs"][2] == z for m in native),
        f"{stage} four friendly creatures",
    )
    expected = sorted(
        (
            m["pos_abs"][0] - x,
            m["pos_abs"][1] - y,
            m["typeid"],
            m["unique_name"],
            m["hp"],
            "docile" in m["effects"],
        )
        for m in native
    )
    check(
        nearby_companions(report) == expected,
        f"{stage} saved names and individual drone orders",
    )


def continue_orders(play, initial, folder):
    """Keep names and the selected drone's order across checkpoint boundaries."""
    last = "before"
    keys = ""
    for stage, step in (
        ("named", "_6n달빛."),
        ("friendly", "_8nWillow."),
        ("quiet", "_4o"),
        ("alert", "_4o"),
        ("wide", "_6n가나다라마바사아자차."),
        ("limit", "_6n01234567890123456789."),
    ):
        slot = "played-" + stage
        after = play(slot, ["--load", last], step)
        check(
            after["elapsed_moves"] == 0
            and nearby_companions(after) == nearby_companions(initial[stage]),
            f"{stage} split names and orders",
        )
        last = slot
        keys += step
    check(
        play("nonstop", ["--load", "before"], keys) == after
        and (folder / last).read_bytes() == (folder / "nonstop").read_bytes(),
        "renames and drone orders changed on resume",
    )
    alert = play("rejoined", ["--load", "later"], "_4o")
    check(
        nearby_companions(alert) == nearby_companions(initial["alert"])
        and alert["elapsed_moves"] == 0,
        "resume original drone order",
    )


def verify(stage):
    native_orders(stage.name, stage.report, stage.source)


def resume(run):
    continue_orders(run.play, run.initial, run.folder)
