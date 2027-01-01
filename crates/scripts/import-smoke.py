#!/usr/bin/env python3
"""Verify generated BN inputs, continued play without BN, and deterministic saves.

Build with `cargo build --release --locked --features lua` and run this file
from the checkout as `import-smoke.py [binary] [data] [--jobs N]`. Each sample
save is checked in its own copy of the generated world, `--jobs` of them at a
time. It only writes to a temporary directory.
"""

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import threading
import traceback
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from tempfile import TemporaryDirectory

GENERATOR = Path(__file__).resolve().with_name("demo-worlds.py")


def guide_keys(name):
    """Play the exact rescue and return routes shipped with the guides."""
    path = GENERATOR.parents[1] / "docs" / f"{name}.keys"
    return path.read_text(encoding="utf-8").rstrip("\n")


# Basic attacks alone: a technique of the weapon would change an exact blow.
BASIC = "@t1."

# Loaded characters and unfinished menus from the player guide. Replay the
# second part in a fresh process with no access to the original BN world.
# Each entry specifies keys before saving, keys after loading and start options.
CASES = {
    "player": ("", ".r", ["--site", "hospital"]),
    "glock_19": ("", ".", []),
    "powers": ("", "..", ["--magical-nights"]),
    "world": ("", ".", []),
    "puppies": ("", ".", ["--seed", "42"]),
    "followup": ('"c', '."na.', ["--seed", "42"]),
    "dave": (
        '"a."c.' * 5 + '"1.2.',
        "3.",
        ["--seed", "42", "--quest-giver", "refugee_beggar2"],
    ),
    "recover_lesson": ('"z', ".", ["--seed", "42"]),
    "speed_lesson": ('"z.', '"z."z.', ["--seed", "42"]),
    "active_lesson": ('"z.', '"z."z.', ["--seed", "42"]),
    "reapply_lesson": ('"w', '."z."z.', ["--seed", "42"]),
    "book_level": ("0m1,", ".", ["--magical-nights", "--seed", "42"]),
    "book_timed": ("0m1;", ".", ["--magical-nights", "--seed", "42"]),
    "spell_timed": ("0me", ".", ["--magical-nights", "--seed", "42"]),
    "spell_level": ("0me", ".", ["--magical-nights", "--seed", "42"]),
    "spell_capped": ("0me", ".", ["--magical-nights", "--seed", "42"]),
    "spell_unlit": ("0me", ".", ["--magical-nights", "--seed", "42"]),
    "spell_disabled": ("0me", ".", ["--magical-nights", "--seed", "42"]),
    "spell_reading": ("0me", ".", ["--magical-nights", "--seed", "42"]),
    "spell_lamp": ("0me", ".", ["--magical-nights", "--seed", "42"]),
    "spell_dark": ("0me", ".", ["--magical-nights", "--seed", "42"]),
    "spell_implant": ("0me", "00b.0me.", ["--magical-nights", "--seed", "42"]),
    "spell_lesson": ('"z', ".", ["--magical-nights", "--seed", "42"]),
    "spell_practice": ('"w', '."z.', ["--magical-nights", "--seed", "42"]),
    # Speed falls as the student studies. With pocket warmth (sm-climate-gear)
    # the hands stay above freezing (rate 88 instead of 84), finishing in 26 sessions.
    "spell_tuition": ('"w.', '"z.' * 26, ["--magical-nights", "--seed", "42"]),
    "paused_lesson": ('"z', ".", ["--seed", "42"]),
    "style_lesson": ('a"yjz.' + '"z.' * 14, '"z.' * 21 + '"y', ["--seed", "42"]),
    "farm_lesson": ('a"yjz.', '"z."nc.', ["--seed", "42"]),
    "doctor": ('"c."n', 'a."nc.', ["--seed", "42"]),
    "empty_pockets": ('"a', ".", ["--seed", "42"]),
    "hunt": ('"m', "c.", ["--seed", "42"]),
    "unfinished_hunt": ('"!', '."l', ["--seed", "42"]),
    "city_dog": ('"m', '""a."m', ["--seed", "42"]),
    "city_mother": ('"m', '""a."m', ["--seed", "42"]),
    "city_center": ('"m', '""a."m', ["--seed", "42"]),
    "wolves_road": ('"m', '""a."m', ["--seed", "42"]),
    "cats_road": (
        guide_keys("retry-cat"),
        guide_keys("retry-cat-home"),
        ["--seed", "42"],
    ),
    "cats_assigned": (
        guide_keys("cage-cat"),
        guide_keys("cage-cat-home"),
        ["--seed", "0"],
    ),
    "cats_caged": ("", guide_keys("bring-cat"), ["--seed", "42"]),
    "wolves": ('"m', '"d"mc."n', ["--seed", "0"]),
    "cats": ('"m', "c.", ["--seed", "317"]),
    "dog": ('"m', "u.", ["--seed", "317"]),
    "dog_stairs": ("];2a....", '["u.', ["--seed", "42"]),
    "dog_waiting": ("", "];2a[", ["--seed", "42"]),
    "dog_landing": ("]", ";2a[]", ["--seed", "42"]),
    "dog_blocked": ("", ";2a.", ["--seed", "42"]),
    "pet_train": ("_6+x_6+", "._6+", ["--seed", "42"]),
    "pet_lesson": ("_6+", "._6+", ["--seed", "42"]),
    "pet_bonded": ("_6+", "._6+", ["--seed", "42"]),
    "pet_play": ("_6yx_6y", "._6y", ["--seed", "42"]),
    "pet_playing": ("_6y", "._6y", ["--seed", "42"]),
    "pet_paused": ("_6y", "._6y", ["--seed", "42"]),
    "pet_meal": ("_6w[", "._6w", ["--seed", "42"]),
    "pet_fed": ("_6w].", "._6w", ["--seed", "42"]),
    "pet_diet": ("_6w", "._6w", ["--seed", "42"]),
    "pet_armor": ("_6i]", "._6i.", ["--seed", "42"]),
    "pet_armored": ("_6i", "._6i.", ["--seed", "42"]),
    "pet_burdened": ("_6i", "i_", ["--seed", "42"]),
    "led_up": ("]....h....", "h", ["--seed", "42"]),
    "led_down": ("[h", "h", ["--seed", "42"]),
    "led_loose": ("_6e", "]hh....", ["--seed", "42"]),
    "pet_pending": ("_x_", ".", ["--seed", "42"]),
    "pet_cancel": ("_", "n", ["--seed", "42"]),
    "pet_spill": ("_x_", "y", ["--seed", "42"]),
    "pet_multi": ("_6am2]1", "2]x.", ["--seed", "42"]),
    "pet_limited": ("_6am2]x", ".", ["--seed", "42"]),
    "pet_stash": ("_6as._6as._6at]", "._6as._6ad.", ["--seed", "42"]),
    "pet_full": ("_6at[", "._6a", ["--seed", "42"]),
    "pet_bag": ("_6a[", "._6a.", ["--seed", "42"]),
    "pet_bag_room": ("_6a[", "._6a.", ["--seed", "42"]),
    "pet_packed": ("_6a]", ".", ["--seed", "42"]),
    "push_dog": ("_6", ">_6", ["--seed", "42"]),
    "push_wall": ("_6", ">_6", ["--seed", "42"]),
    "push_occupied": ("_6", ">_6", ["--seed", "42"]),
    "push_tied": ("_6", ">_6", ["--seed", "42"]),
    "push_drone": ("_3", ">_3", ["--seed", "42"]),
    "pet_orders": ("_6]nQR 온", "빛._8nWillow._4o_4nQuartz._4", ["--seed", "42"]),
    "pet_docile": ("_4", "o", ["--seed", "42"]),
    "dog_leash": ("_6]", "j_6k_6k_6e_6e_6j", ["--seed", "42"]),
    "dog_tied": ("_7", "e_7e_7j_7j_7k", ["--seed", "42"]),
    "dog_no_rope": ("_6", "_", ["--seed", "42"]),
    "horde": ('d"m', '"s"mc.', ["--seed", "0"]),
    "tracker_road": ('"a."]a."c."]c."n', 'a."nm', ["--seed", "317"]),
    "tracker": ('"a."m', '""]a."c."]c."n', ["--seed", "317"]),
    "workstation": ('"e.', '"c.', ["--seed", "42"]),
    "border": ('g>d"e.', "a" * 61 + '"c.', ["--seed", "42"]),
    "residents": ("..", "..", ["--seed", "2"]),
    "tailor": (";14m", ";14m", ["--seed", "388"]),
    "station": ("w", "wd", []),
    "stairs": ("[", "]", []),
    "fitted": ("[", "]", ["--seed", "42"]),
    "cables": ("$=2.$]c1*40", ".$]=1.", ["--seed", "42"]),
    "tank_milk": ("~2~2~1$-1.$]-1*2", ".$-", ["--seed", "42"]),
    "tank_water": ("$-2*8", ".$-2*3.", ["--seed", "42"]),
    "driver": ("", "5", ["--seed", "42"]),
    "passenger": ("", "$b$b", ["--seed", "42"]),
    "airborne": ("", "5[[$e", ["--seed", "42"]),
    "trap": ("|6y", ".", ["--seed", "8"]),
    "radiation": ("#g", "sb#", []),
    "wounds": ("", ".", []),
    "badge": ('."n', "c.", []),
    "circuit": ("", ".|w*4", []),
    "wheel": ("$b$ew.", "$b", ["--seed", "8"]),
    "pantry": ("", ".;11!", []),
    "hatch": ("|6o", ".d", ["--seed", "8"]),
    "effects": (".", ".", ["--seed", "9"]),
    "illness": ("];2", "!;3![", ["--seed", "42"]),
    "modifiers": ("]@e3", "@..[.@e", ["--seed", "42"]),
    "symptoms": (".@e", "@..", ["--seed", "36"]),
    "mask": (";1a......#", "#.#", ["--seed", "42"]),
    "fungus": (".;2", "!;3!", ["--seed", "42"]),
    # A full survivor confirms the apple.
    "parasites": (".;2", "!;3!.", ["--seed", "42"]),
    "food_truck": ("$k$o1>>", ".~2$t", ["--seed", "42"]),
    "coolers": ("$j3", ".$j1.~2$j", ["--seed", "42"]),
    "double_decker": ("]", "[", ["--seed", "42"]),
    "shield": (".", ";4e.", ["--seed", "42", "--weapon-wear", "always"]),
    "mount_push": ("]n", "]y", ["--seed", "42"]),
    "mount_aligned": ("", "]", ["--seed", "42"]),
    "mount_stairs": ("]", "[", ["--seed", "42"]),
    "mount_ladder": ("]", "[", ["--seed", "42"]),
    "mount_horse_block": ("m", "m", ["--seed", "42"]),
    "mount_dog_block": ("m", "m", ["--seed", "42"]),
    "milk": ("_6,]x_", ".", ["--seed", "42"]),
    "milk_drink": ("_6,x_", "e", ["--seed", "42"]),
    "milk_pour": ("_6,g2]]", ".", ["--seed", "42"]),
    "milk_spill": ("_6,._g", "5.", ["--seed", "42"]),
    "mech_charge": ("_", "_._", ["--seed", "42"]),
    "mech_wall": ("lll", "l?", ["--seed", "0"]),
    "mech_collision": ("lll", "l?", ["--seed", "0"]),
    "horse_sap": ("", ".?", ["--seed", "0"]),
    "horse_bile": ("", ".?", ["--seed", "42"]),
    "shear": ("_x_", ".", ["--seed", "42"]),
    "mech": ("_6-._6ml", "_4d_6-.", ["--seed", "42"]),
    "mech_burst": ("_6-._6m*m6", ".", ["--seed", "42"]),
    "mech_card": ("_6-.", "_6-._6m", ["--seed", "42"]),
    "bot_card": ("_2-._6-.", "4444....", ["--seed", "42"]),
    "grocery_pay": ("_6-5.", "_6-.", ["--seed", "42"]),
    "grocery_expire": ("", "." * 31, ["--seed", "42"]),
    "bot_off": ("_6-.", "_2-.", ["--seed", "42"]),
    "bot_reload": ("_6-]._6", "-]].", ["--seed", "42"]),
    "bot_deploy": ("_6-.,/bot_turret_light.a", "6", ["--seed", "42"]),
    "bot_drone": (";/bot_grenade_hack.", "a", ["--seed", "42"]),
    "bot_hauler": ("_6-.,/bot_haulerbot.a", "2", ["--seed", "42"]),
    "wreck_magazines": (BASIC + "d", "d", ["--seed", "0"]),
    "acid_remains": ("d", "d", ["--seed", "317"]),
    "smoke_burst": ("d", "d", ["--seed", "317"]),
    "split_worm": ("d", "d", ["--seed", "317"]),
    "split_blob": (BASIC + "dd", "d", ["--seed", "317"]),
    "split_truce": ("/d.........", ".", ["--seed", "317"]),
    "roach_nest": ("d", "d", ["--seed", "317"]),
    "blast_chain": (BASIC + "d", ".", ["--seed", "0"]),
    "blast_wall": ("d", "dw", ["--seed", "0"]),
    "fuel_spark": ("d", ".", ["--seed", "317"]),
    "fuel_fire": (BASIC + "d", "a", ["--seed", "317"]),
    "burning_zombie": ("..", "....", ["--seed", "317"]),
    "bile_burst": (BASIC + "d", ".", ["--seed", "317"]),
    "spell_vines": ("0s;.", ".....", ["--magical-nights", "--seed", "0"]),
    "strange_gas": (".", "~1", ["--seed", "42"]),
    "snow_day": ("~1", ".", ["--seed", "42"]),
    # Pull the pin of item 2 in the use menu, then throw it.
    "pulse_emp": ("{use-item:128:.};2@7....", ".", ["--seed", "2"]),
    "pulse_scramble": ("{use-item:128:.};2@7....", ".", ["--seed", "317"]),
    "pulse_expiry": (".", ".", ["--seed", "317"]),
    "turret_friend": (".", "..?", ["--seed", "317"]),
    "turret_hostile": (".", "..?", ["--seed", "317"]),
    "turret_screen": ("...", "8..?", ["--seed", "317"]),
    "horse_melee": (".", ".?", ["--seed", "0"]),
    "horse_acid": (".", ".?", ["--seed", "0"]),
    "mount_strike": ("l?", "?l", ["--seed", "0"]),
    "mount_guard": (".?", "?_", ["--seed", "0"]),
    "foot_guard": (".?", "?_", ["--seed", "0"]),
    "mount_refusal": ("l", "h", ["--seed", "42"]),
    "mount_trained": ("l", "h", ["--seed", "42"]),
    "mount_spooked": (".....", ".", ["--seed", "0"]),
    "mounts": ("_6md", "@gd_2d", ["--seed", "42"]),
    "taming": ("_6t_6h_6m_2d_8", "h_8h_8m", ["--seed", "42"]),
    "horse_border": ("_6h_6mg>d", "a", ["--seed", "42"]),
    "bike_border": ("$b$ewwww" + "." * 16 + "5", "5s.", ["--seed", "42"]),
    "rider": (
        guide_keys("ride-daisy"),
        "a",
        ["--quest-id", "MISSION_ISHERWOOD_EDDIE_3", "--seed", "42"],
    ),
}


def files_under(folder):
    """Include all maps and metadata when checking for writes to BN input."""
    return {
        p.relative_to(folder): hashlib.sha256(p.read_bytes()).digest()
        for p in folder.rglob("*")
        if p.is_file()
    }


def check_shield(report, turn):
    """Both swings must wear only the shield BN put on the right arm."""
    items = {item["instance"]: item for item in report["item_instances"]}
    gear = report["equipment"]
    block = report["combat_report"]["attacks"][0]["block"]
    if not (
        report["elapsed_moves"] == turn * 100
        and gear["shield_side"] == "right"
        and gear["block"]["instance"] == block["id"] == 1
        and block["prevented"] > 0
        and items[1]["equipped"]
        and items[1]["armor"]["damage"] == turn + 2
        and not items[3]["equipped"]
        and items[3]["armor"]["damage"] == 0
        and items[4]["two_handed"]
        and not items[4]["equipped"]
    ):
        raise RuntimeError(f"shield equipment or block changed on turn {turn}")


def check_mask(initial, continued):
    """The seventh protected breath consumes the last charge and leaves the hood on."""
    for state, active in [(initial, True), (continued, False)]:
        (mask,) = (i for i in state["item_instances"] if i["id"] == "mask_gas")
        resistance = 16 if active else 1
        if not (
            state["elapsed_moves"] == (600 if active else 700)
            and mask["equipped"]
            and mask["tool_charges"] == int(active)
            and mask["gas_mask"] == {"active": active, "absorbed": 90 if active else 0}
            and state["environmental_protection"]
            == {"mouth": resistance, "eyes": resistance + 10}
            and state["field_exposure"]["fd_fungal_haze"] == int(not active)
            and "fungal_infection" not in state
        ):
            raise RuntimeError("gas mask protection or filter exhaustion changed")


