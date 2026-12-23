"""Milking and shearing."""

from native_shared.common import check
from native_shared.items import single_item
from native_shared.pets import pet_duration

STAGES = (
    "ready",
    "milking",
    "milk_later",
    "milked",
    "drank",
    "poured",
    "poured_some",
    "basin_ready",
    "basin_milk",
    "cancelled_milk",
    "refill_limit",
    "refilled",
    "shearing",
    "shear_later",
    "shorn",
    "manual",
    "kept",
)
GFX = True


def dairy_state(report):
    (sheep,) = report["monsters"]
    milk = single_item(report, "bottle_plastic")["contents"]
    return (
        sheep["livestock"]["charges"],
        None if not milk else (milk["id"], milk["charges"]),
        sheep["leash"]["tied"],
    )


def wool_state(report):
    (sheep,) = report["monsters"]
    wool = [i for i in report["item_instances"] if i["id"] == "wool_staple"]
    check(all(i["position"] == report["player"] for i in wool), "misplaced wool")
    return (
        sum(i["count"] for i in wool),
        single_item(report, "elec_shears")["tool_charges"],
        sheep["livestock"]["sheared_seconds"],
        sheep["leash"]["tied"],
    )


def loose_milk(report):
    x, y = report["player"]
    portions = [i for i in report["item_instances"] if i["id"] == "milk_raw"]
    check(
        all(i["position"] == [x, y + 1] and "contents" not in i for i in portions),
        "milk moved away from the chosen ground square or acquired a bottle",
    )
    return sum(i.get("pack_charges", i["count"]) for i in portions)


def native_husbandry(stage, report, source):
    (sheep,) = source["active_monsters"]
    work = source["player"]["activity"]
    job = report["movement"].get("animal_work")
    active = work["type"] in ("ACT_MILK", "ACT_SHEAR")
    check(active == bool(job), f"{stage} animal activity lost or invented")
    if job:
        tool = single_item(report, "elec_shears")
        shearing = work["type"] == "ACT_SHEAR"
        check(
            job["product"] == ("wool" if shearing else "milk")
            and job["total_moves"] == work["moves_total"]
            and job["remaining_moves"] == work["moves_left"]
            and job["temporary_tie"] == ("temp_tie" in work["str_values"])
            and job["tool"] == (tool["instance"] if shearing else None)
            and job["vessel"] is None,
            f"{stage} native progress, tool, vessel or tie",
        )
    tied = stage in {"manual", "kept"} or active
    poured = stage in {"milked", "refill_limit", "refilled"}
    check(
        loose_milk(report) == (5 if stage == "basin_milk" else 0),
        f"{stage} milk spilled or duplicated",
    )
    shorn = stage in {"shorn", "kept"}
    check(
        dairy_state(report)
        == (
            sheep["ammo"]["milk_raw"],
            ("milk_raw", 2) if poured else None,
            tied,
        )
        and wool_state(report)
        == (
            22 if shorn else 0,
            50 if shorn else 75,
            pet_duration(sheep, "sheared"),
            tied,
        ),
        f"{stage} original milk, wool, shears, tether or regrowth",
    )


def continue_husbandry(play, initial, folder):
    for begin, reference, keys in (
        ("ready", "milked", "_6,."),
        ("milking", "milked", "_."),
        ("milk_later", "milked", "_."),
        ("milking", "drank", "_e"),
        ("ready", "drank", "_6,e"),
        ("ready", "poured", "_6,g2."),
        ("milk_later", "poured_some", "_g2]]."),
        ("basin_ready", "basin_milk", "_g2."),
        ("milking", "cancelled_milk", "_n"),
        ("ready", "shorn", "_6x."),
        ("shearing", "shorn", "_."),
        ("shear_later", "shorn", "_."),
        ("manual", "kept", "_."),
    ):
        done = play("finish", ["--load", begin], keys)
        expected = initial[reference]
        if reference in {"poured", "poured_some", "basin_milk"}:
            intensity = {"poured": 2, "poured_some": 1, "basin_milk": 0}[reference]
            for origin in (reference, "finish"):
                floor = play("floor", ["--load", origin], "s")
                x, y = expected["player"]
                check(
                    floor["player"] == [x, y + 1]
                    and floor["fields"].get("fd_milk", 0) == intensity,
                    f"{origin} did not preserve the milk field at its destination",
                )
        check(
            dairy_state(done) == dairy_state(expected)
            and loose_milk(done) == loose_milk(expected)
            and wool_state(done) == wool_state(expected)
            and "animal_work" not in done["movement"],
            f"{begin} did not finish like {reference}",
        )
        check(
            play("restored", ["--load", "finish"], "") == done,
            f"{begin} payout changed on reload",
        )
    for begin in ("milking", "shearing", "manual"):
        partial = play("work", ["--load", begin], "_x")
        task = partial["movement"]["animal_work"]
        check(
            0 < task["remaining_moves"] < task["total_moves"],
            f"{begin} failed to advance",
        )
        stopped = play("stop", ["--load", "work"], "_n")
        check(
            "animal_work" not in stopped["movement"]
            and wool_state(stopped) == (0, 75, 0, begin == "manual")
            and dairy_state(stopped) == (5, None, begin == "manual"),
            f"{begin} cancellation paid out or changed the manual rope",
        )
        resumed = play("resume", ["--load", "work"], "_.")
        check(
            resumed == play("direct", ["--load", begin], "_x_.")
            and (folder / "resume").read_bytes() == (folder / "direct").read_bytes(),
            f"{begin} split work changed after saving",
        )
    after = play("tomorrow", ["--load", "refill_limit"], ".")
    check(dairy_state(after) == dairy_state(initial["refilled"]), "strict daily refill")


def verify(stage):
    native_husbandry(stage.name, stage.report, stage.source)


def resume(run):
    continue_husbandry(run.play, run.initial, run.folder)
