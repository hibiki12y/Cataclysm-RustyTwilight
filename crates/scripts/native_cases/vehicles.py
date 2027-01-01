"""Vehicles, alone and with a passenger, that stand or move."""

from native_shared.common import check
from native_shared.items import equipment

STAGES = ("stopped", "moving", "tandem", "tandem-moving")


def vehicle(stage, report, player, people, cells):
    (bike,) = [car for cell in cells for car in cell.get("vehicles", [])]
    (live,) = report["vehicles"]
    board = report["bn_import"]["world"]["boarding"]
    seats = {
        part["passenger_id"]: i
        for i, part in enumerate(bike["parts"])
        if part.get("flags", 0) & 1
    }
    check(
        player["in_vehicle"] and player["controlling_vehicle"] and board["controlling"],
        "driver authority",
    )
    check(
        report["boarded_vehicle"] == live["id"] == board["vehicle"]
        and board["avatar"] == player["id"]
        and board["seat"] == seats.pop(player["id"]),
        "driver seat",
    )
    tandem = stage.startswith("tandem")
    check(
        live["prototype"]
        == bike["type"]
        == ("tandem" if tandem else "bicycle_electric"),
        "vehicle type",
    )
    check(live["engine_on"] == bike["engine_on"] and live["engine_on"], "engine")
    check(
        len(people) == len(seats) == int(tandem)
        and board["passengers"] == {str(n["id"]): seats[n["id"]] for n in people},
        "seat links",
    )
    check(report["passengers"] == [n["id"] for n in report["npcs"]], "live passengers")
    if tandem:
        (ally,) = people
        (follower,) = report["npcs"]
        check(
            ally["in_vehicle"]
            and not ally["controlling_vehicle"]
            and follower["name"] == ally["name"]
            and follower["template"] == f"bn_resident_{ally['id']}",
            "rear passenger",
        )
    # BN's vehicles::cmps_per_tile is 178.816. These samples stay below the CRT limit.
    speed = round(bike["velocity"] / 178.816)
    check(
        speed == live["speed"] == board["speed"] == (3 if "moving" in stage else 0),
        "starting velocity",
    )


def verify(stage):
    if stage.people:
        (resident,) = stage.people
        (actor,) = stage.report["npcs"]
        equipment(stage.slot, actor, resident)
    vehicle(stage.name, stage.report, stage.player, stage.people, stage.cells)


def resume(run):
    for stage, report in run.initial.items():
        # From rest, set a one-tile target and drive for one turn.
        keys = "5" if "moving" in stage else "w."
        moved = run.play("driven", ["--load", stage], keys)
        x, y, z = report["bn_import"]["current_position"]
        check(
            moved["bn_import"]["current_position"] == [x + 1, y, z]
            and moved["vehicles"][0]["speed"] == 1
            and moved["passengers"] == report["passengers"],
            f"{stage} first drive",
        )
        if stage.startswith("tandem"):
            px, py = moved["player"]
            check(
                moved["npcs"][0]["position"] == {"x": px - 1, "y": py},
                "rear saddle moved",
            )