def check_fungus(initial, continued):
    """Check the first infection transition and both physical doses across a reload."""
    before = {i["id"]: i for i in initial["item_instances"]}
    after = {i["id"]: i for i in continued["item_instances"]}
    for name, count in (("antifungal", 5), ("fungicide", 400)):
        if not (
            before[name]["instance"] == after[name]["instance"]
            and before[name]["food"]["portions"] == count
            and after[name]["food"]["portions"] == count - 1
        ):
            raise RuntimeError(f"{name} changed its pack or used the wrong dose")
    ant, zombie = initial["monsters"]
    (spores,) = initial["tactics"]["native_modifiers"]
    if not (
        initial["fungal_infection"] == {"intensity": 2, "seconds": 3602}
        and initial["exposure"]["fungal_penalty"] == 10
        and spores["id"] == "spores"
        and spores["part"] == "torso"
        and spores["remaining_moves"] == 54_000 - initial["elapsed_moves"]
        and ant["id"] == "mon_ant_fungus"
        and ant["hp"] == 17
        and zombie["id"] == "mon_zombie_fungus"
        and 0 < zombie["hp"] < 60
        and "fungal_infection" not in continued
        and not continued["exposure"].get("fungal_penalty")
        and not continued["tactics"].get("native_modifiers")
        and sum(m["id"] == "mon_spore" for m in continued["monsters"]) == 4
        and continued["needs"]["stimulant"] == -7
        and continued["needs"]["effect_symptoms"]["health_target"] == -7
        and continued["training"]["morale"] == -15
    ):
        raise RuntimeError("fungal stage, field exposure or fungicide effects changed")


def check_coolers(initial, continued):
    """Switch fridges on a truck where two freezers share the same battery."""
    truck = continued["vehicles"][0]
    ages = [
        hold["food"][str(hold["items"][0])]["age_seconds"] for hold in truck["holds"]
    ]
    if not (
        initial["vehicle"]["cooler"] == 8
        and initial["vehicles"][0]["cooling_parts"] == [2, 10]
        and truck["cooling_parts"] == [8, 10]
        and truck["battery_j"] == 100_000 - 105 - 301 * 75
        and ages[1] == ages[2] >= ages[0] > ages[3] > ages[4] == 0
    ):
        raise RuntimeError(
            "individual cooler switches changed the wrong cargo or power draw"
        )


def check_double_decker(initial, continued):
    """The stairs of the bus lead up over open air and back to the same square."""
    for report, z in [(initial, 1), (continued, 0)]:
        if report["bn_import"]["current_position"] != [-6, -6, z]:
            raise RuntimeError("the vehicle stairs led to a wrong square")
        lower, upper = report["vehicles"]
        if not (
            len(lower["parts"]) == len(upper["parts"]) == 16
            and lower["origin"] == upper["origin"]
            and lower["facing"] == upper["facing"]
            and lower["zone"] != upper["zone"]
            and upper["systems"]["deck"]["base"] == lower["id"]
            and [len(hold["items"]) for hold in upper["holds"]] == [1] + [0] * 6
        ):
            raise RuntimeError("the decks of the bus or their cargo changed")
    if (initial["elapsed_moves"], continued["elapsed_moves"]) != (100, 200):
        raise RuntimeError("the vehicle stairs changed their cost")


def check_follower(initial, continued):
    """Follow a webbed NPC through a failed escape and the first successful step."""
    follower, guard = initial["npcs"]
    after = continued["npcs"][0]
    if not (
        follower["webbed"] == 3
        and follower["moves"] == 40
        and follower["position"] == {"x": 49, "y": 60}
        and guard["web_walker"]
        and "webbed" not in guard
        and "webbed" not in after
        and after["position"] == {"x": 50, "y": 60}
    ):
        raise RuntimeError("the webbed follower or immune guard changed")


def check_fitted(initial, continued):
    """Use the object ids to distinguish the copies even at identical map offsets."""
    hoodies = []
    for report, z, size in [(initial, -1, "undersize"), (continued, 0, "oversize")]:
        (hoodie,) = [it for it in report["item_instances"] if it["id"] == "hoodie"]
        fit = hoodie["armor"]["alterations"]
        if not (
            report["bn_import"]["current_position"] == [2400, 2400, z]
            and fit["fitted"]
            and fit["size"] == size
        ):
            raise RuntimeError("the active floor lost its own garment size")
        hoodies.append(hoodie["instance"])
    (pants,) = continued["npc_items"]
    if not (
        len(set(hoodies + [pants["instance"]])) == 3
        and pants["npc"] == continued["npcs"][0]["id"]
        and pants["id"] == "pants_cargo"
        and pants["alterations"] == {"fitted": True, "reinforced": False}
    ):
        raise RuntimeError("fitted clothing changed owner or identity")


def check_tailor(initial, continued):
    """Keep the same garment while the tailor fits it and then reduces the size."""
    for report, result, encumbrance in [
        (initial, "refitted", 12),
        (continued, "downsized", 6),
    ]:
        hoodie = next(i for i in report["item_instances"] if i["instance"] == 14)
        if not (
            hoodie["id"] == "hoodie"
            and hoodie["equipped"]
            and hoodie["armor"]["encumbrance"] == encumbrance
            and report["work_report"]["repair"]["outcome"] == result
        ):
            raise RuntimeError(f"hoodie was not {result}")


def check_mounted_travel(initial, continued):
    """Eddie's cow and the fitted tack have one identity on both maps."""
    before = None
    for state, zone in [(initial, "frontier/1/0"), (continued, "valley")]:
        pets = state["mission_pets"]
        ridden = [m for m in state["monsters"] if m.get("ridden")]
        if not (
            state["active_zone"] == zone
            and len(pets) == len(ridden) == 1
            and pets[0]["name"] == "Daisy"
            and pets[0]["id"] == ridden[0]["id"] == "mon_cow"
            and pets[0]["hp"] == ridden[0]["hp"]
            and [pets[0]["at"][key] for key in ("x", "y")] == state["player"]
            and ridden[0]["position"] == state["player"]
            and ridden[0]["saddled"]
            and ridden[0]["animal_care"]["removable"]
        ):
            raise RuntimeError(f"lost the mounted quest animal in {zone}")
        cow = ridden[0]
        care = cow["animal_care"]
        identity = (
            cow["combat_status"]["origin"],
            cow["hp"],
            care["tack_id"],
            care["weight_mg"],
        )
        if (
            identity[0][0] != "valley"
            or identity[2] is None
            or before not in (None, identity)
        ):
            raise RuntimeError("animal origin, health, saddle or weight changed")
        before = identity


def check_pet_push(name, initial, continued):
    """Push from an open menu and check the original square again after the attempt."""
    before = initial["monsters"][0]
    after = continued["monsters"][0]
    x, y = initial["player"]
    drone = name == "push_drone"
    blocked = name in {"push_wall", "push_occupied"}
    offset = 1 if blocked else 2
    if not (
        initial["mobility"]["can_push"]
        and continued["mobility"]["can_push"] == blocked
        and initial["elapsed_moves"] == 0
        and continued["elapsed_moves"] == 30
        and continued["player"] == initial["player"]
        and before["name"] == after["name"] == ("Scout" if drone else "Cedar")
        and before["hp"] == after["hp"] == (8 if drone else 20)
        and before["position"] == [x + 1, y + int(drone)]
        and after["position"] == [x + offset, y + (offset if drone else 0)]
        and before.get("leash") == after.get("leash")
        and "move_debt_hundredths" not in before
        and after.get("move_debt_hundredths", 0) == (0 if blocked else 7000)
    ):
        raise RuntimeError(
            f"{name} changed the target, direction, leash or movement costs"
        )
    if name == "push_tied" and not (
        after["leash"]["tied"] and after["leash"]["native_rope"]
    ):
        raise RuntimeError("pushing the tied dog lost its original rope")
    if name == "push_occupied":
        other = continued["monsters"][1]
        if other["hp"] != 21 or other["position"] != [x + 2, y]:
            raise RuntimeError("a push displaced the other dog")


def check_pet_stash_activity(name, initial, continued):
    """The BN queue must survive a checkpoint with its exact remaining balance."""
    cancel = name == "pet_cancel"
    spill = name == "pet_spill"
    task = initial["movement"]["pet_stash_activity"]
    rows = [(i["kind"], i["quantity"], i["moves"]) for i in task["items"]]
    expected = [("rock", 1, 112), ("9mm", 7, 101), ("rope_6", 1, 118)]
    if not (
        initial["mobility"]["stash_activity"]
        and task["at"] == [2406, 2405, 0]
        and task["credit"] == (-8 if cancel else -20)
        and task["remaining_moves"] == (331 if cancel else 219)
        and task["waiting_seconds"] == (4 if cancel else 6 if spill else 5)
        and rows == (expected if cancel else expected[1:])
        and initial["elapsed_moves"] == (100 if name == "pet_pending" else 0)
        and continued["elapsed_moves"] == (0 if cancel else 200 if spill else 300)
        and "pet_stash_activity" not in continued["movement"]
    ):
        raise RuntimeError(f"{name} lost the pending transfer or charged it twice")
    dog = continued["monsters"][0]
    contents = dog["bag"]["contents"]
    bag = [(i["kind"], i["count"]) for i in contents]
    floor = [i for i in continued["item_instances"] if i["position"] == dog["position"]]
    if spill:
        if bag != [("rock", 1)] * 12 or {
            i["id"]: i.get("pack_charges", i["count"]) for i in floor
        } != {"rock": 1, "9mm": 7, "rope_6": 1}:
            raise RuntimeError(
                "a full bag lost cargo instead of dropping it at the pet"
            )
    elif floor or bag != ([] if cancel else [(kind, n) for kind, n, _ in expected]):
        raise RuntimeError(
            f"{name} changed the transfer order or stored cancelled items"
        )
    ammo = next(
        i
        for i in continued["item_instances"]
        if i["id"] == "9mm" and i["position"] is None
    )
    if ammo["pack_charges"] != (50 if cancel else 43):
        raise RuntimeError(f"{name} lost ammunition while splitting a pack")


def check_pet_stacks(name, initial, continued):
    """Validate the live quantities and the physical contents after a split."""
    limited = name == "pet_limited"
    menu = initial["mobility"]
    preview = menu["stash_preview"]
    offered = menu["stash_items"]
    selection = menu["stash"]
    kinds = {i["instance"]: i["id"] for i in initial["item_instances"]}

    def stacks(items):
        return {kinds[i["id"]]: i["count"] for i in items}

    expected = {"bandages": 2, "rope_6" if limited else "9mm": 1}
    if not (
        initial["elapsed_moves"] == 0
        and stacks(selection["selected"]) == expected
        and selection["cursor"] == offered[1]["id"]
        and selection["typing"] == (not limited)
        and stacks(offered)["bandages"] == 3
        and stacks(preview["accepted"]) == ({"bandages": 2} if limited else expected)
        and stacks(preview["skipped"]) == ({"rope_6": 1} if limited else {})
    ):
        raise RuntimeError(f"{name} lost the cursor or the selected quantities")
    bag = continued["monsters"][0]["bag"]
    stored = {i["kind"]: i["count"] for i in bag["contents"] if "stored" in i["slot"]}
    if not (
        bag["native_bag"]
        and bag["kind"] == "fanny"
        and stored
        == ({"bandages": 2} if limited else {"bandages": 2, "9mm": 12, "rock": 1})
        and bag["volume_ml"] == (2806 if limited else 366)
        and continued["elapsed_moves"] == (102 if limited else 317)
        and "mobility" not in continued
    ):
        raise RuntimeError(f"{name} lost or duplicated part of a stack")
    if limited and (preview["volume_ml"], preview["weight_mg"], preview["moves"]) != (
        56,
        140000,
        102,
    ):
        raise RuntimeError("an item exceeding the available space changed the preview")


def check_stair_push(name, initial, continued):
    """Offset stairs ask first. Aligned stairs go directly to the adjacent square."""
    aligned = name == "mount_aligned"
    stairs = initial["stairs"]
    plan = stairs["bypass" if aligned else "push"]["up"]
    offset = 0 if aligned else 1
    animals = {m["id"]: m for m in continued["monsters"]}
    dog, zombie = animals["mon_dog"], animals["mon_zombie"]
    if not (
        initial["elapsed_moves"] == 0
        and stairs["up"] == aligned
        and stairs.get("mounted_moves") == (20 if aligned else None)
        and ("push" if aligned else "bypass") not in stairs
        and "confirm" not in stairs
        and plan["blocker"] == "mon_zombie"
        and plan["from"] == initial["bn_import"]["current_position"] == [2405, 2405, 0]
        and plan["landing"] == [2405 + offset, 2405, 1]
        and plan["to"] != plan["landing"]
        and plan["moves"] == 20
        and plan["elapsed_moves"] == continued["elapsed_moves"] == 14
        and continued["bn_import"]["current_position"] == plan["to"]
        and dog["name"] == "Pip"
        and dog["ridden"]
        and dog["saddled"]
        and dog["position"] == continued["player"]
        and zombie["hp"] == 10
        and zombie["position"] == [initial["player"][0] + offset, initial["player"][1]]
        and "confirm" not in continued["stairs"]
    ):
        raise RuntimeError(
            "the rider missed the confirmed exit or displaced the hostile"
        )


def check_mounted_floors(name, initial, continued):
    """Only a capable mount may change floors. Neither path spends moves."""
    block = {"mount_horse_block": "stairs", "mount_dog_block": "ladder"}.get(name)
    kind = {"mount_horse_block": "mon_horse", "mount_ladder": "mon_bee"}.get(
        name, "mon_dog"
    )
    for report, z in [(initial, int(block is None)), (continued, 0)]:
        (animal,) = report["monsters"]
        stairs = report["stairs"]
        if not (
            report["elapsed_moves"] == 0
            and report["bn_import"]["current_position"] == [2405, 2405, z]
            and animal["id"] == kind
            and animal["name"] == "Pip"
            and animal["hp"] == 20
            and animal["position"] == report["player"]
            and animal["ridden"]
            and animal["saddled"]
            and animal["animal_care"]["removable"]
            and report["movement"]["mount"]["saddled"]
            and stairs["down"] == (z == 1)
            and stairs["up"] == (not z and not block)
        ):
            raise RuntimeError(f"{name} changed the rider, saddle, time or floor")
        if block:
            if stairs["mount_block"] != {"up": block} or "mounted_moves" in stairs:
                raise RuntimeError(f"{name} lost the reason to dismount")
        elif (
            stairs["mounted_moves"] != 0
            or "mount_block" in stairs
            or stairs["animals_staying"]
        ):
            raise RuntimeError(f"{name} treated the mount as a pet left behind")


def check_milk_use(name, initial, continued, replay, slot):
    before, after = initial["monsters"][0], continued["monsters"][0]
    x, y = continued["player"]
    intensity, left, dy = {
        "milk_drink": (0, 4, 0),
        "milk_pour": (1, 3, 1),
        "milk_spill": (2, 0, 0),
    }[name]
    # The report lists fields under the player. Walk onto the selected
    # square from the resumed checkpoint to check a non-default direction.
    there = (
        replay(["--load", slot], "s", slot.with_suffix(".step")) if dy else continued
    )
    if not (
        before["livestock"]["charges"] == 5
        and before["leash"]["tied"] == (name != "milk_pour")
        and after["livestock"]["charges"] == left
        and "animal_work" not in continued["movement"]
        and not after["leash"]["tied"]
        and all(
            i["id"] not in ("bottle_plastic", "milk_raw")
            for i in continued["item_instances"]
        )
        and there["player"] == [x, y + dy]
        and there["fields"].get("fd_milk", 0) == intensity
        and (not dy or "fd_milk" not in continued["fields"])
        and continued["elapsed_moves"] == 12000 + (250 if name == "milk_drink" else 100)
    ):
        raise RuntimeError(f"{name} lost the milk spill, transfer cost or tether")


def check_hydraulics(name, initial, continued):
    x, y = continued["player"]
    hits = continued["combat_report"]["attacks"]
    first = hits[0]
    trail = first.get("trajectory")
    collision = name == "mech_collision"
    creatures = continued["monsters"][1:]
    impact = 296 if collision else 188
    if not (
        trail
        and initial["monsters"][1]["hp"] == 444
        and initial["movement"]["mech"]["charges"] == 69999
        and first["attacker"] == {"monster": "mon_mech_lifter"}
        and first["defender"] == {"monster": "mon_zombie_hulk"}
        and trail["aim"] is None
        and trail["origin"] == trail["landing"] == {"x": x + 1, "y": y}
        and trail["path"] == [{"x": x + 2, "y": y}]
        and len(hits) == len(creatures) == (2 if collision else 1)
        and all(
            m["position"] == [x + i, y]
            and initial["monsters"][i]["hp"] - m["hp"] == impact
            and attack["damage"]
            == [{"kind": "bash", "raw": impact + 4, "blocked": 4, "dealt": impact}]
            for i, (m, attack) in enumerate(zip(creatures, hits), 1)
        )
        and initial["movement"]["mech"]["charges"]
        - continued["movement"]["mech"]["charges"]
        == 5
    ):
        raise RuntimeError(f"{name} changed the impact, landing or hydraulic cost")


