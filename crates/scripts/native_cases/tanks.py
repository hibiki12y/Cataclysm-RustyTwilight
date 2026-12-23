"""Water tanks of a vehicle that are mixed and emptied."""

from native_shared.common import check

STAGES = ("start", "mixed", "siphon_1", "siphon_2")


def water_state(report):
    (vehicle,) = report["vehicles"]
    (tank,) = (p for p in vehicle["parts"] if p["part"] == "tank_small")
    check(tank["fuel"] == "water", "unexpected tank fuel")
    bottles = [
        i["contents"] for i in report["item_instances"] if i["id"] == "jug_plastic"
    ]
    check(len(bottles) == 2, "lost a jug")
    return (tank["charges"], tank["liquid"]["poison"]), sorted(
        (i["charges"], i["poison"]) for i in bottles if i and i["id"] == "water"
    )


def native_tank(stage, report, player, cells):
    """Inspect the physical water charges in both SQLite and the character file."""
    (water,) = (
        i
        for cell in cells
        for v in cell.get("vehicles", [])
        if v["name"] == "Tank Water"
        for part in v["parts"]
        if part["id"] == "tank_small"
        for i in part["base"]["contents"]["items"]
    )
    jugs = [i for i in player["inv"] if i["typeid"] == "jug_plastic"]
    amounts = sorted(
        (i["charges"], i["poison"])
        for j in jugs
        for i in j.get("contents", {}).get("items", [])
        if i["typeid"] == "water"
    )
    check(
        len(jugs) == 2
        and water["typeid"] == "water"
        and water_state(report) == ((water["charges"], water["poison"]), amounts),
        f"{stage} contaminated water",
    )


def continue_tank(play, initial):
    filled = play("filled", ["--load", "start"], "$-2*8.")
    check(water_state(filled) == water_state(initial["mixed"]), "native tank top-up")
    drained = play("drained", ["--load", "filled"], "$-2*3.")
    check(
        water_state(drained) == water_state(initial["siphon_2"]),
        "native siphon volume and poison",
    )
    check(play("again", ["--load", "drained"], "") == drained, "tank reload")


def verify(stage):
    native_tank(stage.name, stage.report, stage.player, stage.cells)


def resume(run):
    continue_tank(run.play, run.initial)
