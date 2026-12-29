"""EMP and scrambler grenades beside robots."""

from native_shared.common import check
from native_shared.items import bn_ground, carried, crt_ground
from native_shared.robots import (
    bn_allegiance,
    bn_robot,
    bn_robot_items,
    light_turret,
    native_turret,
    robot_items,
    robot_loadout,
)

STAGES = (
    "grenade_emp_before",
    "emp_off",
    "scrambler_before",
    "scrambled",
    "expired",
    "permanent",
    "hauler_before",
    "hauler_after",
    "drone_ready",
    "drone_hit",
    "unaffected",
)
GFX = True
# This seed recovers the same damaged chassis as BN's EMP capture.
SEED = "2"


def native_pulses(stage, report, source, cells):
    """BN stores temporary allegiance in seconds and ownership as a negative value."""
    power = "33 kJ" if stage == "emp_off" else "50 kJ"
    check(
        source["player"]["power_level"] == power
        and report["powers"]["power_j"] == 1000 * int(power.split()[0])
        and report["powers"]["capacity_j"] == 100_000
        and report["inventory"] == carried(source)
        and crt_ground(report) == bn_ground(source, cells)
        and robot_items(report) == bn_robot_items(source, cells),
        f"{stage} stored power, equipment or ground state",
    )
    if stage in ("drone_ready", "drone_hit"):
        drone, zombie = report["monsters"]
        saved, enemy = source["active_monsters"]
        x, y = report["player"]
        hit = stage == "drone_hit"
        check(
            drone["id"] == saved["typeid"] == "mon_manhack"
            and drone["hp"] == saved["hp"] == 10
            and drone["position"] == [x + (2 if hit else 1), y]
            and drone["temporary_friendship_moves"] == saved["friendly"] * 100
            and drone["attitude"] == "friend"
            and not drone["robot"]["friendly"]
            and drone.get("move_debt_hundredths", 0) == -100 * saved["moves"]
            and zombie["id"] == enemy["typeid"] == "mon_zombie"
            and zombie["position"] == [x + 3, y]
            and zombie["hp"] == enemy["hp"]
            and (zombie["hp"] < 80 if hit else zombie["hp"] == 80),
            f"{stage} drone movement, time or melee damage",
        )
        return
    actor = bn_robot(source)
    if stage == "emp_off":
        check(
            actor is None
            and not report["monsters"]
            and robot_items(report) == [("bot_turret_light", 1, 0, {"damage": 2001})]
            and ("9mmfmj", 1, 0, 17) in crt_ground(report),
            "EMP did not preserve the damaged turret and all 17 rounds",
        )
        return
    (actual,) = report["monsters"]
    duration = {"scrambled": 7, "hauler_after": 24}.get(stage)
    check(
        actual["id"] == actor["typeid"]
        and actual["hp"] == actor["hp"]
        and actual["position"] == [report["player"][0] + 1, report["player"][1]]
        and actor["friendly"] == (duration or (-1 if stage == "permanent" else 0))
        and actual["robot"] == bn_allegiance(actor)
        and actual.get("temporary_friendship_moves")
        == (100 * duration if duration else None)
        and (actual["attitude"] == "friend") == bool(actor["friendly"]),
        f"{stage} robot health, allegiance, position or clock",
    )
    if actor["typeid"] == "mon_turret_light":
        native_turret(stage, report, source)


def continue_pulses(play, initial, folder, say):
    """Reload a live fuse and a captured alliance without any BN files."""
    for item, spent in (("grenade_emp", 481), ("scrambler", 483)):
        start = ["--load", item + "_before"]
        pin = "{use-item:128:.}"
        armed = play("fuse", start, pin + ";2@7....")
        (live,) = armed["active_explosives"]
        x, y = armed["player"]
        check(
            live["detonate_at"] == 400
            and live["position"] == {"x": x, "y": y - 1}
            and live["item_id"] == item + "_act"
            and live["stats"]["radius"] == 4
            and armed["elapsed_moves"] == spent - 100
            and light_turret(armed)["attitude"] == "attack"
            and armed["powers"]["power_j"] == 50_000,
            f"{item} fuse or premature effect",
        )
        after = play("after", ["--load", "fuse"], ".")
        check(
            after["elapsed_moves"] == spent
            and not after["active_explosives"]
            and after == play("again", ["--load", "after"], "")
            and after == play("direct", start, pin + ";2@7....."),
            f"{item} changed across the fuse boundary",
        )
        if item == "grenade_emp":
            check(
                robot_loadout(after) == robot_loadout(initial["emp_off"])
                and after["powers"]["power_j"] == 7000,
                "resumed EMP did not recover the BN chassis and ammo or drain power",
            )
        else:
            check(
                robot_loadout(after) == robot_loadout(initial["scrambled"])
                and light_turret(after)["temporary_friendship_moves"]
                == 3300 - (spent - 400)
                and after["powers"]["power_j"] == 50_000,
                "scrambler changed ammunition, ownership, duration or power",
            )
        say(f"Verified {item} across a save before and after detonation")

    original = (folder / "scrambled").read_bytes()
    try:
        play("refused", ["--load", "scrambled"], "_6-.")
    except RuntimeError as error:
        if "choose a suitable animal, mech or robot first" not in str(error):
            raise
    else:
        raise RuntimeError("a temporary alliance granted the owner menu")
    check(
        (folder / "scrambled").read_bytes() == original
        and not (folder / "refused").exists(),
        "a rejected command changed a save",
    )
    owner = play("off", ["--load", "permanent"], "_6-.")
    check(
        not owner["monsters"] and robot_items(owner) == robot_items(initial["emp_off"]),
        "the permanent owner could not retrieve the turret",
    )
    almost = play("almost", ["--load", "scrambled"], "." * 6)
    expired = play("end", ["--load", "almost"], ".")
    permanent = play("stable", ["--load", "permanent"], "." * 7)
    check(
        light_turret(almost)["temporary_friendship_moves"] == 100
        and light_turret(almost)["attitude"] == "friend"
        and light_turret(expired)["attitude"] == "attack"
        and "temporary_friendship_moves" not in light_turret(expired)
        and robot_loadout(expired) == robot_loadout(initial["expired"])
        and robot_loadout(permanent) == robot_loadout(initial["permanent"])
        and light_turret(permanent)["attitude"] == "friend"
        and expired == play("again", ["--load", "end"], ""),
        "temporary or permanent allegiance changed on resume",
    )
    say("Verified the last second of temporary allegiance and permanent ownership")

    approach = play("approach", ["--load", "drone_ready"], ".")
    result = play("strike", ["--load", "approach"], ".")
    drone, enemy = result["monsters"]
    blows = result["combat_report"]["attacks"]
    check(
        approach["monsters"][0]["position"]
        == initial["drone_hit"]["monsters"][0]["position"]
        and drone["temporary_friendship_moves"] == 5800
        and drone["attitude"] == "friend"
        and drone["hp"] == 10
        and enemy["hp"] < 80
        and result["injuries"] == initial["drone_ready"]["injuries"]
        and blows
        and all(
            a["attacker"] == {"monster": "mon_manhack"}
            and a["defender"] == {"monster": "mon_zombie"}
            for a in blows
        )
        and result == play("again", ["--load", "strike"], "")
        and result == play("direct", ["--load", "drone_ready"], ".."),
        "the temporary ally did not close and strike across a save",
    )
    say("Verified autonomous drone movement and melee without ownership")


def verify(stage):
    native_pulses(stage.name, stage.report, stage.source, stage.cells)


def resume(run):
    continue_pulses(run.play, run.initial, run.folder, run.say)