def check_monster_shots(name, initial, continued):
    x, y = continued["player"]
    aim = {"x": x, "y": y}
    horse = {"monster": "mon_horse"}
    hulk = {"monster": "mon_zombie_hulk"}
    states = [initial, continued] if name == "horse_acid" else [continued]
    for i, report in enumerate(states):
        (hit,) = report["combat_report"]["attacks"]
        trail = hit["trajectory"]
        expected = {"x": x, "y": y + 3} if i else {"x": x + 3, "y": y}
        if not (
            hit["source"] == "projectile"
            and hit["aimed_mount"] == "mon_horse"
            and trail["origin"] == expected
            and trail["aim"] == aim
            and trail["path"][-1] == trail["landing"]
            and all(
                max(abs(a["x"] - b["x"]), abs(a["y"] - b["y"])) == 1
                for a, b in zip([expected, *trail["path"]], trail["path"])
            )
        ):
            raise RuntimeError(f"{name} has an invalid shot path")
        loss = sum(d["dealt"] for d in hit["damage"])
        if name == "horse_bile":
            if not (
                hit["defender"] == horse
                and not loss
                and report["fields"]["fd_bile"] == 1
                and len(trail["path"]) == 3
                and trail["landing"] == aim
            ):
                raise RuntimeError("bile did not spray past the intervening creature")
        elif name == "horse_sap":
            middle = report["monsters"][1]
            if not (
                hit["attacker"] == {"monster": "mon_biollante"}
                and hit["defender"] == hulk
                and hit["result"] == "hit"
                and trail["path"] == [{"x": x + 2, "y": y}, {"x": x + 1, "y": y}]
                and middle["position"] == [x + 1, y]
                and 480 - middle["hp"] == loss == 1
                and middle["sap_moves"] == 100 * loss
                and report["monsters"][2]["hp"] == 480
                and "sap_moves" not in report["monsters"][2]
                and report["monsters"][3]["special_cooldowns"]["spit_sap"] == 400
            ):
                raise RuntimeError(
                    "a spitter missed an interception, coating or cooldown"
                )
        else:
            offsets = (
                [(2, 0), (1, -1), (0, -1), (-1, -2)],
                [(0, 2), (1, 1), (1, 0)],
            )[i]
            if not (
                hit["attacker"] == {"monster": "mon_slug_giant"}
                and hit["defender"] == horse
                and hit["result"] == "miss"
                and not hit["damage"]
                and hit["dodge_roll"] >= hit["attack_roll"]
                and trail["path"] == [{"x": x + dx, "y": y + dy} for dx, dy in offsets]
                and report["fields"].get("fd_acid", 0) == (0, 2)[i]
            ):
                raise RuntimeError(
                    "acid miss changed course, hit its target or lost the splash"
                )
        if not (
            report["monsters"][0]["hp"] == 90
            and "sap_moves" not in report["monsters"][0]
            and all(
                p["max_hp"] == p["hp"] for p in report["injuries"]["parts"].values()
            )
        ):
            raise RuntimeError(f"{name} damaged the wrong defender")


def check_robot_cards(name, initial, continued):
    """A swipe costs one card and 100 moves. A missing card changes nothing."""
    robot = initial["monsters"][0]
    if not (
        initial["elapsed_moves"] == 100
        and initial["inventory"].get("id_industrial") == 1
        and robot["robot"] == {"friendly": True, "pet_seconds": 1, "paid_seconds": None}
        and robot["attitude"] == "friend"
    ):
        raise RuntimeError(f"{name} spent the wrong card or time")
    if name == "mech_card":
        mech = continued["movement"].get("mech") or {}
        if not (
            continued["movement"]["mode"] == "ride"
            and mech.get("charges") == 90001
            and continued["monsters"][0]["robot"]["pet_seconds"] == 1
        ):
            raise RuntimeError("a carded mech did not accept its battery and pilot")
        return
    hauler = initial["monsters"][1]
    moved = continued["monsters"][0]
    if not (
        hauler["id"] == "mon_haulerbot"
        and hauler["robot"]
        == {"friendly": False, "pet_seconds": None, "paid_seconds": None}
        and moved["following"]
        and moved["position"][0] < robot["position"][0]
    ):
        raise RuntimeError("the cleaner bot did not follow or the hauler woke up")


def check_grocery(name, initial, continued):
    """Payments take no time. On expiry only the bag contents drop."""
    before = initial["monsters"][0]["robot"]
    after = continued["monsters"][0]["robot"]
    if name == "grocery_pay":
        if not (
            initial["elapsed_moves"] == continued["elapsed_moves"] == 0
            and before == {"friendly": True, "pet_seconds": 300, "paid_seconds": 300}
            and after
            == {
                "friendly": True,
                "pet_seconds": 300 + 168 * 60,
                "paid_seconds": 300 + 168 * 60,
            }
            and continued["inventory"].get("cash_card") == 2
        ):
            raise RuntimeError("grocery bot payment changed time or the wrong amount")
        return
    bot = continued["monsters"][0]
    dropped = {
        i["id"]: i["position"]
        for i in continued["item_instances"]
        if i["id"] in ("hammer", "rock", "backpack")
    }
    if not (
        before == {"friendly": True, "pet_seconds": 600, "paid_seconds": 30}
        and after == {"friendly": False, "pet_seconds": None, "paid_seconds": None}
        and dropped.get("hammer") == dropped.get("rock") == bot["position"][:2]
        and dropped.get("backpack") != bot["position"][:2]
    ):
        raise RuntimeError("an expired grocery bot kept its friendship or bag")


def check_robot_shutdown(initial, continued):
    """Each robot becomes its item. Ammo, bag and leash land where BN puts them."""
    x, y = initial["player"]

    def at(report, kind):
        # The survivor's own worn backpack has no position.
        return [
            i["position"]
            for i in report["item_instances"]
            if i["id"] == kind and i["position"]
        ]

    if not (
        initial["elapsed_moves"] == 100
        and [m["id"] for m in initial["monsters"]] == ["mon_hazmatbot"]
        and at(initial, "bot_turret_light") == [[x + 1, y]]
        and at(initial, "9mmfmj") == [[x + 1, y]]
        and initial["kills"] == 0
    ):
        raise RuntimeError("the turret did not become its item with its ammo")
    if not (
        continued["elapsed_moves"] == 100 + 100 + 200 + 200
        and continued["monsters"] == []
        and at(continued, "bot_hazmatbot") == [[x, y + 1]]
        and at(continued, "rock") == [[x, y]]
        and at(continued, "backpack") == [[x, y]]
        and continued["inventory"].get("rope_6") == 1
        and continued["kills"] == 0
    ):
        raise RuntimeError("the cleaner bot dropped its gear on the wrong squares")


def check_offspring(name, initial, continued):
    """Identify a surviving sibling by origin even if it moves during the hit."""

    def family(report):
        actors = report["monsters"]
        rows = {
            tuple(m["combat_status"]["origin"]): (m["id"], m["hp"], m["base_speed"])
            for m in actors
        }
        if len(rows) != len(actors) or not all(m["offspring"] for m in actors):
            raise RuntimeError(f"{name} lost a new spawn id")
        return rows

    first, last = family(initial), family(continued)
    if initial["kills"] != 1 or continued["kills"] != (
        1 if name == "split_truce" else 2
    ):
        raise RuntimeError(f"{name} counted a birth as a kill")
    if name == "split_truce":
        if not (
            len(first) == 2
            and first == last
            and all(
                m["attitude"] == "friend" and m["temporary_friendship_moves"] == 27
                for m in initial["monsters"]
            )
            and all(
                m["attitude"] == "attack" and "temporary_friendship_moves" not in m
                for m in continued["monsters"]
            )
        ):
            raise RuntimeError("the siblings disagreed on their inherited deadline")
        return
    if name == "split_blob":

        def scraps(report):
            return {
                i["instance"]
                for i in report["item_instances"]
                if i["id"] == "slime_scrap" and i["position"] == [54, 53]
            }

        if not (
            sorted(first.values()) == [("mon_blob", 6, 58), ("mon_blob", 58, 58)]
            and sorted(last.values())
            == [
                ("mon_blob", 58, 58),
                ("mon_blob_small", 24, 24),
                ("mon_blob_small", 24, 24),
            ]
            and len(first.items() & last.items()) == 1
            and not continued["tactics"]["corpses"]
            and len(scraps(initial)) == 1
            and len(scraps(continued)) == 2
            and scraps(initial) < scraps(continued)
        ):
            raise RuntimeError("second split changed a sibling, mass or slime scrap")
        return
    roach = name == "roach_nest"
    child = ("mon_giant_cockroach_nymph", 10, 50) if roach else ("mon_halfworm", 20, 80)

    def bodies(report):
        return sorted(c["monster"] for c in report["tactics"]["corpses"])

    parent = ["mon_pregnant_giant_cockroach"] if roach else []
    if not (
        list(first.values()) == [child] * (3 if roach else 2)
        and len(last) == len(first) - 1
        and last.items() < first.items()
        and bodies(initial) == parent
        and bodies(continued) == sorted([*parent, child[0]])
    ):
        raise RuntimeError(f"{name} changed a body or replaced a sibling")


def check_wave_rules(name, initial, continued):
    """See the rules of wave 1 before the save and after the reload."""
    if name == "bile_burst":
        # The kill and the wait cost the same clock that ends both conditions.
        sticky = [report["tactics"]["conditions"] for report in (initial, continued)]
        ok = (
            sticky[0].keys() == sticky[1].keys() == {"blinded", "glowing"}
            and all(left == sticky[0][k] - 100 for k, left in sticky[1].items())
            # The dazed zombie, speed 70, works off its delay during the blow.
            and [m.get("move_debt_hundredths") for m in initial["monsters"]]
            == [25000 - 70 * initial["elapsed_moves"], None]
            and [m["hp"] for m in continued["monsters"]] == [80, 80]
            and initial["fields"] == {"fd_bile": 2}
        )
    elif name == "spell_vines":
        health = [report["monsters"][0]["hp"] for report in (initial, continued)]
        (held,) = continued["powers"]["magic"]["affected"]
        ok = health == [67, 67] and held["effects"][0]["spell"] == "druid_veggrasp"
    elif name == "strange_gas":
        # The gas thins out while the survivor waits a minute in it.
        ok = (
            initial["fields"] == {"fd_relax_gas": 3}
            and continued["fields"].get("fd_relax_gas", 0) < 3
            and "Unsupported field types were omitted."
            not in initial["bn_import"]["warnings"]
        )
    else:
        skin = [part["wetness"] for part in initial["exposure"]["parts"]]
        ok = initial["weather"]["id"] == "snowstorm" and max(skin) == 79
    if not ok:
        raise RuntimeError(f"{name} did not follow the rules of wave 1")


def check_burst(name, initial, continued):
    """Measure who was hit from where, and that a reload repeats no blast."""
    x, y = initial["player"]

    def crowd(report):
        return [
            (m["id"], m["position"][0] - x, m["position"][1] - y, m["hp"])
            for m in report["monsters"]
        ]

    def wounds(report):
        return {name: p["hp"] for name, p in report["injuries"]["parts"].items()}

    if name == "burning_zombie":
        (first,), (last,) = initial["monsters"], continued["monsters"]
        if not (
            first["burning_moves"] == 300
            and 80 - 20 <= first["hp"] <= 80 - 10
            and "burning_moves" not in last
            and 15 <= first["hp"] - last["hp"] <= 30
            and first["position"] == last["position"]
            and continued["kills"] == 0
        ):
            raise RuntimeError(
                "the fire needs two ticks before the save and three after"
            )
        return
    if not (
        initial["kills"] == continued["kills"] == 1
        and not initial["tactics"]["corpses"]
        and "flame_deaths" not in continued
    ):
        raise RuntimeError(f"{name} left a body, or credited a second death")
    if name in ("fuel_spark", "fuel_fire"):
        lit = name == "fuel_fire"
        outcome = "exploded" if lit else "ignited"
        burned = [part for part, hp in wounds(initial).items() if hp < 84]
        if not (
            initial["flame_deaths"]
            == [{"monster": "mon_gas_zombie", "outcome": outcome}]
            and not initial["monsters"]
            and initial["fields"] == ({"fd_fire": 3} if lit else {})
            and bool(burned) == lit
        ):
            raise RuntimeError(f"{name} spread the wrong fire")
        return
    blasts = [
        a for a in initial["combat_report"]["attacks"] if a.get("source") == "blast"
    ]
    parts = [a["part"] for a in blasts if a["defender"] == "player"]
    if name == "blast_chain":
        if not (
            crowd(initial)
            == crowd(continued)
            == [("mon_zombie_soldier", 2, 0, 62), ("mon_zombie", 6, 0, 65)]
            and all(a["attacker"] == {"monster": "mon_hazmatbot"} for a in blasts)
            and len(parts) == 12
            and all(parts.count(part) == 2 for part in wounds(initial))
            and wounds(initial) == wounds(continued)
        ):
            raise RuntimeError("the second robot did not add its own blast")
        return
    ground = {i["id"] for i in initial["item_instances"] if i["position"]}
    if not (
        crowd(initial) == [("mon_zombie", 1, -2, 55)]
        # The other rubble of the wall depends on the seed.
        and {"broken_uafv_xm246e1", "nail", "splinter"} <= ground
        and len(parts) == 6
        and continued["player"] == [x + 1, y - 1]
    ):
        raise RuntimeError(
            "the tank did not open the wall in front of the zombie: "
            f"{crowd(initial)}, {sorted(ground)}, {len(parts)} parts"
        )


def check_death(name, initial, continued):
    """Check the fatal strike before collecting the loot or entering a field."""
    corpses = initial["tactics"]["corpses"]
    x, y = initial["player"]
    if not (
        initial["kills"] == continued["kills"] == 1
        and not initial["monsters"]
        and not continued["monsters"]
        and continued["player"] == [x + 1, y]
        and len(corpses) == int(name == "acid_remains")
        and len(continued["tactics"]["corpses"]) == len(corpses)
    ):
        raise RuntimeError(f"{name} lost a kill or misclassified the body")
    if name == "acid_remains":
        if not (
            corpses[0]["monster"] == "mon_zombie_acidic"
            and corpses[0]["position"] == {"x": x + 1, "y": y}
            and not initial["fields"]
            and continued["fields"] == {"fd_acid": 3}
            and {part["part"] for part in continued["corrosion"]}
            == {"foot_l", "foot_r"}
        ):
            raise RuntimeError("the acid pool, corpse and foot exposure disagree")
    elif name == "smoke_burst":
        if not (
            initial["fields"] == continued["fields"] == {"fd_smoke": 3}
            and initial["field_exposure"] == {"fd_smoke": 3}
        ):
            raise RuntimeError("smoke did not reach the survivor and the impact tile")
    else:
        ground = [it for it in initial["item_instances"] if it["position"]]
        (wreck,) = [it for it in ground if it["id"] == "broken_secubot"]
        loads = [it for it in ground if it["id"] == "stanag30"]
        if not (
            len(ground) == 4
            and all(it["position"] == [x + 1, y] for it in ground)
            and "robot" not in wreck
            and wreck["wreck_damage"] == 218
            and sorted((it["ammo"], it["rounds"]) for it in loads)
            == [("556", 1), ("556", 30), ("556", 30)]
            and continued["manual_pickup"]
            and continued["item_instances"] == initial["item_instances"]
        ):
            raise RuntimeError("walking over the wreck changed it or its magazines")


def check_salvage(continued, replay, check_reload, origin, resumed):
    """Take the magazines, then try the 100 kg wreck with full and with free hands.

    It is below four times the capacity, but too bulky for a pack in either mode.
    """
    items = continued["item_instances"]
    (wreck,) = [it for it in items if it["id"] == "broken_secubot"]
    (hammer,) = [it for it in items if it["id"] == "hammer_sledge"]
    loads = [it for it in items if it["id"] == "stanag30"]
    take = "".join(f",{it['instance']}." for it in loads)
    lift = f",{wreck['instance']}."
    # Free both hands before lifting the wreck in either mode.
    pickup = take + f";{hammer['instance']}*1." + lift
    lifted = dict(wreck, position=None, equipped=True)
    for name, start, keys, expected in (
        ("hands_full", ["--load", resumed], take + lift, wreck),
        ("safe", ["--load", resumed], pickup, lifted),
        (
            "overloaded",
            [*origin, "--manual-pickup", "--dangerous-pickups"],
            BASIC + "dd" + pickup,
            lifted,
        ),
    ):
        slot = resumed.with_name(f"{name}.json")
        result = replay(start, keys, slot)
        after = {it["instance"]: it for it in result["item_instances"]}
        if not (
            after[wreck["instance"]] == expected
            and all(after[it["instance"]] == dict(it, position=None) for it in loads)
        ):
            raise RuntimeError(f"{name} pickup changed the wreck or loaded magazines")
        check_reload(slot, slot.with_suffix(".reloaded"), result)


def check_pulse(name, initial, continued):
    """Compare a saved fuse or the final second of the imported truce."""
    (before,) = initial["monsters"]
    if name == "pulse_expiry":
        (after,) = continued["monsters"]
        if not (
            before["attitude"] == "friend"
            and before["temporary_friendship_moves"] == 100
            and not before["robot"]["friendly"]
            and before["gun_attacks"][0]["aimed"] == 0
            and after["attitude"] == "attack"
            and "temporary_friendship_moves" not in after
            and after["gun_attacks"][0]["aimed"] == 800
            and after["robot_ammo"] == {"9mmfmj": 1}
            and continued["elapsed_moves"] == 200
        ):
            raise RuntimeError("the expired ally did not start aiming at the survivor")
        return

    emp = name == "pulse_emp"
    tool = "grenade_emp_act" if emp else "scrambler_act"
    x, y = initial["player"]
    (bomb,) = initial["active_explosives"]
    if not (
        bomb["item_id"] == tool
        and bomb["detonate_at"] == 400
        and bomb["position"] == {"x": x, "y": y - 1}
        and bomb["stats"]["radius"] == 4
        and initial["powers"]["power_j"] == 50_000
        and initial["elapsed_moves"] == (381 if emp else 383)
        and before["attitude"] == "attack"
        and before["hp"] == 15
        and before["robot_ammo"] == {"9mmfmj": 17}
        and tool not in initial["inventory"]
        and tool not in {i["id"] for i in continued["item_instances"]}
        and not continued["active_explosives"]
        and continued["elapsed_moves"] == initial["elapsed_moves"] + 100
        and continued["kills"] == 0
    ):
        raise RuntimeError(f"{name} lost the armed tool's timing or its target")
    if emp:
        ground = {i["id"]: i for i in continued["item_instances"] if i["position"]}
        if not (
            not continued["monsters"]
            and continued["powers"]["power_j"] == 7000
            and ground.keys() == {"bot_turret_light", "9mmfmj"}
            and all(i["position"] == [x + 1, y] for i in ground.values())
            and ground["bot_turret_light"]["robot"] == {"damage": 2001}
            and ground["9mmfmj"]["pack_charges"] == 17
        ):
            raise RuntimeError("EMP did not recover the damaged turret and its ammo")
    else:
        (after,) = continued["monsters"]
        if not (
            after["attitude"] == "friend"
            and after["temporary_friendship_moves"] == 1817
            and after["robot"] == before["robot"]
            and after["robot_ammo"] == before["robot_ammo"]
            and after["hp"] == before["hp"]
            and continued["powers"]["power_j"] == 50_000
        ):
            raise RuntimeError("scrambling changed health, ownership, ammo or power")


