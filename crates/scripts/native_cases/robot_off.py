"""The survivor switches robots off and gets their items."""

from native_shared.common import bn_effect, check
from native_shared.items import bn_ground, carried, crt_ground, ground_ids, single_item
from native_shared.robots import (
    bn_allegiance,
    bn_robot,
    bn_robot_items,
    robot_actor,
    robot_items,
)

STAGES = (
    "hauler",
    "hauler_off",
    "mech",
    "mech_off",
    "turret",
    "turret_off",
    "drone",
    "drone_off",
)
GFX = True
# Select the robot's square so the report holds BN's previews.
KEYS = "_6"


def robot_off_cost(source):
    return {"hauler": 700}.get(source, 100)


def native_robot_off(stage, report, source, cells):
    robot = bn_robot(source)
    actor = robot_actor(report)
    check((robot is None) == (actor is None), f"{stage} robot presence")
    check(report["inventory"] == carried(source), f"{stage} inventory")
    bn = bn_ground(source, cells)
    crt = crt_ground(report)
    check(ground_ids(crt) == ground_ids(bn), f"{stage} floor items {crt} {bn}")
    for row in bn:
        if row[0] == "9mmfmj":
            check([r[3] for r in crt if r[0] == row[0]] == [row[3]], "ammo stack")
    floor = [
        it for cell in cells for pile in cell.get("items", [])[2::3] for it in pile
    ]
    for it in floor:
        if it["typeid"] == "huge_atomic_battery_cell":
            charge = it["contents"]["items"][0]["charges"]
            check(
                single_item(report, it["typeid"])["battery"]["charges"] == charge,
                f"{stage} dropped battery charge",
            )
        if it["typeid"].startswith("bot_"):
            # monster::to_item marks a pet's item and damages it only below
            # full HP. Each robot here is at full HP without a name.
            pet = stage in ("hauler_off", "mech_off")
            check(
                ("SPAWN_FRIENDLY" in it.get("item_tags", [])) == pet
                and it.get("damaged", 0) == 0
                and "item_label" not in it.get("item_vars", {}),
                f"{stage} BN revert item marker or damage",
            )
    check(
        robot_items(report) == bn_robot_items(source, cells),
        f"{stage} robot item state",
    )
    if robot is None:
        return {"moves": source["player"]["moves"]}
    # Only the turret has BN's has_reloadable_ammo. The drone's payload is
    # INTERIOR_AMMO without DROPS_AMMO.
    loaded = {k: v for k, v in robot.get("ammo", {}).items() if v > 0}
    check(
        actor["id"] == robot["typeid"]
        and actor["hp"] == robot["hp"]
        and actor["robot"] == bn_allegiance(robot)
        and actor.get("robot_ammo") == (loaded if stage == "turret" else None),
        f"{stage} robot",
    )
    preview = report["mobility"]["robot_shutdown"]
    revert = {
        "hauler": "bot_haulerbot",
        "mech": "bot_mech_lifter",
        "turret": "bot_turret_light",
        "drone": "bot_grenade_hack",
    }[stage]
    ammo = {} if stage == "drone" else robot.get("ammo", {})
    check(
        preview["item"] == revert
        and preview["moves"] == robot_off_cost(stage)
        and preview["ammo"] == ammo
        and preview["battery"] == ("battery_item" in robot)
        and preview["friendly_spawn"] == (bn_effect(robot, "pet") is not None)
        and preview["damage"] == 0
        and preview["label"] is None,
        f"{stage} deactivation preview {preview}",
    )
    return {"moves": source["player"]["moves"]}


def continue_robot_off(play, initial, expected):
    for begin, keys in (
        ("hauler", "-."),
        ("mech", "-]."),
        ("turret", "-."),
        ("drone", "-."),
    ):
        end = f"{begin}_off"
        after = play("action", ["--load", begin], keys)
        target = initial[end]
        check(
            robot_actor(after) is None
            and after["inventory"] == target["inventory"]
            and crt_ground(after) == crt_ground(target)
            and robot_items(after) == robot_items(target)
            and after["elapsed_moves"] - initial[begin]["elapsed_moves"]
            == expected[begin]["moves"] - expected[end]["moves"]
            == robot_off_cost(begin),
            f"{begin} {keys} did not match {end}",
        )
        check(
            after == play("again", ["--load", "action"], ""),
            f"{end} changed on restore",
        )


def verify(stage):
    return native_robot_off(stage.name, stage.report, stage.source, stage.cells)


def resume(run):
    continue_robot_off(run.play, run.initial, run.expected)
