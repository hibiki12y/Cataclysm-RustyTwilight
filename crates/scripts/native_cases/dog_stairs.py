"""The lost dog follows on stairs."""

from native_shared.city import native_city
from native_shared.common import check
from native_shared.items import check_supplies
from native_shared.journeys import journey_keeper
from native_shared.pets import stair_dogs

STAGES = (
    "stairs",
    "up",
    "quiet",
    "waited",
    "far",
    "down",
    "sealed",
    "sealed_up",
    "occupied",
    "displaced",
)


def continue_stairs(play, initial, folder):
    """Climb, signal dogs on the other floor, walk away, then reload and descend."""
    tools = {"dog_whistle": 1}
    original = check_supplies(initial["stairs"], tools, carried=True)
    ((_, serial),) = original
    signal = f";{serial}a"

    def landing(stage, report, cost):
        expected = initial[stage]
        check(
            report["bn_import"]["current_position"]
            == expected["bn_import"]["current_position"]
            and report["elapsed_moves"] == cost
            and check_supplies(report, tools, carried=True) == original
            and journey_keeper(report)["quest"]["status"] == "active"
            and sorted(
                (m.get("name", ""), m["hp"], m["attitude"]) for m in stair_dogs(report)
            )
            == sorted(
                (m.get("name", ""), m["hp"], m["attitude"])
                for m in stair_dogs(expected)
            ),
            f"{stage} player, dogs and whistle after the stairs",
        )

    excursion = signal + "." * 4 + "l" * 5
    upstairs = play("climbed", ["--load", "stairs"], "]")
    landing("up", upstairs, 100)
    away = play("away", ["--load", "climbed"], excursion)
    landing("far", away, 1000)
    quiet = play("heard", ["--load", "away"], "h" * 5 + "[")
    landing("down", quiet, 1600)
    check(
        all(m.get("docile", False) for m in stair_dogs(quiet)),
        "dogs did not hear the whistle upstairs",
    )
    back = "h" * 5 + signal + "["
    returned = play("returned", ["--load", "away"], back)
    landing("down", returned, 1600)
    check(
        not any(m.get("docile", False) for m in stair_dogs(returned))
        and play("nonstop", ["--load", "stairs"], "]" + excursion + back) == returned
        and (folder / "returned").read_bytes() == (folder / "nonstop").read_bytes(),
        "second whistle and complete stair replay",
    )
    landing("sealed_up", play("walled", ["--load", "sealed"], "]"), 100)
    moved = play("moved", ["--load", "occupied"], "]")
    landing("displaced", moved, 100)
    (pet,) = stair_dogs(moved)
    (expected,) = stair_dogs(initial["displaced"])
    check(
        pet["position"] == expected["position"]
        and pet["name"] == "Cedar"
        and play("again", ["--load", "moved"], "") == moved,
        "dog moved to the only free square",
    )


def verify(stage):
    native_city(
        stage.case,
        stage.name,
        stage.report,
        stage.source,
        stage.people,
        stage.world,
        stage.slot,
    )


def resume(run):
    continue_stairs(run.play, run.initial, run.folder)