def check_turret(name, initial, continued):
    """Read the targeting clock from one save and every shot from its continuation."""
    hostile = name == "turret_hostile"
    screened = name == "turret_screen"
    before, *targets = initial["monsters"]
    after, *survivors = continued["monsters"]
    rounds = 1 if hostile else 4
    (gun,) = before["gun_attacks"]
    if not (
        initial["combat_report"] is None
        and gun["aimed"] == (0 if screened else 800)
        and gun["cooldown"] == (0 if screened else 100)
        and before.get("move_debt_hundredths", 0) == (0 if screened else 10000)
        and gun["shots"] == (1 if hostile else 90)
        and before["robot_ammo"] == {"9mmfmj": gun["shots"]}
        and after["robot_ammo"] == ({} if hostile else {"9mmfmj": 86})
        and after["move_debt_hundredths"] == 5000
        and continued["elapsed_moves"] == (600 if screened else 300)
    ):
        raise RuntimeError(f"{name} failed to resume aiming and pay for the burst")
    hits = continued["combat_report"]["attacks"]
    if not (
        len(hits) == rounds
        and all(
            hit["trajectory"]["gun"]
            == {"attack": "gun", "weapon": "ksub2000_turret_fake", "ammo": "9mmfmj"}
            and hit["defender"]
            == ("player" if hostile else {"monster": "mon_zombie_hulk"})
            and hit["damage"][0]["dealt"] == 31
            for hit in hits
        )
    ):
        raise RuntimeError(f"{name} lost a projectile or hit the wrong target")
    if not hostile and (targets[0]["hp"], survivors[0]["hp"]) != (480, 356):
        raise RuntimeError(f"{name} hulk took damage before the line was clear")


def check_robot_deployment(name, initial, continued):
    """Reopen the actual item selection and check the resulting robot and ammo."""
    x, y = initial["player"]
    (robot,) = continued["monsters"]
    if name == "bot_drone":
        if not (
            initial["inventory"].get("bot_grenade_hack") == 1
            and "robot_deployment" not in initial
            and robot["id"] == "mon_grenade_hack"
            and robot["position"] == [x + 1, y]
            and robot["robot_payload"] == {"grenade": 1}
            and robot["robot"]["friendly"]
            and "bot_grenade_hack" not in continued["inventory"]
            and continued["elapsed_moves"] == 60
        ):
            raise RuntimeError("automatic deployment lost the drone or its payload")
        return
    choice = initial["robot_deployment"]
    (bot,) = [it for it in initial["item_instances"] if it["instance"] == choice["id"]]
    if not (
        bot["position"] == [x + 1, y]
        and initial["elapsed_moves"] == 100
        and continued["elapsed_moves"] == 200
        and not initial["monsters"]
        and robot["robot"]["friendly"]
        and robot["hp"] == choice["plan"]["hp"]
        and robot["id"] == choice["plan"]["monster"]
        and all(i["instance"] != choice["id"] for i in continued["item_instances"])
    ):
        raise RuntimeError("the saved direction prompt activated the wrong robot")
    if name == "bot_hauler":
        if not (
            bot["robot"] == {"friendly": True, "label": "Bolt"}
            and robot["name"] == "Bolt"
            and robot["robot"]["pet_seconds"] == 1
            and robot["position"] == [x, y + 1]
            and robot["hp"] == 120
        ):
            raise RuntimeError("the hauler lost its name, health or pet mark")
    else:
        stacks = [
            (i["position"], i["pack_charges"])
            for i in continued["item_instances"]
            if i["id"] == "9mmfmj"
        ]
        if not (
            bot["robot"] == {"damage": 2001}
            and choice["plan"]["skill"] == 12
            and robot["robot"]["pet_seconds"] is None
            and robot["hp"] == 14
            and robot["position"] == [x + 1, y]
            and robot["robot_ammo"] == {"9mmfmj": 80}
            and stacks == [([x + 1, y], 90)]
        ):
            raise RuntimeError("the turret used the wrong damage or ammunition")


def check_robot_reload(initial, continued):
    """Reload fills the turret from carried rounds. Unload returns every round."""

    def rounds(report):
        return sorted(
            i["pack_charges"]
            for i in report["item_instances"]
            if i["id"] == "9mmfmj" and i["position"] is None
        )

    (turret,) = initial["monsters"]
    full = {
        "moves": 100,
        "slots": [
            {
                "slot": "9mmfmj",
                "capacity": 90,
                "loaded": 90,
                "shown": "9mmfmj",
                "ammo": [{"id": "9mmfmj", "count": 90}],
                "carried": [{"id": "9mmfmj", "count": 30}],
            }
        ],
    }
    if not (
        initial["elapsed_moves"] == 100
        and turret["robot"]
        == {"friendly": True, "pet_seconds": None, "paid_seconds": None}
        and turret["robot_ammo"] == {"9mmfmj": 90}
        and initial["mobility"]["robot_reload"] == full
        and rounds(initial) == [30]
    ):
        raise RuntimeError("the turret did not load the 50 missing rounds")
    (turret,) = continued["monsters"]
    if not (
        continued["elapsed_moves"] == 200
        and turret["robot_ammo"] == {}
        and rounds(continued) == [30, 90]
    ):
        raise RuntimeError("the turret did not unload every round")


def check_companions(name, initial, continued):
    """Check both the committed activity and the cursor saved just before it finishes."""
    actor = continued["monsters"][0]
    if name in ("milk", "shear"):
        job = initial["movement"]["animal_work"]
        if not (
            initial["monsters"][0]["leash"]["tied"]
            and 0 < job["remaining_moves"] < job["total_moves"]
            and "animal_work" not in continued["movement"]
            and not actor["leash"]["tied"]
        ):
            raise RuntimeError(f"{name} lost work or kept a temporary tie")
        items = continued["item_instances"]
        if name == "milk":
            first, second = [i for i in items if i["id"] == "bottle_plastic"]
            if not (
                job["vessel"] == second["instance"]
                and first["contents"] is None
                and second["contents"]["id"] == "milk_raw"
                and second["contents"]["charges"] == 2
                and actor["livestock"]["charges"] == 3
            ):
                raise RuntimeError("wrong bottle or milk lost during a partial fill")
        else:
            (tool,) = [i for i in items if i["id"] == "elec_shears"]
            if not (
                tool["instance"] == job["tool"]
                and tool["tool_charges"] == 50
                and actor["livestock"]["sheared_seconds"] > 0
                and sum(
                    i["count"]
                    for i in items
                    if i["id"] == "wool_staple" and i["position"] == continued["player"]
                )
                == 22
            ):
                raise RuntimeError("wrong tool or wool yield")
    elif name.startswith("mech"):
        old = initial["movement"]["mech"]
        if name == "mech":
            (loose,) = [
                i for i in continued["item_instances"] if i["id"] == old["battery"]
            ]
            if not (
                old["charges"] == loose["battery"]["charges"] == 89999
                and loose["instance"] == old["cell"]
                and loose["position"] == continued["player"]
                and actor["mech"]["cell"] is None
                and not actor["ridden"]
                and continued["equipment"]["ranged"] is None
            ):
                raise RuntimeError("mech exit duplicated a pack or weapon")
        elif not (
            old["mode"] == "AUTO"
            and old["charges"] == 149
            and actor["mech"]["charges"] == 49
            and actor["mech"]["cell"] == old["cell"]
            and continued["equipment"]["ranged"]["rounds"] == 0
        ):
            raise RuntimeError("saved AUTO burst used the wrong number of shots")
    else:
        for report, target, mount in (
            (initial, "player", 0),
            (continued, {"monster": "mon_horse"}, 1),
        ):
            (hit,) = report["combat_report"]["attacks"]
            if not (
                report["movement"]["rider_hit_denominator"] == 2
                and hit["aimed_mount"] == "mon_horse"
                and hit["defender"] == target
                and hit["result"] == "hit"
                and hit.get("source", "melee") == "melee"
                and sum(d["dealt"] for d in hit["damage"]) == mount
                and all(
                    p["max_hp"] == p["hp"] for p in report["injuries"]["parts"].values()
                )
                and report["monsters"][0]["hp"] == 90 - mount
            ):
                raise RuntimeError(f"{name} changed the target or damage at {target}")


def check_mounted_combat(name, initial, continued):
    """Save with the combat log open. A rider attacks in place and dodges at −4."""
    mounted = name != "foot_guard"
    strike = name == "mount_strike"
    for turn, report in enumerate([initial, continued], 1):
        (attack,) = report["combat_report"]["attacks"]
        movement = report["movement"]
        enemy = report["monsters"][-1]
        if not (
            report["bn_import"]["current_position"] == [2405, 2405, 0]
            and enemy["position"] == [report["player"][0] + 1, report["player"][1]]
            and ("mount" in movement) == mounted
            and "mount_dodge_change" not in movement
        ):
            raise RuntimeError(f"{name} moved the combatants or changed riding status")
        if mounted:
            horse = report["monsters"][0]
            mount = movement["mount"]
            if not (
                horse["position"] == report["player"]
                and horse["name"] == "Willow"
                and horse["hp"] == 90
                and horse["ridden"]
                and horse["saddled"]
                and horse["animal_care"]["removable"]
                and mount["dodge_penalty"] == 4
                and mount["combat_mount"] == (not strike)
                and "east" not in mount["refused_directions"]
                and not movement["mount_refusal"]
            ):
                raise RuntimeError(f"{name} changed the horse or refused an attack")
        if strike:
            if not (
                report["elapsed_moves"] == 68 * turn
                and attack["attacker"] == "player"
                and attack["defender"] == {"monster": "mon_zombie"}
                and enemy["hp"] == (67 if turn == 1 else 45)
                and sum(d["dealt"] for d in attack["damage"])
                == (13 if turn == 1 else 22)
            ):
                raise RuntimeError("a mounted strike changed target, damage or cost")
        elif not (
            report["elapsed_moves"] == 100
            and attack["attacker"] == {"monster": "mon_zombie_armored"}
            and attack["defender"] == "player"
            and attack["attack_roll"] == 35
            and attack["dodge_roll"] == (20 if mounted else 40)
            and attack["result"] == ("hit" if mounted else "dodge")
            and sum(d["dealt"] for d in attack["damage"]) == (11 if mounted else 0)
        ):
            raise RuntimeError(f"{name} changed the rider's dodge roll or damage")


def check_mounted_threats(name, initial, continued):
    """Check the live saddle and rider on both sides of the checkpoint."""
    trained = name == "mount_trained"
    bareback = name == "mount_spooked"
    first = initial["movement"]
    second = continued["movement"]
    mount = first["mount"]
    before, after = initial["monsters"][0], continued["monsters"][0]
    if not (
        before["id"] == after["id"] == "mon_horse"
        and before["name"] == after["name"] == "Willow"
        and before["hp"] == after["hp"] == 90
        and before["saddled"] == after["saddled"] == (not bareback)
        and before["animal_care"]["removable"]
        == after["animal_care"]["removable"]
        == (not bareback)
        and before["animal_care"]["tame"]
        and after["animal_care"]["tame"]
        and before["position"] == initial["player"]
        and before["ridden"]
        and before["combat_mount"]
        == after["combat_mount"]
        == mount["combat_mount"]
        == trained
        and mount["training_level"] == int(trained)
        and ("east" in mount["refused_directions"]) == (not trained)
        and round(mount["max_spook_chance"], 2)
        == (5.90 if bareback else 0 if trained else 1.40)
        and first["mount_refusal"] == (name == "mount_refusal")
        and not second["mount_refusal"]
    ):
        raise RuntimeError(f"{name} changed mount identity, equipment or fear")
    if bareback:
        fall = second["mount_fall"]
        if not (
            initial["elapsed_moves"] == 500
            and "mount" not in second
            and not after["ridden"]
            and fall["from"] == before["position"] == after["position"]
            and fall["to"] == continued["player"] != fall["from"]
            and fall["moves"] == 250
            and fall["foot"]
            and fall["body_part"] == "leg_r"
            and fall["damage"] == 17
            and initial["injuries"]["parts"]["leg_r"]["hp"] == 84
            and continued["injuries"]["parts"]["leg_r"]["hp"] == 67
            and continued["elapsed_moves"] == 850
        ):
            raise RuntimeError("the fall did not separate the rider and horse")
    elif not (
        (trained or initial["elapsed_moves"] == 7)
        and initial["bn_import"]["current_position"]
        == [2406 if trained else 2405, 2405, 0]
        and continued["bn_import"]["current_position"]
        == [2405 if trained else 2404, 2405, 0]
        and continued["player"] == after["position"]
        and after["ridden"]
        and second["mount"]["saddled"]
        and second["mount"]["training_level"] == int(trained)
    ):
        raise RuntimeError(
            f"{name} changed rider position after approaching or retreating"
        )


def check_horse_border(initial, continued):
    """The same horse and physical saddle take one step back across the seam."""
    for state, zone, x in [
        (initial, "bn/2400/2352/0", 2400),
        (continued, "valley", 2399),
    ]:
        (horse,) = state["monsters"]
        care = horse["animal_care"]
        if not (
            state["active_zone"] == zone
            and state["bn_import"]["current_position"] == [x, 2405, 0]
            and state["movement"]["mode"] == "ride"
            and horse["id"] == "mon_horse"
            and horse["combat_status"]["origin"] == ["valley", 0]
            and horse["position"] == state["player"]
            and horse["hp"] == 42
            and horse["ridden"]
            and horse["saddled"]
            and care["tack_id"] == 2
            and care["weight_mg"] == initial["monsters"][0]["animal_care"]["weight_mg"]
            and all(i["instance"] != care["tack_id"] for i in state["item_instances"])
        ):
            raise RuntimeError(f"lost the imported horse or its saddle in {zone}")
    if continued["elapsed_moves"] - initial["elapsed_moves"] != 12:
        raise RuntimeError("the return did not cost one mounted step")


def check_bike_border(initial, continued):
    """Brake across the boundary, then reverse with the same passenger and cargo."""
    for state, zone, x, speed, charge in [
        (initial, "bn/2400/2352/-1", 2401, 2, 234_000),
        (continued, "valley", 2398, -1, 231_000),
    ]:
        (bike,) = state["vehicles"]
        (rider,) = state["npcs"]
        basket = bike["holds"][0]
        if not (
            state["active_zone"] == bike["zone"] == rider["zone"] == zone
            and state["bn_import"]["current_position"] == [x, 2406, -1]
            and state["boarded_vehicle"] == bike["id"] == 1
            and bike["identity"]["name"] == "Dawn"
            and bike["engine_on"]
            and bike["speed"] == speed
            and bike["battery_j"] == charge
            and bike["origin"] == {"x": state["player"][0], "y": state["player"][1]}
            and state["passengers"] == [rider["id"]] == [1]
            and rider["name"] == "River"
            and rider["position"]
            == {"x": state["player"][0], "y": state["player"][1] + 1}
            and bike["cargo"] == basket["items"] == [1]
            and bike["cargo_parts"] == [basket["part"]] == [5]
            and all(i["instance"] != 1 for i in state["item_instances"])
        ):
            raise RuntimeError(f"bicycle, passenger, charge or cargo changed in {zone}")
    if continued["elapsed_moves"] - initial["elapsed_moves"] != 400:
        raise RuntimeError("expected one brake and a three-square reverse crossing")


def check_cables(initial, continued):
    """Charge the cell from both bikes, then return the same cable at the far end."""
    (link,) = initial["vehicle_cables"]
    before = {item["id"]: item for item in initial["item_instances"]}
    after = {item["id"]: item for item in continued["item_instances"]}
    menu = initial["vehicle"]
    cell = "light_battery_cell"
    cable = "jumper_cable_heavy"
    if not (
        link["a"] == 1
        and link["b"] == menu["selected"] == 2
        and link["cable"] == cable
        and cable not in before
        and menu["input"] == "charge"
        and menu["amount"] == 40
        and [v["battery_j"] for v in initial["vehicles"]] == [250_000, 30_000]
        and [v["network_charge_j"] for v in initial["vehicles"]] == [280_000, 280_000]
        and before[cell]["battery"]["charges"] == 0
        and after[cell]["instance"] == before[cell]["instance"]
        and after[cell]["battery"]["charges"] == 40
        and [v["battery_j"] for v in continued["vehicles"]] == [240_000, 0]
        and [v["network_charge_j"] for v in continued["vehicles"]] == [240_000, 0]
        and not continued["vehicle_cables"]
        and continued["vehicle_report"]["produced"] == 1
        and after[cable]["instance"] == link["item"]
        and after[cable]["position"] is None
    ):
        raise RuntimeError("vehicle network charge or recovered cable changed")


