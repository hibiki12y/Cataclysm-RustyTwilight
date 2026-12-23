"""A card starts a robot."""

from native_shared.common import bn_effect, check
from native_shared.items import carried
from native_shared.robots import bn_allegiance, bn_robot, robot_actor

STAGES = (
    "refused",
    "ready",
    "swiped",
    "installed",
    "pilot",
    "bot_ready",
    "bot_swiped",
)
GFX = True
# Select the robot's square so the report holds BN's previews.
KEYS = "_6"


def robot_allegiance(report):
    actor = robot_actor(report)
    return actor and actor["robot"]


def native_robot_card(stage, report, source):
    robot = bn_robot(source)
    actor = robot_actor(report)
    pet = bn_effect(robot, "pet")
    check(
        actor["id"] == robot["typeid"]
        and actor["hp"] == robot["hp"]
        and actor["robot"] == bn_allegiance(robot)
        and (pet is None or pet["duration"] == 1),
        f"{stage} robot allegiance or card-made pet effect",
    )
    owned = carried(source)
    check(
        all(
            report["inventory"].get(card, 0) == owned.get(card, 0)
            for card in ("id_military", "id_industrial")
        ),
        f"{stage} cards left",
    )
    card = report["mobility"].get("robot_card")
    if pet is None:
        military = robot["typeid"] == "mon_mech_recon"
        check(
            card is not None
            and card["card"] == ("id_military" if military else "id_industrial")
            and card["mech"] == military
            and (card["item"] is None) == (owned.get(card["card"], 0) == 0),
            f"{stage} card preview",
        )
    else:
        check(card is None, f"{stage} card offered for a pet")
    piloting = "riding" in source["player"]["effects"]
    if "mech" in actor:
        cell = robot.get("battery_item")
        charge = cell["contents"]["items"][0]["charges"] if cell else None
        check(
            actor["mech"]["charges"] == charge and actor["ridden"] == piloting,
            f"{stage} battery or pilot",
        )
    else:
        check(not piloting, f"{stage} pilot without a frame")
    # A pilot acts at the frame's speed, which BN saves with the monster.
    return {
        "moves": source["player"]["moves"],
        "speed": robot["speed"] if piloting else 100,
        "state": robot_allegiance(report),
    }


def continue_robot_card(play, initial, expected):
    for begin, keys, end in (
        ("refused", "-.", "refused"),
        ("ready", "-.", "swiped"),
        ("swiped", "-.", "installed"),
        ("installed", "m", "pilot"),
        ("bot_ready", "-.", "bot_swiped"),
    ):
        after = play("action", ["--load", begin], keys)
        target = initial[end]
        spent = after["elapsed_moves"] - initial[begin]["elapsed_moves"]
        # The BN test refills the survivor's moves between its steps, so
        # only the swipe's and the boarding's own 100 moves compare. CRT
        # counts world time and bills mounting at the speed after it
        # (World::change_riding, shared with horses): BN's 100 moves take
        # 67 at the frame's 150. BN's pilot instead waits for the next
        # turn, a whole 100; this check pins CRT's existing conversion.
        bn_spent = max(expected[begin]["moves"] - expected[end]["moves"], 0)
        speed = expected[end]["speed"]
        check(
            robot_allegiance(after) == robot_allegiance(target)
            and spent == (bn_spent * 100 + speed - 1) // speed
            and (end not in ("swiped", "pilot", "bot_swiped") or bn_spent == 100)
            and all(
                after["inventory"].get(card, 0) == target["inventory"].get(card, 0)
                for card in ("id_military", "id_industrial")
            ),
            f"{begin} {keys} did not match {end}: {spent} vs {bn_spent}",
        )
        actor = robot_actor(after)
        if "mech" in actor:
            check(
                actor["mech"]["charges"] == robot_actor(target)["mech"]["charges"]
                and actor["ridden"] == robot_actor(target)["ridden"],
                f"{begin} {keys} battery or pilot",
            )
        check(
            after == play("again", ["--load", "action"], ""),
            f"{end} changed on restore",
        )


def verify(stage):
    return native_robot_card(stage.name, stage.report, stage.source)


def resume(run):
    continue_robot_card(run.play, run.initial, run.expected)
