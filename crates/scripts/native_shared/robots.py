"""Robots that the survivor owns."""

from native_shared.common import bn_effect, check
from native_shared.items import bn_ground, carried, crt_ground, floor_items


def robot_actor(report):
    """The robot in a native case, or None once it is deactivated."""
    rows = [m for m in report["monsters"] if "robot" in m]
    check(len(rows) <= 1, "more than one robot")
    return rows[0] if rows else None


def bn_robot(source):
    rows = source["active_monsters"]
    check(len(rows) <= 1, "more than one BN robot")
    return rows[0] if rows else None


def bn_allegiance(robot):
    pet = bn_effect(robot, "pet")
    paid = bn_effect(robot, "paid")
    return {
        "friendly": robot["friendly"] < 0,
        "pet_seconds": pet["duration"] if pet else None,
        "paid_seconds": paid["duration"] if paid and paid["duration"] > 0 else None,
    }


def bn_robot_state(it):
    """The state monster::to_item wrote, as CRT reports it, or None."""
    state = {}
    if it.get("damaged", 0) > 0:
        state["damage"] = it["damaged"]
    label = it.get("item_vars", {}).get("item_label")
    if label is not None:
        state["label"] = label
    if "SPAWN_FRIENDLY" in it.get("item_tags", []):
        state["friendly"] = True
    if "SPAWN_HOSTILE" in it.get("item_tags", []):
        state["hostile"] = True
    return state or None


def bn_robot_items(source, cells):
    """Each loose BN robot item as (id, dx, dy, state) around the survivor."""
    return sorted(
        (
            (it["typeid"], x, y, bn_robot_state(it))
            for it, x, y in floor_items(source, cells)
            if it["typeid"].startswith("bot_")
        ),
        key=str,
    )


def robot_items(report):
    """Each CRT robot item on the ground as (id, dx, dy, state)."""
    x, y = report["player"]
    return sorted(
        (
            (i["id"], i["position"][0] - x, i["position"][1] - y, i.get("robot"))
            for i in report["item_instances"]
            if i["position"] is not None and i["id"].startswith("bot_")
        ),
        key=str,
    )


def robot_loadout(report):
    """Use physical round totals. CRT may split the stack BN merged on unload."""
    actor = robot_actor(report)
    robot = None
    if actor is not None:
        x, y = report["player"]
        ax, ay = actor["position"]
        robot = (
            actor["id"],
            ax - x,
            ay - y,
            actor["hp"],
            actor.get("name"),
            actor["robot"],
            actor.get("robot_ammo", actor.get("robot_payload", {})),
        )
    pack = [it for it in report["item_instances"] if it["position"] is None]
    return {
        "actor": robot,
        "pack": {k: n for k, n in report["inventory"].items() if k != "9mmfmj"},
        "rounds": sum(it["pack_charges"] for it in pack if it["id"] == "9mmfmj"),
        "carried_bots": [
            (it["id"], it.get("robot")) for it in pack if it["id"].startswith("bot_")
        ],
        "floor": crt_ground(report),
        "floor_bots": robot_items(report),
    }


def native_robot_loadout(stage, report, source, cells):
    """Compare the actor, every floor pile and both sides of the magazine."""
    player = source["player"]
    robot = bn_robot(source)
    actor = None
    if robot is not None:
        # BN writes zeroes for all compatible variants after place_monster.
        ammo = {k: n for k, n in robot["ammo"].items() if n > 0}
        check(
            robot["friendly"] == (0 if stage == "hostile_back" else -1),
            f"{stage} BN friendly sentinel",
        )
        x, y, _ = player["abs_pos"]
        ax, ay, _ = robot["pos_abs"]
        actor = (
            robot["typeid"],
            ax - x,
            ay - y,
            robot["hp"],
            robot.get("unique_name") or None,
            bn_allegiance(robot),
            ammo,
        )
    pack = player.get("inv", [])
    expected = {
        "actor": actor,
        "pack": {k: n for k, n in carried(source).items() if k != "9mmfmj"},
        "rounds": sum(it["charges"] for it in pack if it["typeid"] == "9mmfmj"),
        "carried_bots": [
            (it["typeid"], bn_robot_state(it))
            for it in pack
            if it["typeid"].startswith("bot_")
        ],
        "floor": bn_ground(source, cells),
        "floor_bots": bn_robot_items(source, cells),
    }
    actual = robot_loadout(report)
    check(actual == expected, f"{stage} import {actual} differs from BN {expected}")
    if stage == "drone_back":
        check(
            robot_actor(report).get("robot_payload") == {"grenade": 1},
            "the grenade must stay sealed inside the hack",
        )
    if stage == "turret_item":
        check(
            expected["floor_bots"] == [("bot_turret_light", 1, 0, {"damage": 2001})],
            "hurt turret lost its damage",
        )
    if stage == "hauler_item":
        check(
            expected["floor_bots"]
            == [("bot_haulerbot", 1, 0, {"label": "Bolt", "friendly": True})],
            "pet lost its name or flag",
        )
    return player["moves"], expected