def check_tank_milk(initial, continued):
    """Move milk after a blackout and resume just before blending both batches."""
    menu = initial["vehicle"]
    (option,) = menu["tank_options"]
    before = {item["id"]: item for item in initial["item_instances"]}
    after = {item["id"]: item for item in continued["item_instances"]}
    bottle = before["bottle_plastic"]
    north, south = initial["vehicles"]
    source, target = (v["parts"][1] for v in (north, south))
    final_source, mix = (v["parts"][1] for v in continued["vehicles"])
    # Both 30 W tanks pass the first 601-second check while refrigerated.
    # Before the second check the northern 1 kJ battery runs out.
    cold = 601 * 744 // 3600
    age = bottle["food"]["age_seconds"]
    draw, pour = initial["vehicle_report"], continued["vehicle_report"]
    if not (
        menu["selected"] == 2
        and menu["amount"] == option["available"] == 2
        and draw["tank"] == {"part": 1, "item": bottle["instance"], "drain": True}
        and pour["tank"] == {"part": 1, "item": bottle["instance"], "drain": False}
        and draw["transferred"] == pour["transferred"] == 2
        and draw["moves"] == 100
        and pour["moves"] == 1000
        and not option["drain"]
        and option["item"] == bottle["instance"] == after["bottle_plastic"]["instance"]
        and bottle["contents"]["id"] == option["liquid"] == "milk"
        and bottle["contents"]["charges"] == 2
        and after["bottle_plastic"]["contents"] is None
        and before["hose"]["instance"] == after["hose"]["instance"]
        and north["battery_j"] == 0
        and not north.get("cooling_parts")
        and south["cooling_parts"] == [1]
        and south["battery_j"] == 100_000 - 661 * 30
        and menu["tanks"][0]["temperature"]["temperature_c"] == 2
        and continued["vehicle"]["tanks"][0]["temperature"]["temperature_c"] == 18
        and source == final_source
        and source["charges"] == 10
        and target["charges"] == 12
        and mix["charges"] == 14
        and source["liquid"]["last_rot_check"]
        == target["liquid"]["last_rot_check"]
        == 7_905_600 + 2 * 601
        and source["liquid"]["rot_seconds"] == 90 + cold + 601
        and target["liquid"]["rot_seconds"] == 90 + 2 * cold
        and age == source["liquid"]["rot_seconds"] + 1
        and mix["liquid"]["rot_seconds"]
        == (12 * target["liquid"]["rot_seconds"] + 2 * age) // 14
        and continued["vehicles"][1]["battery_j"] == south["battery_j"] - 10 * 30
    ):
        raise RuntimeError("vehicle tank cooling, bottle transfer or milk age changed")


def check_tank_water(initial, continued):
    """Each receiving stack keeps its poison when topped up after a reload."""
    menu = initial["vehicle"]
    option = menu["tank_options"][menu["index"]]
    before = {i["instance"]: i for i in initial["item_instances"]}
    after = {i["instance"]: i for i in continued["item_instances"]}
    source = option["item"]
    (target,) = (
        k for k, i in before.items() if i["id"] == "jug_plastic" and k != source
    )
    (hose,) = (k for k, i in before.items() if i["id"] == "hose")
    pour, draw = before[source]["contents"], before[target]["contents"]
    filled = after[target]["contents"]
    tank, mix = (state["vehicles"][0]["parts"][1] for state in (initial, continued))
    report = continued["vehicle_report"]
    if not (
        initial["elapsed_moves"] == 0
        and menu["amount"] == option["available"] == pour["charges"] == 8
        and option["part"] == 1
        and not option["drain"]
        and before[source]["id"]
        == after[source]["id"]
        == after[target]["id"]
        == "jug_plastic"
        and after[hose]["id"] == "hose"
        and after[hose]["position"] is None
        and option["liquid"] == pour["id"] == draw["id"] == filled["id"] == "water"
        and pour["poison"] == 4
        and after[source]["contents"] is None
        and draw["charges"] == 2
        and filled["charges"] == 5
        and draw["instance"] == filled["instance"]
        and draw["poison"] == filled["poison"] == 2
        and tank["fuel"] == mix["fuel"] == "water"
        and tank["charges"] == 12
        and mix["charges"] == 17
        and tank["liquid"]["poison"] == mix["liquid"]["poison"] == 1
        and report["tank"] == {"part": 1, "item": target, "drain": True}
        and report["transferred"] == 3
        and report["moves"] == 200
        and continued["elapsed_moves"] == 1200
    ):
        raise RuntimeError("tank or jug lost water, poison or identity during transfer")


def check_seats(initial, continued, driving):
    """A saved driver can brake. Sitting at the same controls conveys no rights."""
    (bike,) = initial["vehicles"]
    (after,) = continued["vehicles"]
    boarding = initial["bn_import"]["world"]["boarding"]
    if not (
        initial["elapsed_moves"] == 0
        and initial["boarded_vehicle"] == bike["id"] == 1
        and initial["passengers"] == [initial["npcs"][0]["id"]] == [1]
        and boarding["controlling"] is driving
        and boarding["passengers"] == {"2": 6}
        and initial.get("passenger_only", False) is not driving
        and bike["engine_on"] is driving
        and bike["speed"] == (3 if driving else 0)
        and bike["cargo"] == after["cargo"] == [1]
        and bike["battery_j"] == 250_000
    ):
        raise RuntimeError("saved seat assignments, controls or motion changed")
    if driving:
        if not (
            continued["boarded_vehicle"] == 1
            and continued["passengers"] == [1]
            and after["speed"] == 1
            and after["battery_j"] == bike["battery_j"]
            and continued["bn_import"]["current_position"] == [2406, 2406, 0]
            and continued["npcs"][0]["position"]
            == {"x": continued["player"][0], "y": continued["player"][1] + 1}
        ):
            raise RuntimeError(
                "braking changed the wrong vehicle or lost its passenger"
            )
    elif not (
        continued["boarded_vehicle"] is None
        and not continued["passengers"]
        and "passenger_only" not in continued
        and not after["engine_on"]
        and after["speed"] == 0
        and after["battery_j"] == bike["battery_j"]
    ):
        raise RuntimeError("a passenger failed to leave the stationary vehicle")


def check_airborne(initial, continued):
    """A save from the air stays there, and its pilot lands and stops."""
    (craft,) = initial["vehicles"]
    (after,) = continued["vehicles"]
    if not (
        initial["elapsed_moves"] == 0
        and initial["boarded_vehicle"] == craft["id"] == 1
        and initial["bn_import"]["current_position"][2] == 2
        and craft["engine_on"]
        and craft["speed"] == 2
        and continued["bn_import"]["current_position"][2] == 0
        and continued["boarded_vehicle"] == 1
        and not after["engine_on"]
        and after["speed"] == 0
        and after["battery_j"] < craft["battery_j"]
        and all(part["hp"] > 0 for part in after["parts"])
    ):
        raise RuntimeError("the imported helicopter fell or did not land")


def check_farm_lesson(initial, continued):
    """The first job pays for tuition. The second grants credit after class."""
    partial = initial["mission_lessons"]["1"]
    graduate = continued["mission_lessons"]["1"]
    teacher = continued["npcs"][0]
    if not (
        initial["bn_import"]["current_position"]
        == continued["bn_import"]["current_position"]
        == [2399, 2400, 0]
        and partial["mission"] == "MISSION_REACH_FARM_HOUSE"
        and partial["skill"] == graduate["skill"] == "speech"
        and partial["teacher"] == 5
        and partial["worked"] == 3000
        and partial["xp"] == initial["training"]["experience"] == 0
        and partial["finished_at"] is None
        and initial["npcs"][0]["credit"] == 0
        and initial["npcs"][0]["other_quests"][0]["status"] == "active"
        and graduate["worked"] == graduate["required"] == 5500
        and graduate["finished_at"] == initial["elapsed_moves"] + 2500
        and graduate["xp"] == continued["training"]["experience"] == 100
        and continued["training"]["skills"]["speech"] == 1
        and continued["community_report"]["completed"] == "MISSION_ISHERWOOD_BARRY_1"
        and teacher["credit"] == 20000
        and teacher["faction"] == "solo_Guide"
        and teacher["quest"]["status"]
        == teacher["other_quests"][0]["status"]
        == "completed"
        and continued["reputation"]["no_faction"]
        == {"likes": 5, "respect": 5, "power": 6}
        and continued["reputation"]["solo_Guide"]
        == {"likes": 0, "respect": 0, "power": 1}
        and "volunteer_opinions" not in continued
    ):
        raise RuntimeError("farm lesson, second payment or faction changed on reload")


def check_style_lesson(initial, continued):
    """Finish karate after removing BN, preserving the active stance and manual."""
    before, after = (frame["mission_lessons"]["1"] for frame in (initial, continued))
    if not (
        before["style"] == after["style"] == "style_karate"
        # The cold slows the survivor during the first fifteen minutes.
        and before["worked"] == 83760
        and before["last_rate"] == 78
        and before["finished_at"] is None
        and after["worked"] == after["required"] == 180000
        and after["finished_at"] == continued["elapsed_moves"] == 213600
        and after["xp"] == 0
        and "style_karate" not in initial["tactics"]["styles"]
        and "style_karate" in continued["tactics"]["styles"]
        and initial["tactics"]["style"] == continued["tactics"]["style"] == "style_judo"
        and initial["inventory"]["manual_karate"]
        == continued["inventory"]["manual_karate"]
        == 1
        and initial["training"]["experience"]
        == continued["training"]["experience"]
        == 88
        and [row["id"] for row in continued["community"]["teachable_styles"]]
        == ["style_wingchun", "style_aikido"]
        and initial["npcs"][0]["credit"] == continued["npcs"][0]["credit"] == 0
    ):
        raise RuntimeError(
            "style lesson, stance, instructor or inventory changed on reload"
        )


def check_saved_lesson(initial, continued, *, paused):
    """Preserve original exercise while finishing only the remaining work."""
    source = initial["bn_import"]["lesson"]
    pending = initial["mission_lessons"]["1"]
    done = continued["mission_lessons"]["1"]
    if not (
        source == continued["bn_import"]["lesson"]
        and source["teacher"] == 6
        and source["paused"] is paused
        and source["remaining"] == (21 if paused else 6681)
        and initial["elapsed_moves"] == (0 if paused else 3000)
        and "mission" not in pending
        and pending["skill"] == done["skill"] == "speech"
        and pending["worked"] == (8479 if paused else 4819)
        and pending["xp"] == 0
        and done["worked"] == source["total"] == 8500
        and done["finished_at"]
        == continued["elapsed_moves"]
        == (100 if paused else 6700)
        and done["xp"] == 200
        and initial["training"]["practice"]["speech"] == 73
        and continued["training"]["practice"]["speech"] == 273
        and initial["npcs"][0]["credit"] == continued["npcs"][0]["credit"] == 5000
        and continued["npcs"][0]["quest"]["native_uid"] == 2
        and continued["npcs"][0]["quest"]["status"] == "active"
        and not continued["community_report"].get("completed")
        and continued["inventory"]["vacutainer"]
        == continued["inventory"]["usb_drive"]
        == 1
    ):
        raise RuntimeError("imported class, original exercise or active job changed")


def check_book_practice(name, initial, continued, resumed):
    """Choose a duration before a checkpoint and read its physical book after loading."""
    timed = name == "book_timed"
    state = json.loads(resumed.read_bytes())["game"]["state"]["world"]
    lessons = state["community"]["events"]["spell_training"]["books"]
    (session,) = lessons["sessions"]
    record = session["record"]
    work = sum(p["units"] * p["turns"] for p in record["periods"])
    menu = initial["powers_menu"]
    spell = "magic_missile"
    skill = "spellcraft"
    powers = continued["powers"]
    training = continued["training"]
    gained = powers["magic"]["progress"][spell]["xp"] - 4880
    if not (
        initial["elapsed_moves"] == 0
        and menu["spell"] == spell
        and menu["progress"]["xp"] == 4880
        and menu["can_read"]
        and menu["duration"] == ("one_hour" if timed else "until_level")
        and (menu["moves"] == 360_000 if timed else "moves" not in menu)
        and record["end"] == "Finished"
        and session["duration"] == menu["duration"]
        and record["elapsed"] == powers["report"]["moves"] == continued["elapsed_moves"]
        and (
            work == 360_000 and continued["elapsed_moves"] >= 360_000
            if timed
            else 0 < continued["elapsed_moves"] < 180_000
        )
        and powers["report"]["complete"]
        and set(powers["magic"]["known"]) == {spell}
        and powers["report"]["experience"] == gained
        and (gained > 1 if timed else gained == 1)
        and training["experience"] == (0 if timed else 1)
        and training.get("disabled_training", []) == ([skill] if timed else [])
        and any(
            i["instance"] == menu["book"] and i["id"] == "wizard_beginner"
            for i in continued["item_instances"]
        )
    ):
        raise RuntimeError(
            f"{name} changed the goal, the carried book, or the XP award"
        )


def check_spell_drill(name, initial, continued):
    """An existing spell pays out exercise once without relearning the class."""
    spell = "magic_missile"
    skill = "spellcraft"
    menu = initial["powers_menu"]
    source = initial["bn_import"]["spell_study"]
    course = source["practice"]
    before = initial["powers"]["magic"]["progress"][spell]["xp"]
    powers = continued["powers"]
    magic = powers["magic"]
    after = magic["progress"][spell]["xp"]
    levels = name in ("spell_level", "spell_disabled")
    dark = name == "spell_unlit"
    capped = name == "spell_capped"
    disabled = name == "spell_disabled"
    training = continued["training"]
    gained = after - before
    starting = 15 if capped else 0
    exercise = 0 if capped or disabled else course["earned"] + gained
    if not (
        initial["elapsed_moves"] == 0
        and initial["training"]["experience"] == starting
        and menu["resume"]
        and menu["can_read"] == (not dark)
        and menu["practice"] == course
        and menu["progress"]["xp"] == before
        and menu["skill"] == skill
        and levels == course["until_level"]
        and 0 <= gained <= 1
        and powers["report"]["experience"] == gained
        and powers["report"]["complete"] == (not dark)
        and set(magic["known"]) == {spell}
        and not magic.get("classes")
        and training["experience"] == starting + exercise
        and training["focus"] == (99 if exercise else 100)
        and training.get("disabled_training", []) == ([skill] if disabled else [])
    ):
        raise RuntimeError(f"{name} changed a prior spell, exercise or class")
    if levels:
        if not (
            before == 4880
            and after == 4881
            and course["earned"] == 19
            and not {"moves", "required", "remaining_work"}.intersection(menu)
            and 0 < continued["elapsed_moves"] < 1_000_000
            and training["practice"].get(skill, 0) == exercise
        ):
            raise RuntimeError(f"{name} used the work sentinel as a fixed duration")
    elif not (
        continued["elapsed_moves"] == 100
        and (
            (
                capped
                and before == 173_968
                and course["uncapped_xp"] == before
                and training["skills"][skill] == 2
                and training["practice"][skill] == 15
            )
            or (dark and before == after == 4531 and training["practice"][skill] == 31)
            or (
                name == "spell_timed"
                and before == 282
                and training["skills"][skill] == 1
                and training["practice"][skill] == 0
            )
        )
    ):
        raise RuntimeError(f"{name} missed the final turn or changed saved XP")


def check_spell_reading(name, initial, continued):
    """The whole original work is never charged again, even without a book."""
    menu = initial["powers_menu"]
    source = initial["bn_import"]["spell_study"]
    outdoors = name == "spell_reading"
    lit = outdoors or name == "spell_lamp"
    completed = name != "spell_dark"
    learned = {"magic_missile": 0, "create_rune_magus": 0, "crystallize_mana": 0}
    magic = continued["powers"]["magic"]
    if not (
        source
        == {
            "spell": "magic_missile",
            "required": 360_000,
            "remaining": 29 if outdoors else 100,
            "turns": 4337 if outdoors else 3599,
        }
        and not initial["powers"]["magic"]["known"]
        and menu["spell"] == source["spell"]
        and menu["resume"]
        and menu["remaining_work"] == source["remaining"]
        and menu["moves"] == 100
        and menu["can_read"] == lit
        and initial["elapsed_moves"] == 0
        and continued["elapsed_moves"] == 100
        and continued["powers"]["report"]["complete"] == completed
        and magic["known"] == (learned if completed else {})
        and magic.get("classes", []) == (["MAGUS"] if completed else [])
        and all(row["xp"] == 0 for row in magic["progress"].values())
    ):
        raise RuntimeError(f"{name} changed spell work, lighting or class grants")
    if name == "spell_lamp" and initial["senses"]["light"] != 20:
        raise RuntimeError("the uncovered lamp must illuminate the reader")
    if name == "spell_implant" and not (
        initial["powers"]["power_j"] == 12000
        and continued["powers"]["power_j"] == 11984
    ):
        raise RuntimeError("the flashlight must start before the final reading turn")


