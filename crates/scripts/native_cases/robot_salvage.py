"""What an EMP leaves of a robot."""

from native_shared.common import check
from native_shared.items import carried, crt_ground, floor_items

STAGES = (
    "emp_ready",
    "emp_destroyed",
    "loose",
    "magazines",
    "empty",
    "sealed",
    "tools",
)
GFX = True


def native_salvage(stage, report, source, cells):
    """Compare physical wrecks, loose rounds, nested loads and unloaded tools."""
    expected = []
    for it, dx, dy in floor_items(source, cells):
        name = it["typeid"]
        damage = it.get("damaged", 0) if name.startswith("broken_") else None
        ammo, rounds = None, it.get("charges")
        if contents := it.get("contents", {}).get("items"):
            (load,) = contents
            ammo, rounds = load["typeid"], load["charges"]
        expected.append((name, dx, dy, damage, ammo, rounds))
    x, y = report["player"]
    actual = [
        (
            it["id"],
            it["position"][0] - x,
            it["position"][1] - y,
            it.get("wreck_damage"),
            it.get("ammo"),
            it.get("rounds"),
        )
        for it in report["item_instances"]
        if it["position"] is not None
    ]
    check(
        sorted(expected, key=str) == sorted(actual, key=str)
        and report["inventory"] == carried(source)
        and not any(
            "robot" in it for it in report["item_instances"] if "wreck_damage" in it
        ),
        f"{stage} changed BN wreck damage, equipment or remaining ammunition",
    )
    if stage == "emp_ready":
        (saved,) = source["active_monsters"]
        (turret,) = report["monsters"]
        check(
            turret["hp"] == saved["hp"] == 15
            and turret["robot_ammo"] == saved["ammo"] == {"9mmfmj": 17},
            "wrong pre-blast turret",
        )
    else:
        check(not report["monsters"], f"{stage} revived a destroyed robot")


def continue_salvage(play, initial, say):
    """Check the same physical item after pickup and an EMP split across a save."""
    for stage, kind, damage in (
        ("loose", "broken_turret_light", 583),
        ("sealed", "broken_grenade_hack", 1750),
        ("empty", "broken_secubot", 0),
    ):
        (floor,) = (it for it in initial[stage]["item_instances"] if it["id"] == kind)
        keys = f",/{kind}.."
        slot = stage
        if stage == "empty":
            blocked = play("blocked", ["--load", stage], keys)
            check(
                floor["weight_mg"] > blocked["load"]["capacity_mg"]
                and floor in blocked["item_instances"]
                and blocked["elapsed_moves"] == 0
                and blocked == play("refused", ["--load", "blocked"], ""),
                "the heavy wreck should stay on the floor at no cost",
            )
            slot = "empty-dangerous"
        result = play("picked", ["--load", slot], keys)
        (carried_item,) = (it for it in result["item_instances"] if it["id"] == kind)
        check(
            floor["instance"] == carried_item["instance"]
            and carried_item["position"] is None
            and carried_item["equipped"] == (stage != "sealed")
            and carried_item["wreck_damage"] == damage
            and result == play("retained", ["--load", "picked"], ""),
            f"{stage} changed physical wreck during pickup or reload",
        )
    start = ["--load", "emp_ready"]
    throw = "{use-item:128:.};2@7...."
    armed = play("armed", start, throw)
    after = play("after", ["--load", "armed"], ".")
    (row,) = after["combat_report"]["attacks"][0]["damage"]
    (wreck,) = (it for it in after["item_instances"] if "wreck_damage" in it)
    check(
        len(armed["active_explosives"]) == 1
        and not after["active_explosives"]
        and not after["monsters"]
        and after["kills"] == 1
        and crt_ground(after) == crt_ground(initial["emp_destroyed"])
        and row["dealt"] == 15
        and wreck["wreck_damage"] == min(4000, 2500 * (row["raw"] - 15) // 30)
        and after == play("direct", start, throw + ".")
        and after == play("again", ["--load", "after"], ""),
        "EMP lost rounds, changed wear, or counted excess damage as HP",
    )
    say("Verified wrecks and ammunition after deleting all BN inputs")


def verify(stage):
    native_salvage(stage.name, stage.report, stage.source, stage.cells)
    if stage.name == "empty":
        # Only a new import can opt in to lifting the 100 kg wreck.
        (avatar,) = stage.world.glob("*.sav")
        stage.play(
            "empty-dangerous",
            [
                "--import-bn-world",
                avatar,
                "--seed",
                str(stage.report["seed"]),
                "--manual-pickup",
                "--dangerous-pickups",
            ],
            "",
        )


def resume(run):
    continue_salvage(run.play, run.initial, run.say)
