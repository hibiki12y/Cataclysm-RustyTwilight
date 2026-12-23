"""The survivor and a dog change places."""

from native_shared.common import check
from native_shared.pets import nearby_companions

STAGES = ("before", "blocked", "moved", "diagonal", "sparks")
GFX = True


def native_push(stage, report, source):
    """Read the positions and unpaid moves from the actual BN save."""
    x, y, z = source["player"]["abs_pos"]
    active = source["active_monsters"]
    expected = sorted(
        (
            m["pos_abs"][0] - x,
            m["pos_abs"][1] - y,
            m["typeid"],
            m["unique_name"],
            m["hp"],
            "docile" in m["effects"],
        )
        for m in active
    )
    check(
        len(active) == 6
        and all(m["pos_abs"][2] == z and m["friendly"] == -1 for m in active)
        and nearby_companions(report) == expected,
        f"{stage} pushed animals and bystanders",
    )
    balances = {m["unique_name"]: max(0, -m.get("moves", 0)) * 100 for m in active}
    check(
        balances
        == {m["name"]: m.get("move_debt_hundredths", 0) for m in report["monsters"]},
        f"{stage} native move balances",
    )


def continue_push(play, initial, folder):
    """Use the selected pet after a reload and compare the two movement clocks."""
    selected = play("selected", ["--load", "before"], "_4>_8>_2>_6")
    check(
        selected["elapsed_moves"] == 90
        and selected["mobility"]["can_push"]
        and nearby_companions(selected) == nearby_companions(initial["blocked"]),
        "the wall, occupied tile and pit must block all three attempts",
    )
    moved = play("forward", ["--load", "selected"], ">")
    dog = next(m for m in moved["monsters"] if m.get("name") == "Cedar")
    # The native stage is captured immediately after the command. CRT
    # has already returned 30 hundredths of a second at the dog's speed.
    check(
        moved["elapsed_moves"] == 120
        and nearby_companions(moved) == nearby_companions(initial["moved"])
        and dog["move_debt_hundredths"] == 10000 - 30 * dog["base_speed"],
        "a clear push charges one step and returns elapsed movement credit",
    )
    both = play("both", ["--load", "forward"], "_3>")
    check(
        both["elapsed_moves"] == 150
        and nearby_companions(both) == nearby_companions(initial["diagonal"])
        and both == play("direct", ["--load", "before"], "_4>_8>_2>_6>_3>")
        and (folder / "both").read_bytes() == (folder / "direct").read_bytes(),
        "the diagonal drone push changed after a reload",
    )
    # BN replaced the pit with ordinary floor carrying one electrical field.
    # The same dog must still refuse the step, even after removing the BN files.
    sparks = play("avoided", ["--load", "sparks"], "_2>")
    elm = next(m for m in sparks["monsters"] if m.get("name") == "Elm")
    check(
        sparks["elapsed_moves"] == 30
        and nearby_companions(sparks) == nearby_companions(initial["sparks"])
        and not elm.get("move_debt_hundredths"),
        "a forced step into sparks must cost the survivor but leave Elm in place",
    )


def verify(stage):
    native_push(stage.name, stage.report, stage.source)


def resume(run):
    continue_push(run.play, run.initial, run.folder)