def check_spell_lesson(name, initial, continued):
    """Compare free completion, paid practice and a full two-hour syllabus."""
    start = initial["mission_lessons"]["1"]
    end = continued["mission_lessons"]["1"]
    magic = continued["powers"]["magic"]
    account = continued.get("training_accounts", {}).get("1")
    practice = name == "spell_practice"
    purchased = name == "spell_tuition"
    cost = 500 if practice else 1000 if purchased else 0
    if not (
        start["spell"] == end["spell"] == "magic_missile"
        and start["teacher"] == end["teacher"] == 5
        and start["xp"] == 0
        and start["finished_at"] is None
        and end["worked"] == end["required"] == start["required"]
        and end["finished_at"] == continued["elapsed_moves"]
        and initial["npcs"][0]["quest"] == continued["npcs"][0]["quest"]
        and continued["npcs"][0]["quest"]["native_uid"] == 2
        and continued["npcs"][0]["credit"] == 5000 - cost
        and magic["classes"] == ["MAGUS"]
        and (
            account is None
            if not cost
            else account["spent"] == cost and account["lessons"] == 1
        )
    ):
        raise RuntimeError(f"{name} changed teacher, class, payment or active job")
    if practice:
        offer = initial["community"]["private_training"]
        if not (
            start["student"] == 2
            and start["paused"]
            and start["worked"] == 329_979
            and offer["resume"]
            and offer["tuition"] == 500
            and initial["community"]["remaining_moves"] == 30_100
            and initial["bn_import"]["lesson"]["expert"] == 3
            and initial["powers"]["magic"]["progress"]["magic_missile"]["xp"] == 6632
            and end["xp"] == 3
            and end["finished_at"] == 30_200
            and magic["known"] == {"magic_missile": 2}
            and magic["progress"]["magic_missile"]["xp"] == 6635
        ):
            raise RuntimeError(
                "re-enrollment changed the multiplier or restored forgotten spells"
            )
        return
    spells = {"magic_missile": 0, "create_rune_magus": 0, "crystallize_mana": 0}
    if not (
        start["student"] is None
        and start["required"] == 720_000
        and start["worked"] == (30_000 if purchased else 719_979)
        and initial["elapsed_moves"] == (30_100 if purchased else 0)
        and not initial["powers"]["magic"]["known"]
        and end["new_spell"]
        and end["xp"] == 0
        and end["finished_at"] == (810_100 if purchased else 100)
        and magic["known"] == spells
        and {key: progress["xp"] for key, progress in magic["progress"].items()}
        == spells
    ):
        raise RuntimeError(f"{name} awarded the class at the wrong time or level")
    if not purchased and not (
        initial["community"]["learn_class"] == "MAGUS"
        and initial["bn_import"]["lesson"]["remaining"] == 21
        and initial["community"]["remaining_moves"] == 100
    ):
        raise RuntimeError("incorrect work or duration for the final turn")