def continue_robot_items(case, play, initial, expected, say):
    """Replay each BN transition, including free refusals, without its source."""
    if case == "robot_deploy":
        steps = (
            ("turret_hurt", "_6-.", "turret_item", 100),
            ("turret_item", ",/bot_turret_light.a6", "turret_back", 100),
            ("hauler_named", "_6-.", "hauler_item", 100),
            ("hauler_item", ",/bot_haulerbot.a6", "hauler_back", 100),
            ("blocked", ",/bot_turret_light.a4", "blocked_after", 0),
            ("drone", ";/bot_grenade_hack.a", "drone_back", 60),
            ("hostile_item", ";/bot_turret_light.a6", "hostile_back", 100),
        )
    else:
        steps = (
            ("half", "-].", "reloaded", 100),
            ("reloaded", "-].", "full", 0),
            ("full", "-]].", "unloaded", 100),
            ("unloaded", "-].", "reloaded_again", 100),
            ("reloaded_again", "-.", "reloaded_off", 100),
        )
    for begin, keys, end, cost in steps:
        moves, target = expected[end]
        after = play("action", ["--load", begin], keys)
        actual = robot_loadout(after)
        check(actual == target, f"{begin} {keys} gave {actual}, BN {end} has {target}")
        # BN's saved moves count down. These survivors have speed 100.
        check(
            after["elapsed_moves"] - initial[begin]["elapsed_moves"]
            == expected[begin][0] - moves
            == cost,
            f"{begin} {keys} cost differs from BN",
        )
        check(
            after == play("again", ["--load", "action"], ""),
            f"{end} changed on restore",
        )
        say(f"Verified {begin} {keys} against BN {end}")


def light_turret(report):
    (turret,) = (m for m in report["monsters"] if m["id"] == "mon_turret_light")
    return turret


def native_turret(stage, report, source):
    """Compare every clock and cartridge, including an expired lock and an empty gun."""
    actors = {m["typeid"]: m for m in source["active_monsters"]}
    turret = actors["mon_turret_light"]
    actual = light_turret(report)
    ammo = {k: n for k, n in turret["ammo"].items() if n}
    attack = turret["special_attacks"]["gun"]
    aim = bn_effect(turret, "targeted")
    expected = {
        "attack": "gun",
        "weapon": "ksub2000_turret_fake",
        "ammo": next(iter(ammo), None),
        "shots": ammo.get("9mmfmj", 0),
        "cooldown": 100 * attack["cooldown"],
        "aimed": max(0, 100 * aim["duration"]) if aim else 0,
        "enabled": attack["enabled"],
    }
    check(
        actual["gun_attacks"] == [expected]
        and actual.get("move_debt_hundredths", 0) == max(0, -100 * turret["moves"])
        and actual["robot_ammo"] == ammo
        and actual["attitude"] == ("friend" if turret["friendly"] else "attack"),
        f"{stage} gun state {actual}, expected {expected}",
    )
    check(len(actors) == len(report["monsters"]), f"{stage} unexpected actors")
    for monster in report["monsters"]:
        saved = actors[monster["id"]]
        bleed = bn_effect(saved, "bleed")
        check(
            monster["hp"] == saved["hp"]
            and monster["bleeding"] == (bleed["intensity"] if bleed else 0)
            and monster["bleed_seconds"] == (bleed["duration"] if bleed else 0),
            f"{stage} wound on {monster['id']}",
        )
    parts = report["injuries"]["parts"]
    check(
        len(parts) == 6
        and all(
            part["hp"] == source["player"]["body"][name]["hp_cur"]
            for name, part in parts.items()
        ),
        f"{stage} survivor health",
    )
