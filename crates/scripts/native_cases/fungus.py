"""Fungicide and its end."""

from native_shared.common import check

STAGES = (
    "hour_before",
    "hour_after",
    "six_before",
    "six_after",
    "combined",
    "treated",
    "ending",
    "zero",
    "expired",
)


def native_fungus(stage, report, player):
    """Compare stage, independent body-part clocks and the actual tablet stack."""
    effects = player["effects"]
    fungus = effects.get("fungus", {}).get("12")
    expected = None
    if fungus:
        expected = dict(seconds=fungus["duration"], intensity=fungus["intensity"])
    check(report.get("fungal_infection") == expected, f"{stage} infection clock")
    expected_clocks = {
        (kind, entry["bp"]): (entry["duration"] * 100, entry["intensity"])
        for kind in ("spores", "badpoison")
        for entry in effects.get(kind, {}).values()
    }
    actual = {
        (row["id"], row["part"]): (row["remaining_moves"], row["intensity"])
        for row in report["tactics"].get("native_modifiers", [])
        if row["id"] in ("spores", "badpoison")
    }
    check(actual == expected_clocks, f"{stage} local spores and poison")
    (pills,) = (i for i in player["inv"] if i["typeid"] == "antifungal")
    check(tablets(report)[1] == pills["charges"], f"{stage} tablet count")


def tablets(report):
    (pills,) = (item for item in report["item_instances"] if item["id"] == "antifungal")
    return pills["instance"], pills["food"]["portions"]


def continue_fungus(play, initial):
    for prefix in ("hour", "six"):
        after = play("promoted", ["--load", prefix + "_before"], ".")
        check(
            after["fungal_infection"] == initial[prefix + "_after"]["fungal_infection"],
            f"{prefix} promotion",
        )
    after = play("cure", ["--load", "combined"], f";{tablets(initial['combined'])[0]}!")
    check(
        "fungal_infection" not in after
        and tablets(after) == tablets(initial["treated"]),
        "native course of antifungals",
    )
    before = initial["combined"]["tactics"]["native_modifiers"]
    spores = {
        s["part"]: s["remaining_moves"] - after["elapsed_moves"]
        for s in before
        if s["id"] == "spores"
    }
    check(
        spores
        == {
            s["part"]: s["remaining_moves"]
            for s in after["tactics"]["native_modifiers"]
            if s["id"] == "spores"
        },
        "tablet removed local spores",
    )
    check(play("cured", ["--load", "cure"], "") == after, "tablet reload")
    for stage, next_stage in [("ending", "zero"), ("zero", "expired")]:
        report = play("decay", ["--load", stage], ".")

        def active(value):
            return any(
                e["id"] == "badpoison"
                for e in value["tactics"].get("native_modifiers", [])
            )

        check(active(report) == active(initial[next_stage]), f"{stage} poison decay")


def verify(stage):
    native_fungus(stage.name, stage.report, stage.player)


def resume(run):
    continue_fungus(run.play, run.initial)