def check_world(binary, data, directory, source, log=print):
    """Reopen both checkpoints without BN and compare continued play to direct play."""
    folder = directory / "demo"
    is_world = source.parent != folder
    name = source.parent.name if is_world else source.stem
    first, second, options = CASES[name]
    approval = ["--lua-mods", "bn"] if name == "hatch" else []
    origin = ["--import-bn-world" if is_world else "--import-bn", source, *options]
    slot = directory / f"{name}.json"

    def replay(start, keys, dest):
        result = subprocess.run(
            [
                binary,
                "--data-dir",
                data,
                *start,
                *approval,
                "--replay",
                keys,
                "--save",
                dest,
            ],
            cwd=directory,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            timeout=120,
        )
        if result.returncode:
            raise RuntimeError(
                f"{name} failed for {Path(start[1]).name} with {keys!r}: "
                f"{result.stderr.decode(errors='replace')}"
            )
        return json.loads(result.stdout)

    def check_reload(saved, output, expected):
        if replay(["--load", saved], "", output) != expected:
            raise RuntimeError(f"{saved.name} changed the report on reload")
        if output.read_bytes() != saved.read_bytes():
            raise RuntimeError(f"{saved.name} changed the checkpoint on reload")

    initial = replay(origin, first, slot)
    resumed = directory / f"{name}-resumed.json"
    direct = directory / f"{name}-direct.json"
    hidden = folder.rename(directory / "unavailable")
    try:
        check_reload(slot, resumed, initial)
        if approval:
            # A checkpoint identifies its mods but cannot approve running them.
            denied = subprocess.run(
                [
                    binary,
                    "--data-dir",
                    data,
                    "--load",
                    resumed,
                    "--replay",
                    second,
                    "--save",
                    resumed,
                ],
                cwd=directory,
                capture_output=True,
                stdin=subprocess.DEVNULL,
                timeout=120,
            )
            if denied.returncode != 1 or b"--lua-mods" not in denied.stderr:
                raise RuntimeError(f"{name} did not require explicit Lua approval")
            if (
                resumed.read_bytes() != slot.read_bytes()
                or resumed.with_suffix(".json.bak").exists()
            ):
                raise RuntimeError(f"{name} overwrote a slot without Lua approval")
        continued = replay(["--load", resumed], second, resumed)
        # Both play paths can write the same invalid checkpoint, for
        # example when the last action spawns a new monster.
        check_reload(resumed, directory / f"{name}-reloaded.json", continued)
    finally:
        hidden.rename(folder)
    if name == "puppies":
        young, pet = initial["monsters"]
        control, adult = continued["monsters"]
        if not (
            initial["elapsed_moves"] == 0
            and continued["elapsed_moves"] == 100
            and young["id"] == pet["id"] == control["id"] == "mon_dog_pup"
            and young["hp"] == pet["hp"] == control["hp"] == 3
            and adult["id"] == "mon_dog"
            and adult["hp"] == 11
            and adult["evolution"] == dict(upgrade_time=518, upgrades=False)
            and control["evolution"] == dict(upgrade_time=153, upgrades=True)
        ):
            raise RuntimeError(
                "the midnight pet growth or the friendly control changed"
            )
    if name == "followup":
        key = "npctalk_var_counter_refugee_center_refugee_happiness"
        npc = continued["npcs"][0]
        if not (
            initial["mission_variables"]["player"][key] == "5"
            and continued["mission_variables"]["player"][key] == "6"
            and initial["bn_import"]["missions"] == continued["bn_import"]["missions"]
            and npc["quest"]["native_uid"] == 7
            and npc["other_quests"][0]["id"] == "MISSION_REFUGEE_Uyen_3"
            and npc["other_quests"][0]["status"] == "active"
        ):
            raise RuntimeError("native hand-in or follow-up changed on resume")
    if name == "fitted":
        check_fitted(initial, continued)
    if name == "empty_pockets":
        initial_ids = {i["instance"] for i in initial["item_instances"]}
        gifts = [
            i for i in continued["item_instances"] if i["instance"] not in initial_ids
        ]
        if not (
            initial["load"]["storage_ml"] == 0
            and not any(
                i["position"] == initial["player"] for i in initial["item_instances"]
            )
            and initial["community"]["quest"]["status"] == "offered"
            and continued["npcs"][0]["quest"]["status"] == "active"
            and continued["community_report"]["received"] == 2
            and sorted(i["id"] for i in gifts) == ["usb_drive", "vacutainer"]
            and all(
                i["position"] == continued["player"] and not i["equipped"]
                for i in gifts
            )
        ):
            raise RuntimeError("overflowing medical supplies missed the floor")
    if name in ("book_level", "book_timed"):
        check_book_practice(name, initial, continued, resumed)
    if name in (
        "spell_timed",
        "spell_level",
        "spell_unlit",
        "spell_capped",
        "spell_disabled",
    ):
        check_spell_drill(name, initial, continued)
    if name in ("spell_reading", "spell_lamp", "spell_dark", "spell_implant"):
        check_spell_reading(name, initial, continued)
    if name in ("spell_lesson", "spell_practice", "spell_tuition"):
        check_spell_lesson(name, initial, continued)
    if name == "dave":
        before = initial["npcs"][0]
        after = continued["npcs"][0]
        topic = initial["community"]["dave"]
        if not (
            initial["elapsed_moves"] == 1200
            and before["quest"]["id"] == "MISSION_BEGGAR_2_BOX_LARGE"
            and before["quest"]["status"] == "completed"
            and len(before["completed"]) == 5
            and before["completed"] == after["completed"]
            and topic["topic"] == "TALK_REFUGEE_BEGGAR_2_JOIN"
            and [choice["key"] for choice in topic["responses"]] == ["3", "4"]
            and after["quest"]["id"] == "MISSION_BEGGAR_2_PERMISSION"
            and after["quest"]["status"] == "active"
            and after["quest"]["accepted_at"] == initial["elapsed_moves"]
            and continued["elapsed_moves"] == 1300
            and continued["mission_variables"]["player"][
                "npctalk_var_general_recruit_dave_happy"
            ]
            == "yes"
            and "npctalk_var_mission_Dave_Permission"
            not in continued["mission_variables"]["player"]
        ):
            raise RuntimeError("Dave's deliveries or rooftop offer changed on reload")
    if name == "reapply_lesson":
        offer = initial["community"]["private_training"]
        start = initial["mission_lessons"]["1"]
        done = continued["mission_lessons"]["1"]
        account = continued["training_accounts"]["1"]
        if not (
            offer["resume"]
            and offer["tuition"] == 4000
            and initial["community"]["selected_skill"] == start["skill"] == "speech"
            and initial["community"]["remaining_moves"] == 6700
            and start["paused"]
            and start["worked"] == 1819
            and initial["elapsed_moves"] == 0
            and initial["npcs"][0]["credit"] == 5000
            and account["spent"] == 4000
            and account["lessons"] == 1
            and continued["npcs"][0]["credit"] == 1000
            and continued["npcs"][0]["quest"] == initial["npcs"][0]["quest"]
            and done["finished_at"] == continued["elapsed_moves"] == 6800
            and done["xp"] == 200
            and done["worked"] == 8500
            and continued["training"]["practice"]["speech"] == 273
        ):
            raise RuntimeError(
                "a suspended lesson lost its subject, progress or payment"
            )
    if name == "speed_lesson":
        opening_lesson = initial["mission_lessons"]["1"]
        finished_lesson = continued["mission_lessons"]["1"]
        if not (
            initial["load"]["speed"] == initial["load"]["base_speed"] == 80
            and continued["load"]["speed"] == continued["load"]["base_speed"] == 80
            and opening_lesson["last_rate"] == finished_lesson["last_rate"] == 90
            and opening_lesson["worked"] == 4519
            and initial["elapsed_moves"] == 3000
            and finished_lesson["worked"] == 8500
            and finished_lesson["xp"] == 200
            and finished_lesson["finished_at"] == continued["elapsed_moves"] == 7500
            and continued["training"]["practice"]["speech"] == 273
            and continued["npcs"][0]["credit"] == 5000
        ):
            raise RuntimeError("saved base speed or lesson duration changed on reload")
    if name == "recover_lesson":
        start = initial["training"]
        end = continued["training"]
        earned = continued["mission_lessons"]["1"]
        if not (
            start["skills"]["speech"] == 1
            and start["practice"]["speech"] == 73
            and start["recovery"] == {"speech": 2}
            and initial["mission_lessons"]["1"]["worked"] == 8453
            and initial["elapsed_moves"] == 0
            and end["skills"]["speech"] == 2
            and end["practice"]["speech"] == 0
            and "recovery" not in end
            and end["experience"] - start["experience"] == earned["xp"] == 400
            and continued["elapsed_moves"] == earned["finished_at"] == 100
            and start["focus"] == end["focus"] == 31
            and continued["npcs"][0]["credit"] == 5000
            and continued["npcs"][0]["quest"]["native_uid"] == 2
        ):
            raise RuntimeError(
                "skill recovery changed the promotion or the original job"
            )
    if name in ("active_lesson", "paused_lesson"):
        check_saved_lesson(initial, continued, paused=name == "paused_lesson")
    if name == "style_lesson":
        check_style_lesson(initial, continued)
    if name == "farm_lesson":
        check_farm_lesson(initial, continued)
    if name == "doctor":
        offer = initial["community"]["quest"]
        npc = continued["npcs"][0]
        drives = {
            i["instance"]: i["position"]
            for i in continued["item_instances"]
            if i["id"] == "usb_drive"
        }
        (original,) = (
            i["instance"] for i in initial["item_instances"] if i["id"] == "usb_drive"
        )
        if not (
            offer["native_uid"] == 51
            and offer["followup_of"] == 7
            and offer["status"] == "offered"
            and initial["npcs"][0]["credit"] == 80000
            and npc["other_quests"][0]["status"] == "completed"
            and npc["credit"] == 330000
            and len(drives) == 2
            and original in drives
            and all(pos is None for pos in drives.values())
            and continued["inventory"]["usb_drive"] == 2
            and continued["inventory"]["vacutainer"] == 1
            and all(
                not i["equipped"] and i["position"] is None
                for i in continued["item_instances"]
                if i["id"] in ("usb_drive", "vacutainer")
            )
            and "software_blood_data" not in continued["inventory"]
            and initial["bn_import"]["missions"] == continued["bn_import"]["missions"]
        ):
            raise RuntimeError("the doctor's second assignment or payment changed")
    if name in {"city_dog", "city_mother", "city_center"}:
        offer = initial["community"]
        menu = continued["community"]
        mother = name == "city_mother"
        tile = [113 if name == "city_center" else 116, 100, 0]
        if not (
            offer["quest"]["status"] == "offered"
            and "city_target" not in offer
            and "mother_name" not in offer
            and "dog_whistle" not in initial["inventory"]
            and continued["elapsed_moves"] == 100
            and menu["quest"]["native_uid"] == 7
            and menu["quest"]["status"] == "active"
            and menu["city_target"] == tile
            and not continued["monsters"]
        ):
            raise RuntimeError(f"{name} revealed the wrong city or quest stage")
        if mother:
            if not (
                "dog_whistle" not in continued["inventory"]
                and menu["mother_name"] == "Mavis"
                and menu["native_objective"] == {"hunt": {"slain": 0, "total": 1}}
            ):
                raise RuntimeError("the named target changed after reloading the offer")
        elif not (
            menu["animal_target"] == tile
            and menu["native_objective"] == "animal"
            and "mother_name" not in menu
            and continued["inventory"]["dog_whistle"] == 1
        ):
            raise RuntimeError("the dog and the whistle belong to the rescue offer")
    if name == "wolves_road":
        start = initial["community"]
        accepted = continued["community"]
        if not (
            start["quest"]["status"] == "offered"
            and "animal_target" not in start
            and accepted["quest"]["status"] == "active"
            and accepted["quest"]["native_uid"] == 7
            and accepted["animal_target"] == [116, 100, 0]
            and accepted["native_objective"] == {"hunt": {"slain": 0, "total": 1}}
            and not continued["monsters"]
        ):
            raise RuntimeError("the forest hunt should only begin on acceptance")
    if name in {"cats_road", "cats_assigned", "cats_caged"}:
        # The new offer takes a turn to accept and another on each failed
        # attempt. Capture, a blocked square and release are free. After ten
        # minutes the cold slows the survivor: 25 steps back cost 125 each.
        elapsed, return_moves, (east, south), caught = {
            "cats_road": (31400, 100 * (300 + 10 + 1) + 25 * 25, (300, 10), (1, 0)),
            "cats_assigned": (26300, 100 * (300 + 11 + 1), (300, 11), (0, 1)),
            "cats_caged": (0, 100 * (273 + 10 + 1), (273, 10), None),
        }[name]
        (cat,) = continued["monsters"]

        def cage(state):
            (carrier,) = (
                i for i in state["item_instances"] if i["id"] == "chicken_cage"
            )
            return carrier

        full, empty = cage(initial), cage(continued)
        if not (
            initial["bn_import"]["current_position"] == [2410 + east, 2411 + south, 0]
            and initial["elapsed_moves"] == elapsed
            and initial.get("cat_report")
            == (
                None
                if name == "cats_caged"
                else {
                    "uid": 7,
                    "cage": 2,
                    "at": {
                        "x": initial["player"][0] + caught[0],
                        "y": initial["player"][1] + caught[1],
                    },
                    "one_in": 10,
                    "moves": 0,
                    "outcome": "captured",
                }
            )
            and len(initial["monsters"]) == (5 if name == "cats_road" else 0)
            and all(m["id"] == "mon_cat" for m in initial["monsters"])
            and full["instance"] == empty["instance"] == 2
            and full["caged_cat"] == {"id": "mon_cat", "native_uid": 7, "hp": 12}
            and full["weight_mg"] == 4250000
            and "caged_cat" not in empty
            and empty["weight_mg"] == 250000
            and continued["bn_import"]["current_position"] == [2410, 2411, 0]
            and continued["elapsed_moves"] == elapsed + return_moves
            and "cat_report" not in continued
            # Set down to the east, and at most one step away since then.
            and max(
                abs(cat["position"][0] - continued["player"][0] - 1),
                abs(cat["position"][1] - continued["player"][1]),
            )
            <= 1
            and cat["id"] == "mon_cat"
            and cat["hp"] == 12
            and continued["npcs"][0]["quest"]["native_uid"] == 7
            and continued["npcs"][0]["quest"]["status"] == "completed"
            and continued["kills"] == 0
            and continued["community_report"]["completed"]
            == "MISSION_ISHERWOOD_CLAIRE_3"
            and continued["inventory"]["isherwood_herbal_remedies"] == 1
        ):
            raise RuntimeError("the same cat and cage should return to Claire")
    if name == "dog_stairs":
        dogs = continued["monsters"]
        if not (
            initial["bn_import"]["current_position"] == [2405, 2405, 1]
            and initial["stairs"] == {"down": True, "up": False, "animals_staying": 0}
            and initial["elapsed_moves"] == 500
            and initial["monsters"] == []
            and continued["bn_import"]["current_position"] == [2405, 2405, 0]
            and continued["stairs"]["animals_staying"] == 2
            and continued["elapsed_moves"] == 700
            and [d["hp"] for d in dogs] == [10, 20]
            and all(
                d["id"] == "mon_dog" and d["docile"] and d["following"] for d in dogs
            )
            and continued["inventory"]["dog_whistle"] == 1
            and continued["community_report"]["completed"] == "MISSION_RESCUE_DOG"
            and continued["npcs"][0]["quest"]["native_uid"] == 7
        ):
            raise RuntimeError(
                "the rescue dog and the pet must stay downstairs and hear the whistle"
            )
    if name == "dog_waiting":
        before, after = initial["monsters"], continued["monsters"]
        if not (
            initial["stairs"]["animals_staying"]
            == continued["stairs"]["animals_staying"]
            == 2
            and [d["following"] for d in before] == [False, False]
            and all("docile" not in d for d in before)
            and [d["following"] for d in after] == [True, False]
            and [d["hp"] for d in after] == [20, 21]
            and [d["position"] for d in after] == [d["position"] for d in before]
            and all(d["docile"] for d in after)
            and continued["elapsed_moves"] == 200
        ):
            raise RuntimeError(
                "the two-turn wait should expire without untying the other dog"
            )
    if name == "dog_landing":
        for report, moves, quiet in [(initial, 100, False), (continued, 300, True)]:
            (dog,) = report["monsters"]
            x, y = report["player"]
            if not (
                report["bn_import"]["current_position"] == [2405, 2405, 1]
                and report["stairs"]["animals_staying"] == 1
                and report["elapsed_moves"] == moves
                and dog["id"] == "mon_dog"
                and dog["hp"] == 22
                and dog["position"] == [x - 1, y - 1]
                and dog["following"]
                and dog.get("docile", False) == quiet
            ):
                raise RuntimeError(
                    "the dog should step northwest off the landing exactly once"
                )
    if name == "dog_blocked":
        for report, moves in [(initial, 0), (continued, 100)]:
            if not (
                report["bn_import"]["current_position"] == [2405, 2405, 0]
                and report["stairs"] == {"down": False, "up": False}
                and report["elapsed_moves"] == moves
                and report["monsters"] == []
            ):
                raise RuntimeError(
                    "a dog sealed on the upper landing has nowhere to step aside"
                )
    if name in {"pet_train", "pet_lesson", "pet_bonded"}:
        preview = initial["mobility"]["training_preview"]
        result = continued["mobility"]["training_preview"]
        pet = continued["monsters"][0]
        bonded = name == "pet_bonded"
        left = 359000 if name == "pet_train" else 100
        if not (
            initial["mobility"]["train"]
            and preview["can_train"]
            and preview["well_fed"]
            and preview["bonded"] == bonded
            and preview["paused"] == (name != "pet_bonded")
            and preview["skill"] == "survival"
            and preview["min_skill"] == 3
            and preview["skill_level"] == (5 if bonded else 10)
            and preview["level"] == (2 if bonded else 0)
            and preview["max_hp"] == (43 if bonded else 30)
            and preview["remaining_moves"] == left
            and preview["waiting_seconds"] == left // 100
            and initial["elapsed_moves"] == (1000 if name == "pet_train" else 0)
            and preview["elapsed_moves"] == left
            # Minute-by-minute speed changes can extend a full lesson.
            and (
                continued["elapsed_moves"] >= 360000
                if name == "pet_train"
                else continued["elapsed_moves"] == 100
            )
            and result["remaining_moves"] is None
            and result["waiting_seconds"] == 0
            and not result["well_fed"]
            and not result["can_train"]
            and result["level"] == pet["training_level"] == (3 if bonded else 1)
            and result["max_hp"] == pet["max_hp"] == (51 if bonded else 36)
            and pet["hp"] == 30
            and pet["pet_bond"]["bond_level"] == (10 if bonded else 1)
        ):
            raise RuntimeError(f"{name} lost training progress, health or ownership")
    if name in {"pet_play", "pet_playing", "pet_paused"}:
        play = initial["mobility"]["play_preview"]
        after = continued["mobility"]["play_preview"]
        left = play["remaining_moves"]
        bonus = continued["training"]["pet_play_morale"]
        if not (
            initial["mobility"]["play"]
            and play["paused"] == (name != "pet_playing")
            and initial["elapsed_moves"] == (1000 if name == "pet_play" else 0)
            and (4000 <= left <= 11500 if name == "pet_play" else left == 4000)
            and play["waiting_seconds"] == left // 100
            and initial["training"]["pet_play_morale"] == 0
            and initial["monsters"][0]["pet_bond"]["bond_level"] == 1
            and continued["elapsed_moves"]
            == initial["elapsed_moves"] + play["min_elapsed_moves"]
            and after["remaining_moves"] is None
            and after["waiting_seconds"] == 0
            and 3 <= bonus <= 10
            and bonus == after["morale_bonus"]
        ):
            raise RuntimeError(
                "playing with the dog changed its timer or granted morale at the wrong time"
            )
    if name in {"pet_meal", "pet_fed", "pet_diet"}:
        selected = {"pet_meal": 4, "pet_fed": 3, "pet_diet": 2}[name]
        menu = initial["mobility"]
        feeding = menu["feeding"]
        result = continued["mobility"]["feeding"]
        refused = name == "pet_diet"
        retained = {"pet_meal": [2, 3], "pet_fed": [2, 4], "pet_diet": [2]}[name]
        if not (
            menu["feed"] == {"food": selected, "confirm": name == "pet_fed"}
            and feeding["food_ids"] == ([2] if refused else [2, 3, 4])
            and feeding["accepted_ids"] == ([] if refused else [3, 4])
            and feeding["well_fed_seconds"] == (1800 if name == "pet_fed" else 0)
            and result["food_ids"] == retained
            and result["well_fed_seconds"] == (0 if refused else 86399)
            and continued["inventory"]["catfood"] == 1
            and initial["elapsed_moves"] == 0
            and continued["elapsed_moves"] == 100
            and continued["monsters"][0]["leash"]["tied"]
        ):
            raise RuntimeError(
                "the offer changed the wrong meal, tether or feeding deadline"
            )
    if name in {"pet_armor", "pet_armored", "pet_burdened"}:
        pet = initial["monsters"][0]
        final_pet = continued["monsters"][0]
        armor = pet["pet_armor"]
        final_armor = final_pet["pet_armor"]
        choices = initial["mobility"]
        leather = "leather_armor_small_quadruped"
        loose = [i for i in continued["item_instances"] if i["position"] is not None]
        if not (
            pet["leash"] == final_pet["leash"]
            and pet["leash"]["tied"]
            and pet["bag"] == final_pet["bag"]
            and initial["elapsed_moves"] == 0
            and continued["elapsed_moves"] == (0 if name == "pet_burdened" else 400)
        ):
            raise RuntimeError(
                "changing armor affected a different slot or spent the wrong time"
            )
        if name == "pet_armor":
            if not (
                choices["armor"]["action"] == {"equip": 3}
                and armor["weight_mg"] == 772000
                and not final_armor["equipped"]
                and [(i["id"], i["instance"], i["position"]) for i in loose]
                == [(leather, 3, pet["position"])]
                and continued["inventory"]["kevlar_armor_small_quadruped"] == 1
            ):
                raise RuntimeError(
                    "the selected armor must land on the dog's own square"
                )
        elif name == "pet_armored":
            if not (
                choices["armor"]["action"] == "remove"
                and armor["native_armor"]
                and final_armor["equipped"]
                and not final_armor["native_armor"]
                and final_armor["kind"] == leather
                and final_armor["armor"] == 2
                and final_armor["weight_mg"] == 3772000
                and not loose
            ):
                raise RuntimeError(
                    "refitting a native suit changed its weight or left an extra copy"
                )
        elif not (
            armor["weight_mg"] == 6000000
            and armor["capacity_mg"] == 9000000
            and not choices["armor_actions"]
            and pet == final_pet
            and initial["item_instances"] == continued["item_instances"]
        ):
            raise RuntimeError(
                "armor equal to the remaining load must stay in the owner's pack"
            )
    if name in {"led_up", "led_down"}:
        (pet,) = continued["monsters"]
        x, y = continued["player"]
        floor = int(name == "led_up")
        if not (
            initial["monsters"] == []
            and initial["bn_import"]["current_position"] == [2404, 2405, floor]
            and continued["bn_import"]["current_position"] == [2403, 2405, floor]
            and initial["elapsed_moves"] == (1000 if floor else 200)
            and continued["elapsed_moves"] == initial["elapsed_moves"] + 100
            and pet["name"] == "Cedar"
            and pet["hp"] == 20
            and pet["position"] == [x + 2, y]
            and pet["following"]
            and pet["leash"]["native_rope"]
            and pet["leash"]["leading"]
            and continued["kills"] == 0
        ):
            raise RuntimeError(
                "the pet must wait for a clear landing and then enter by the same staircase"
            )
    if name == "led_loose":
        (pet,) = initial["monsters"]
        if not (
            pet["leash"]["native_rope"]
            and not pet["leash"]["leading"]
            and initial["elapsed_moves"] == 0
            and continued["elapsed_moves"] == 700
            and continued["bn_import"]["current_position"] == [2403, 2405, 1]
            and continued["monsters"] == []
        ):
            raise RuntimeError(
                "a leashed dog must stay on its floor once the owner lets go"
            )
    if name in {"pet_pending", "pet_cancel", "pet_spill"}:
        check_pet_stash_activity(name, initial, continued)
    if name in {"pet_multi", "pet_limited"}:
        check_pet_stacks(name, initial, continued)
    if name in {"pet_stash", "pet_full"}:
        pet = initial["monsters"][0]
        final_pet = continued["monsters"][0]
        bag = pet["bag"]
        final_bag = final_pet["bag"]
        chosen = initial["mobility"]["bag"]
        slot = {"stored": 3} if name == "pet_stash" else {"native": 11}
        if not (
            chosen["inspect"] == slot
            and chosen["action"] == {"take": slot}
            and pet["leash"] == final_pet["leash"]
            and pet["leash"]["tied"]
            and bag["kind"] == final_bag["kind"] == "fanny"
            and bag["native_bag"]
            and final_bag["native_bag"]
        ):
            raise RuntimeError(
                "the highlighted item, tether or fitted waist pack changed"
            )
        if name == "pet_stash":
            dropped = [
                i
                for i in continued["item_instances"]
                if i["position"] == continued["player"]
            ]
            if not (
                initial["elapsed_moves"] == 230
                and continued["elapsed_moves"] == 548
                and bag["volume_ml"] == 610
                and bag["weight_mg"] == 988000
                and [i["slot"] for i in bag["contents"]]
                == [{"stored": 2}, {"stored": 3}]
                and not final_bag["contents"]
                and final_bag["weight_mg"] == 272000
                and sorted((i["instance"], i["id"]) for i in dropped)
                == [(2, "rock"), (3, "rope_6")]
            ):
                raise RuntimeError(
                    "stashing, retrieving or dropping a supply lost its id or changed time"
                )
        elif not (
            initial["elapsed_moves"] == continued["elapsed_moves"] == 0
            and bag["capacity_ml"] == bag["volume_ml"] == 3000
            and not any("store" in a for a in initial["mobility"]["bag_actions"])
            and final_bag["volume_ml"] == 2750
            and len(final_bag["contents"]) == 11
            and final_bag["contents"] == bag["contents"][:-1]
            and continued["inventory"]["rock"] == 2
        ):
            raise RuntimeError(
                "taking the last rock must leave every earlier native slot alone"
            )
    if name in {"pet_bag", "pet_bag_room", "pet_packed"}:
        menu = initial["mobility"]["bag"]
        pet = initial["monsters"][0]
        final_pet = continued["monsters"][0]
        loose = [
            i
            for i in continued["item_instances"]
            if i["position"] == continued["player"]
        ]
        if not (
            initial["elapsed_moves"] == 0
            and continued["elapsed_moves"] == 400
            and pet["leash"] == final_pet["leash"]
            and pet["leash"]["native_rope"]
            and pet["leash"]["tied"]
            and not final_pet["bag"]["equipped"]
            and not final_pet["bag"]["contents"]
        ):
            raise RuntimeError("bag removal changed the tether, time, or pet equipment")
        if name in {"pet_bag", "pet_bag_room"}:
            if not (
                menu["action"] == {"attach": 3}
                and not pet["bag"]["equipped"]
                and [(i["id"], i["instance"]) for i in loose] == [("purse", 3)]
                and continued["inventory"]["fanny"] == 1
            ):
                raise RuntimeError("the same selected purse must return to the ground")
        elif not (
            menu["action"] == "remove"
            and menu["inspect"] == {"native": 1}
            and pet["bag"]["native_bag"]
            and pet["bag"]["capacity_ml"] == 3000
            and [i["kind"] for i in pet["bag"]["contents"]] == ["rock", "rope_6"]
            and sorted(i["id"] for i in loose) == ["fanny", "rock", "rope_6"]
        ):
            raise RuntimeError(
                "an imported bag must drop once with both original slots"
            )
    if name in {"push_dog", "push_wall", "push_occupied", "push_tied", "push_drone"}:
        check_pet_push(name, initial, continued)
    if name == "pet_orders":
        edit, target = initial["mobility"], continued["mobility"]
        pet, friend, scout, echo = continued["monsters"]
        if not (
            edit["pet_name"] == "QR 온"
            and edit["can_rename"]
            and not edit["can_order"]
            and edit["rope"] == 3
            and initial["monsters"][0]["name"] == pet["original_name"] == "Cedar"
            and pet["name"] == pet["nickname"] == "QR 온빛"
            and friend["nickname"] == "Willow"
            and "leash" not in friend
            and target["can_rename"]
            and target["can_order"]
            and scout["docile"]
            and scout["nickname"] == "Quartz"
            and scout["original_name"] == "Scout"
            and echo == initial["monsters"][3]
            and not any("docile" in m for m in [pet, friend, echo])
            and initial["elapsed_moves"] == continued["elapsed_moves"] == 0
            and initial["item_instances"] == continued["item_instances"]
        ):
            raise RuntimeError(
                "editing a name or ordering one drone changed another companion"
            )
    if name == "pet_docile":
        original_actors, last = initial["monsters"], continued["monsters"]
        if not (
            initial["mobility"]["can_order"]
            and original_actors[2]["docile"]
            and all("docile" not in m for m in last)
            and last[:2] == original_actors[:2]
            and last[3] == original_actors[3]
            and last[2]["name"] == "Scout"
            and initial["elapsed_moves"] == continued["elapsed_moves"] == 0
        ):
            raise RuntimeError(
                "the original drone order did not survive until cancelled"
            )
    if name == "dog_leash":
        pet, stray = initial["monsters"]
        if not (
            initial["mobility"]["rope"] == 3
            and not pet["leash"]["leashed"]
            and "leash" not in stray
            and initial["elapsed_moves"] == continued["elapsed_moves"] == 0
            and continued["inventory"]["rope_6"]
            == continued["inventory"]["rope_6_plastic"]
            == 1
            and initial["item_instances"] == continued["item_instances"]
            and initial["monsters"] == continued["monsters"]
        ):
            raise RuntimeError(
                "the selected rope must return with its original item number"
            )
    if name == "dog_tied":
        (before,) = initial["monsters"]
        (after,) = continued["monsters"]
        old, new = before["leash"], after["leash"]
        if not (
            old["leashed"]
            and old["tied"]
            and old["native_rope"]
            and new["leashed"]
            and new["tied"]
            and not new["native_rope"]
            and not before["following"]
            and not after["following"]
            and new["rope"] == 2
            and not new["leading"]
            and "rope_6" not in continued["inventory"]
            and initial["elapsed_moves"] == continued["elapsed_moves"] == 0
            and before["hp"] == after["hp"] == 22
        ):
            raise RuntimeError(
                "the original tether should become one physical leash after refitting"
            )
    if name == "dog_no_rope":
        if not (
            initial["mobility"].get("rope") is None
            and not initial["monsters"][0]["leash"]["leashed"]
            and continued["inventory"]["string_36"] == 1
            and continued["elapsed_moves"] == 0
            and initial["monsters"] == continued["monsters"]
        ):
            raise RuntimeError("ordinary string should not appear as a usable leash")
    if name in {"wolves", "cats", "dog"}:
        menu = initial["community"]
        report = continued["community_report"]
        reward = [item["id"] for item in continued["item_instances"]]
        if not (
            menu["quest"]["native_uid"] == 7
            and menu["quest"]["status"] == "active"
            and continued["npcs"][0]["quest"]["status"] == "completed"
            and report["completed"] == menu["quest"]["id"]
            and report["received"] == int(name != "dog")
        ):
            raise RuntimeError(f"{name} lost the animal assignment or its reward")
        if name == "wolves":
            next_job = continued["community"]["quest"]
            if not (
                menu["animal_target"] == [100, 100, 0]
                and menu["native_objective"] == {"hunt": {"slain": 0, "total": 1}}
                and len(initial["monsters"]) == 4
                and len(continued["monsters"]) == 3
                and continued["kills"] == 1
                and reward.count("horse_tack") == 1
                and next_job["id"] == "MISSION_ISHERWOOD_JESSE_2"
                and next_job["native_uid"] == 8
                and next_job["followup_of"] == 7
                and next_job["status"] == "offered"
            ):
                raise RuntimeError("one tagged wolf should unlock the second hunt")
        elif not (
            menu["native_objective"] == "ready"
            and continued["kills"] == 0
            and len(continued["monsters"]) == (3 if name == "cats" else 1)
            and "animal_target" not in menu
        ):
            raise RuntimeError(f"{name} should be reported alive at the same site")
        elif name == "cats":
            key = "npctalk_var_general_recruit_u_did_claire_missions"
            if not (
                continued["mission_variables"]["player"][key] == "yes"
                and reward.count("chicken_cage") == 1
                and reward.count("isherwood_herbal_remedies") == 1
            ):
                raise RuntimeError("Claire's journal or recruitment flag was lost")
        elif report["input"] != "volunteer" or reward.count("dog_whistle") != 1:
            raise RuntimeError("the volunteer rescue should keep the dog whistle")
    if name == "horde":
        (actor,) = initial["monsters"]
        menu = initial["community"]
        (hunter,) = continued["npcs"]
        if not (
            initial["kills"] == 1
            and actor["id"] == "mon_zombie_master"
            and actor["name"] == menu["horde_name"] == "Demonic Soul"
            and menu["quest"]["native_uid"] == 7
            and menu["horde_target"] == [100, 100, 0]
            and menu["native_objective"] == {"hunt": {"slain": 0, "total": 1}}
            and continued["kills"] == 2
            and continued["monsters"] == []
            and hunter["quest"]["status"] == "completed"
            and hunter["credit"] == 0
            and continued["community_report"]["completed"]
            == "MISSION_KILL_HORDE_MASTER"
            and continued["community_report"]["received"] == 0
        ):
            raise RuntimeError("only the designated master may complete the hunt")
    if name == "tracker_road":
        offer = initial["community"]["quest"]
        menu = continued["community"]
        job = menu["quest"]
        if not (
            offer["native_uid"] == job["native_uid"] == 5
            and offer["status"] == "offered"
            and job["status"] == "active"
            and job["followup_of"] == 3
            and "horde_target" not in initial["community"]
            and menu["horde_target"] == [111, 100, 0]
            and menu["horde_name"] == "Demonic Soul"
            and menu["native_objective"] == {"hunt": {"slain": 0, "total": 1}}
            and continued["elapsed_moves"] == 500
            and continued["monsters"] == []
        ):
            raise RuntimeError("missing or prematurely revealed the forest assignment")
    if name == "tracker":
        hunter, tracker = continued["npcs"]
        offer = continued["community"]["quest"]
        if not (
            initial["community"]["tracker_target"] == [100, 100, 0]
            and initial["community"]["quest"]["native_uid"] == 3
            and initial["npcs"][1]["template"] == "tracker_gunslinger"
            and initial["npcs"][1]["duty"] == "guard"
            and initial["npcs"][1]["quest"]["status"] == "offered"
            and initial["inventory"]["badge_deputy"] == 1
            and "badge_deputy" not in continued["inventory"]
            and hunter["duty"] == tracker["duty"] == "follow"
            and hunter["credit"] == tracker["credit"] == 0
            and hunter["quest"]["status"] == tracker["quest"]["status"] == "completed"
            and hunter["quest"]["native_uid"] == 3
            and tracker["quest"]["native_uid"] == 4
            and offer["native_uid"] == 5
            and offer["followup_of"] == 3
            and offer["id"] == "MISSION_KILL_HORDE_MASTER"
            and offer["status"] == "offered"
            and continued["elapsed_moves"] == 400
        ):
            raise RuntimeError("the cabin recruit, badge or follow-up changed")
    if name == "unfinished_hunt":
        npc = continued["npcs"][0]
        trial = continued["community_report"]["claim"]
        opinion = continued["mission_opinions"]["1"]
        if not (
            initial["community"]["claim_chance"] == 50
            and initial["community"]["quest"]["kills"] == npc["quest"]["kills"] == 99
            and initial["bn_import"]["missions"] == continued["bn_import"]["missions"]
            and trial
            == dict(
                mission="MISSION_KILL_100_Z", at=0, chance=50, success=False, practice=7
            )
            and npc["quest"]["status"] == "active"
            and npc["credit"] == 97
            and npc["completed"] == []
            and [opinion[k] for k in ("trust", "value", "anger")] == [-5, -1, 5]
            and continued["training"]["practice"]["speech"] == 7
            and continued["community"]["dialogue"]["topic"] == "success_lie"
            and continued["elapsed_moves"] == 100
        ):
            raise RuntimeError(
                "false mission report changed the source kills, reward or response"
            )
    if name == "hunt":
        npc = continued["npcs"][0]
        if not (
            initial["community"]["quest"]["native_uid"] == 7
            and initial["npcs"][0]["credit"] == 0
            and npc["credit"] == 200000
            and npc["quest"]["status"] == "completed"
            and npc["other_quests"][0]["id"] == "MISSION_KILL_100_Z"
            and npc["other_quests"][0]["status"] == "offered"
        ):
            raise RuntimeError("imported kill, payment or next assignment changed")
    if name == "border":
        if not (
            initial["bn_import"]["current_position"] == [2400, 2400, 0]
            and continued["bn_import"]["current_position"] == [2339, 2400, 0]
            and initial["active_zone"] != "valley"
            and continued["active_zone"] == "valley"
        ):
            raise RuntimeError("the survivor did not return across the saved BN border")
    if name in ("workstation", "border"):
        npc = continued["npcs"][0]
        files = initial["native_mission_files"]
        if not (
            len(files) == 1
            and files[0]["file"] == "software_useless"
            and files[0]["mission_uid"] == 7
            and initial["npcs"][0]["credit"] == 0
            and initial["inventory"]["usb_drive"]
            == continued["inventory"]["usb_drive"]
            == 1
            and "native_mission_files" not in continued
            and npc["credit"] == 80000
            and npc["quest"]["status"] == "completed"
        ):
            raise RuntimeError("the assigned download or the drive changed on delivery")
    if name == "residents":
        check_follower(initial, continued)
    if name == "tailor":
        check_tailor(initial, continued)
    if name == "coolers":
        check_coolers(initial, continued)
    if name == "double_decker":
        check_double_decker(initial, continued)
    if name == "modifiers":
        early = {e["id"]: e for e in initial["tactics"]["native_modifiers"]}
        late = {e["id"]: e for e in continued["tactics"]["native_modifiers"]}
        if not (
            initial["region"]["z"] == 0
            and initial["tactics_menu"]["index"] == 2
            and early["paralyzepoison"]["speed"] == -18
            and early["paralyzepoison"]["resisted"]
            and "antitoxin" in early
            and "adrenaline" in early
            and continued["region"]["z"] == -1
            and set(late) == {"paralyzepoison", "adrenaline_comedown"}
            and late["paralyzepoison"]["speed"] == -30
            and not late["paralyzepoison"]["resisted"]
            and late["adrenaline_comedown"]["remaining_moves"]
            == 6400 - continued["elapsed_moves"]
        ):
            raise RuntimeError("antitoxin expiry or adrenaline comedown changed")
    if name == "symptoms":
        before = initial["needs"]["effect_symptoms"]
        after = continued["needs"]["effect_symptoms"]
        if not (
            initial["elapsed_moves"] == 100
            and initial["tactics"]["possible_symptoms"]
            == [{"id": "smoke", "part": "num_bp", "kinds": ["cough"]}]
            and initial["needs"]["infestation"]["cough_suppress_seconds"] == 0
            and before["last_harmful_cough"] == 0
            and after["last_harmful_cough"] == 2
            and continued["needs"]["infestation"]["last_cough_turn"] == 2
            and continued["elapsed_moves"] == 380
            and continued["survivor"]["stamina"] < initial["survivor"]["stamina"]
            and "rolls" not in before
            and "rolls" not in after
            and "possible_symptoms" not in continued["tactics"]
        ):
            raise RuntimeError(
                "suppression, cough delay or seeded stamina loss changed"
            )
    if name == "mask":
        check_mask(initial, continued)
    if name == "fungus":
        check_fungus(initial, continued)
    if name == "parasites":
        before, after = initial["needs"], continued["needs"]
        species = ("tapeworm", "bloodworms", "brainworms", "paincysts")
        pills = next(
            i["food"] for i in initial["item_instances"] if i["id"] == "antiparasitic"
        )
        if not (
            before["thirst"] == 31
            and before["parasites"]
            and all(before["infestation"][s] for s in species)
            and "rolls" not in before["infestation"]
            and pills["after_dose"]["pain_range"] == [16, 48]
            and not any(pills["after_dose"]["infestation"].values())
            and not after["parasites"]
            and not any(after["infestation"][s] for s in species)
            and after["stomach_kcal"] == 95
            and 16 <= continued["injuries"]["pain"] <= 48
        ):
            raise RuntimeError("mixed infection, treatment or meal energy changed")
    if name == "illness":
        before = initial["needs"]
        after = continued["needs"]
        seconds = continued["elapsed_moves"] // 100
        if not (
            initial["region"]["z"] == 0
            and before["parasites"]
            and before["disease"]["strong_antibiotic_seconds"] == 1
            and continued["region"]["z"] == -1
            and not after["parasites"]
            and after["health"] == 4
            and after["sickness_seconds"] == 25 - seconds
            and after["disease"]["recover_seconds"] == 1000 - seconds
            and after["disease"]["strong_antibiotic_seconds"] > 43190
            and continued["injuries"]["parts"]["arm_l"]["wound_seconds"] < 55
        ):
            raise RuntimeError("treatment or imported disease timers changed")
    if name == "horse_border":
        check_horse_border(initial, continued)
    if name == "cables":
        check_cables(initial, continued)
    if name == "tank_milk":
        check_tank_milk(initial, continued)
    if name == "tank_water":
        check_tank_water(initial, continued)
    if name in ("driver", "passenger"):
        check_seats(initial, continued, name == "driver")
    if name == "bike_border":
        check_bike_border(initial, continued)
    if name == "airborne":
        check_airborne(initial, continued)
    if name == "rider":
        check_mounted_travel(initial, continued)
    if name == "taming":
        horse = initial["monsters"][0]
        before = horse["animal_care"]
        after = continued["monsters"][0]["animal_care"]
        if not (
            horse["saddled"]
            and not horse["ridden"]
            and before["tame"]
            and before["food_id"] is None
            and before["removable"]
            and before["tack_id"] == after["tack_id"]
            and before["tack_id"] is not None
            and before["weight_mg"] == after["weight_mg"]
            and 86390 < after["well_fed_seconds"] <= before["well_fed_seconds"] < 86400
            and continued["movement"]["mount"]["id"] == "mon_horse"
            and continued["movement"]["mount"]["saddled"]
        ):
            raise RuntimeError("taming, tack ownership or remount changed")
    if name in {"mount_push", "mount_aligned"}:
        check_stair_push(name, initial, continued)
    if name in {"mount_stairs", "mount_ladder", "mount_horse_block", "mount_dog_block"}:
        check_mounted_floors(name, initial, continued)
    if name in {"milk", "shear", "mech", "mech_burst", "horse_melee"}:
        check_companions(name, initial, continued)
    if name in {"mech_card", "bot_card"}:
        check_robot_cards(name, initial, continued)
    if name in {"grocery_pay", "grocery_expire"}:
        check_grocery(name, initial, continued)
    if name == "bot_off":
        check_robot_shutdown(initial, continued)
    if name in {"turret_friend", "turret_hostile", "turret_screen"}:
        check_turret(name, initial, continued)
    if name in {"wreck_magazines", "acid_remains", "smoke_burst"}:
        check_death(name, initial, continued)
    if name == "wreck_magazines":
        check_salvage(continued, replay, check_reload, origin, resumed)
    if name in {"split_worm", "split_blob", "split_truce", "roach_nest"}:
        check_offspring(name, initial, continued)
    if name.startswith(("blast_", "fuel_")) or name == "burning_zombie":
        check_burst(name, initial, continued)
    if name in {"bile_burst", "spell_vines", "strange_gas", "snow_day"}:
        check_wave_rules(name, initial, continued)
    if name in {"pulse_emp", "pulse_scramble", "pulse_expiry"}:
        check_pulse(name, initial, continued)
    if name == "bot_reload":
        check_robot_reload(initial, continued)
    if name in {"bot_deploy", "bot_hauler", "bot_drone"}:
        check_robot_deployment(name, initial, continued)
    if name in {"milk_drink", "milk_pour", "milk_spill"}:
        check_milk_use(name, initial, continued, replay, resumed)
    if name in {"horse_acid", "horse_sap", "horse_bile"}:
        check_monster_shots(name, initial, continued)
    if name in {"mech_wall", "mech_collision"}:
        check_hydraulics(name, initial, continued)
    if name == "mech_charge":
        old = initial["movement"]["mech"]
        new = continued["movement"]["mech"]
        if not (
            old["charges"] == 99701
            and new["charges"] == 99901
            and new["cell"] == old["cell"]
            and old["next_charge"] == {"in_moves": 100, "gain": 200}
            and new["next_charge"] == {"in_moves": 72000, "gain": 99}
        ):
            raise RuntimeError("mech cell ignored the absolute tick or capacity")
    if name in {"mount_strike", "mount_guard", "foot_guard"}:
        check_mounted_combat(name, initial, continued)
    if name in {"mount_refusal", "mount_trained", "mount_spooked"}:
        check_mounted_threats(name, initial, continued)
    if name == "mounts":
        horse = initial["movement"]["mount"]
        if not (
            horse["id"] == "mon_horse"
            and horse["saddled"]
            and horse["webbed"] == 3
            and horse["speed"] == 270
            and horse["dodge_penalty"] == 0
            and initial["movement"]["mount_dodge_change"]
            == {"current": 0, "next_turn": 4}
            and "mount_dodge_change" not in continued["movement"]
            and initial["elapsed_moves"] == 46
            and initial["player"] == initial["monsters"][0]["position"] == [50, 48]
            and "webbed" not in initial["tactics"]
            and "mount" not in continued["movement"]
            and "webbed" not in continued["monsters"][0]
            and continued["player"] == [51, 49]
            and continued["monsters"][0]["position"] == [51, 48]
            and continued["elapsed_moves"] == 196
        ):
            raise RuntimeError("animal mount contact, escape or dismount changed")
    if name == "shield":
        check_shield(initial, 1)
        check_shield(continued, 2)
    if replay(origin, first + second, direct) != continued:
        raise RuntimeError(f"{name} diverged after resuming {second!r}")
    if direct.read_bytes() != resumed.read_bytes():
        raise RuntimeError(f"{name} produced different checkpoints after resuming")
    log(f"Verified {source.relative_to(folder)}")
    return name


