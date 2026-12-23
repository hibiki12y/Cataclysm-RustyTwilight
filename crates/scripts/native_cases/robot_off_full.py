"""Robots that are switched off on a full tile and on lava."""

from native_shared.common import check
from native_shared.items import bn_ground, carried, crt_ground
from native_shared.robots import bn_robot, bn_robot_items, robot_actor, robot_items

STAGES = ("crowded", "crowded_off", "lava", "lava_off")
GFX = True
# Select the robot's square so the report holds BN's previews.
KEYS = "_6"


def native_robot_off_full(stage, report, source, cells):
    """BN's crowded and lava cases: every floor item, its charges and state."""
    robot = bn_robot(source)
    actor = robot_actor(report)
    check((robot is None) == (actor is None), f"{stage} robot presence")
    check(report["inventory"] == carried(source), f"{stage} inventory")
    bn = bn_ground(source, cells)
    crt = sorted(crt_ground(report), key=str)
    check(crt == bn, f"{stage} floor items {crt} {bn}")
    check(robot_items(report) == bn_robot_items(source, cells), f"{stage} robot items")
    if robot is None:
        return {"moves": source["player"]["moves"]}
    preview = report["mobility"]["robot_shutdown"]
    check(
        actor["id"] == robot["typeid"] == "mon_turret_light"
        and actor["hp"] == robot["hp"]
        and preview["item"] == "bot_turret_light"
        and preview["moves"] == 100
        and preview["ammo"] == robot["ammo"]
        and preview["damage"] == 0
        and preview["label"] is None
        and not preview["friendly_spawn"],
        f"{stage} deactivation preview {preview}",
    )
    return {"moves": source["player"]["moves"]}


def continue_robot_off_full(play, initial, expected, say):
    """Deactivate in CRT from crowded and lava and compare with BN's result."""
    for begin in ("crowded", "lava"):
        end = f"{begin}_off"
        after = play("action", ["--load", begin], "-.")
        target = initial[end]
        check(
            robot_actor(after) is None
            and after["inventory"] == target["inventory"]
            and crt_ground(after) == crt_ground(target)
            and robot_items(after) == robot_items(target)
            and after["elapsed_moves"] - initial[begin]["elapsed_moves"]
            == expected[begin]["moves"] - expected[end]["moves"]
            == 100,
            f"{begin} did not match {end}: {crt_ground(after)} {crt_ground(target)}",
        )
        check(
            after == play("again", ["--load", "action"], ""),
            f"{end} changed on restore",
        )
    say("Verified BN overflow after CRT deactivation")


def verify(stage):
    return native_robot_off_full(stage.name, stage.report, stage.source, stage.cells)


def resume(run):
    continue_robot_off_full(run.play, run.initial, run.expected, run.say)