def check_copy(binary, data, directory, folder, before, sample):
    """Check one sample save in a private copy of the generated world.

    Each copy is hidden and compared on its own, so cases share no files.
    Return the case name and its printed lines.
    """
    with TemporaryDirectory(dir=directory, prefix="case-") as tmp:
        case = Path(tmp)
        copy = case / folder.name
        shutil.copytree(folder, copy)
        lines = []
        name = check_world(binary, data, case, copy / sample, lines.append)
        if files_under(copy) != before:
            raise RuntimeError("an import changed the source world")
    return name, lines


def check_all(jobs, check, samples):
    """Run `check` for each sample, print lines in order and collect failures.

    After a failure, cases that have not started are skipped; running ones finish.
    """
    names, failures = [], []
    if jobs == 1:
        for sample in samples:
            try:
                name, lines = check(sample)
            except Exception:
                failures.append((sample, traceback.format_exc()))
                break
            names.append(name)
            for line in lines:
                print(line, flush=True)
        return names, failures
    stop = threading.Event()

    def unit(sample):
        if stop.is_set():
            return None
        try:
            return check(sample)
        except Exception:
            stop.set()
            raise

    with ThreadPoolExecutor(max_workers=jobs) as pool:
        futures = [pool.submit(unit, sample) for sample in samples]
        for sample, future in zip(samples, futures):
            # Only this loop cancels, so a cancelled case never ran.
            if future.cancelled():
                continue
            try:
                result = future.result()
            except Exception:
                failures.append((sample, traceback.format_exc()))
                for later in futures:
                    later.cancel()
                continue
            if result is None:
                continue
            name, lines = result
            names.append(name)
            for line in lines:
                print(line, flush=True)
    return names, failures


def job_count(value):
    jobs = int(value)
    if jobs < 1:
        raise argparse.ArgumentTypeError("must be at least 1")
    return jobs


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "binary", nargs="?", type=Path, default=Path("target/release/crt")
    )
    parser.add_argument("data", nargs="?", type=Path, default=Path("data/json"))
    parser.add_argument(
        "-j",
        "--jobs",
        type=job_count,
        default=min(os.cpu_count() or 1, 16),
        help="sample saves to check at the same time",
    )
    args = parser.parse_args()
    binary, data = args.binary.resolve(strict=True), args.data.resolve(strict=True)
    with TemporaryDirectory() as tmp:
        directory = Path(tmp)
        folder = directory / "demo"
        generate = [sys.executable, GENERATOR, folder.name]
        subprocess.run(generate, cwd=directory, check=True)
        before = files_under(folder)
        # Refusing an existing directory protects saves even if all names are unused.
        existing = directory / "existing"
        existing.mkdir()
        if (
            subprocess.run(
                [*generate[:-1], existing.name], cwd=directory, capture_output=True
            ).returncode
            != 2
        ):
            raise RuntimeError("generator accepted an existing directory")
        if any(existing.iterdir()):
            raise RuntimeError("generator modified an existing directory")
        samples = [path.relative_to(folder) for path in sorted(folder.rglob("*.sav"))]
        names, failures = check_all(
            args.jobs,
            lambda sample: check_copy(binary, data, directory, folder, before, sample),
            samples,
        )
        for sample, message in failures:
            print(f"FAILED {sample}:\n{message}", file=sys.stderr, flush=True)
        if failures:
            sys.exit(f"{len(failures)} of {len(samples)} sample saves failed")
        seen = set(names)
        if seen != CASES.keys():
            raise RuntimeError(
                f"missing sample saves for {sorted(CASES.keys() - seen)}"
            )
        if files_under(folder) != before:
            raise RuntimeError("an import changed the source world")
        print(f"Checked {len(seen)} examples and preserved {len(before)} source files.")


if __name__ == "__main__":
    main()
