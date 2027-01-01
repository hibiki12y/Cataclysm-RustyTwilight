#!/usr/bin/env python3
"""Open a previous CRT binary's checkpoints with the current client.

Run with two release binaries and the BN data directory. Give the old binary the
data of its own release with --previous-data-dir, because it need not read what
came later. The old binary creates a checkpoint and plays through each decision. The new binary upgrades
a copy, reopens it, and must reach the same result as the old client.
Pass --jobs N (-j N) to check N examples at once; output keeps the example
order, and --jobs 1 checks them one after another.
"""

import argparse
import json
import os
import re
import runpy
import shutil
import subprocess
import sys
import threading
import traceback
from concurrent.futures import CancelledError, ThreadPoolExecutor
from pathlib import Path
from tempfile import TemporaryDirectory

GENERATOR = Path(__file__).resolve().with_name("demo-worlds.py")


def version(binary):
    text = subprocess.check_output([binary, "--version"], text=True, timeout=30)
    match = re.fullmatch(r"Cataclysm: Rusty Twilight 0\.(\d+)\.0", text.strip())
    if not match:
        raise ValueError(f"unexpected CRT version from {binary}: {text.strip()}")
    return int(match[1])


def examples(minor):
    """Keep inputs on their original rules, including open menus and later reports."""
    yield "route", ["--campaign"], "aeddva g>>>>>>>>d", ">d"
    # Since 0.211 a zombie in sight interrupts who reads at the shelf. It does
    # not see the square two steps to the east.
    shelf, back = ("wdd", "aa") if minor >= 211 else ("w", "")
    if minor >= 99:
        yield (
            "inhaler",
            [
                "--campaign",
                "--quest-id",
                "MISSION_GET_INHALER",
                "--shelter-item",
                "inhaler",
            ],
            '"a."c',
            ".",
        )
    if minor >= 132:
        yield "doctor", ["--import-bn-world", "demo/doctor/test.sav"], '"c."n', 'a."nc.'
    if minor >= 135:
        yield "fitted", ["--import-bn-world", "demo/fitted/test.sav"], "[", "]"
    if minor >= 136:
        yield "driver", ["--import-bn-world", "demo/driver/test.sav"], "", "5"
        yield "passenger", ["--import-bn-world", "demo/passenger/test.sav"], "", "$b"
        yield (
            "science",
            [
                "--campaign",
                "--quest-giver",
                "science_rep",
                "--shelter-item",
                "microcentrifuge",
            ],
            '"a.',
            '"c.',
        )
    if minor >= 137:
        yield (
            "lab",
            [
                "--campaign",
                "--quest-giver",
                "science_rep",
                "--shelter-item",
                "microcentrifuge",
            ],
            '"a."c.',
            '"a.',
        )
    if minor >= 138:
        yield (
            "overflow",
            ["--import-bn-world", "demo/empty_pockets/test.sav"],
            '"a',
            ".",
        )
    if minor >= 139:
        yield (
            "volunteer",
            ["--import-bn-world", "demo/doctor/test.sav"],
            '"c."na."nu',
            ".",
        )

    if minor >= 140:
        yield (
            "declined_offer",
            [
                "--campaign",
                "--quest-giver",
                "isherwood_carlos",
                "--shelter-item",
                "anvil",
            ],
            '"o',
            'ma."c."l',
        )
    if minor >= 141:
        yield (
            "farm_visit",
            ["--import-bn-world", "demo/farm_lesson/test.sav"],
            'a"',
            'c."nc.',
        )
    if minor >= 142:
        yield (
            "back_bay",
            [
                "--campaign",
                "--strength",
                "20",
                "--dexterity",
                "20",
                "--melee",
                "10",
                "--quest-giver",
                "evac_merchant",
            ],
            '"a.aeddvag>>>>>>>>d',
            ".",
        )
    if minor >= 143:
        yield (
            "opinion",
            ["--import-bn-world", "demo/doctor/test.sav"],
            '"c."na."nc',
            ".",
        )
    if minor >= 144:
        yield (
            "tutor",
            ["--campaign", "--quest-giver", "isherwood_carlos"],
            '"yk',
            "j",
        )
    if minor >= 145:
        yield (
            "camp",
            [
                "--campaign",
                "--strength",
                "20",
                "--dexterity",
                "20",
                "--melee",
                "10",
                "--quest-id",
                "MISSION_BUILD_CAMP_5",
                "--shelter-item",
                "shovel",
            ],
            '"a."c.',
            "aeddvag>>>>>>>>d",
        )
    if minor >= 146:
        yield (
            "reward_lesson",
            ["--import-bn-world", "demo/farm_lesson/test.sav"],
            'a"yjz.',
            '"z."nc.',
        )
    if minor >= 147:
        yield (
            "smithy",
            [
                "--campaign",
                "--quest-giver",
                "isherwood_carlos",
                "--shelter-item",
                "anvil",
            ],
            '"a."c.',
            "aeddvag>>>>>>>>d>>>>>>>>d66666|6",
        )

    skilled = ["--campaign", "--strength", "20", "--dexterity", "20", "--melee", "10"]
    if minor >= 148:
        yield (
            "mill",
            [*skilled, "--quest-id", "MISSION_LUMBERMILL_GET_6800_NAILS"],
            '"a.',
            "aeddvag>>>>>>>>d",
        )
    if minor >= 149:
        yield (
            "clinic",
            [
                *skilled,
                "--quest-id",
                "MISSION_RANCH_NURSE_5",
                "--shelter-item",
                "chemistry_set",
            ],
            '"a."c.',
            "aeddvag>>>>>>>>d",
        )
    if minor >= 150:
        drive = "=>>>>>>>>d"
        # 0.210 cannot load its own game once some refugees have arrived.
        late = minor == 210
        yield (
            "panels",
            [
                *skilled,
                "--shelter-item",
                "hammer_sledge_heavy",
                "--quest-id",
                "MISSION_FREE_MERCHANTS_EVAC_4",
            ],
            '"a.aeddvag,12.' + ("" if late else drive),
            (drive if late else "") + keys("solar-roof"),
        )
    if minor >= 151:
        yield (
            "karate",
            ["--import-bn-world", "demo/style_lesson/test.sav"],
            'a"yjz.' + '"z.' * 14,
            '"z.' * 21 + '"y',
        )
    if minor >= 152:
        yield (
            "fixed_reward",
            [
                "--campaign",
                "--quest-giver",
                "isherwood_carlos",
                "--shelter-item",
                "anvil",
            ],
            '"a."c',
            '."m',
        )
    if minor >= 153:
        yield (
            "permit",
            [*skilled, "--quest-id", "MISSION_BEGGAR_2_PERMISSION"],
            permit_approval() if minor >= 219 else keys("dave-approval"),
            (
                permit_route_219(minor)
                if minor >= 219
                else permit_route() if minor >= 210 else keys("dave-report") + keys("dave-roof")
            ),
        )
    if minor >= 154:
        yield (
            "ally_reward",
            [
                "--campaign",
                "--quest-id",
                "MISSION_GET_INHALER",
                "--shelter-item",
                "inhaler",
            ],
            '"a."f."z.',
            '"z.',
        )
    if minor >= 155:
        yield (
            "active_lesson",
            ["--import-bn-world", "demo/active_lesson/test.sav"],
            '"z.',
            '"z."z.',
        )
        yield (
            "paused_lesson",
            ["--import-bn-world", "demo/paused_lesson/test.sav"],
            '"z',
            ".",
        )
    if minor >= 156:
        yield (
            "recovery",
            ["--import-bn-world", "demo/recover_lesson/test.sav"],
            '"z',
            ".",
        )
    if minor >= 157:
        yield (
            "tuition",
            ["--campaign", "--quest-giver", "refugee_UyenTran"],
            # Since 0.210 the bat and the lesson are one deal, and she keeps
            # the change after a warning.
            'ws"ws1..' if minor >= 210 else 'ws"s1."w.',
            '"z.',
        )
        yield ("ask", ["--campaign", "--quest-giver", "true_foodperson"], '"w', ".")
    if minor >= 158:
        yield (
            "guards",
            [*skilled, "--quest-id", "MISSION_OLD_GUARD_REP_2"],
            '"a.',
            "aeddvag>>>>>>>>d",
        )
    if minor >= 159:
        yield (
            "base_speed",
            ["--import-bn-world", "demo/speed_lesson/test.sav"],
            '"z.',
            '"z."z.',
        )
    if minor >= 160:
        yield (
            "named_target",
            [*skilled, "--quest-id", "MISSION_OLD_GUARD_REP_3"],
            '"a.',
            "aeddvag>>>>>>>>d",
        )
    if minor >= 161:
        yield (
            "reapply",
            ["--import-bn-world", "demo/reapply_lesson/test.sav"],
            '"w',
            '."z."z.',
        )
    if minor >= 162:
        dave = ["--import-bn", "demo/dave.sav", "--quest-giver", "refugee_beggar2"]
        choices = '"a."c.' * 5 + '"1.2.'
        yield "promise", dave, choices + "3", "."
        yield "postpone", dave, choices, '4."1.3.'
    if minor >= 163:
        yield (
            "new_spell",
            ["--magical-nights", "--import-bn-world", "demo/spell_lesson/test.sav"],
            '"z',
            ".",
        )
        yield (
            "spell_practice",
            ["--magical-nights", "--import-bn-world", "demo/spell_practice/test.sav"],
            '"w',
            '."z.',
        )
        yield (
            "spell_tuition",
            ["--magical-nights", "--import-bn-world", "demo/spell_tuition/test.sav"],
            '"w.',
            # Warm pockets end the lesson after 26 sessions since 0.210.
            '"z.' * (26 if minor >= 210 else 28),
        )
    if minor >= 164:
        yield (
            "book_bonus",
            ["--campaign", "--magical-nights"],
            f"{shelf}0m.0s2",
            "j",
        )
    if minor >= 165:
        for name in ("spell_reading", "spell_lamp", "spell_dark", "spell_implant"):
            yield (
                name,
                ["--magical-nights", "--import-bn-world", f"demo/{name}/test.sav"],
                "0me",
                "00b.0me." if name == "spell_implant" else ".",
            )
    if minor >= 166:
        for name in (
            "spell_timed",
            "spell_level",
            "spell_unlit",
            "spell_capped",
            "spell_disabled",
        ):
            yield (
                name,
                ["--magical-nights", "--import-bn-world", f"demo/{name}/test.sav"],
                "0me",
                ".",
            )
    if minor >= 167:
        for name, menu in (("book_level", "0m1,"), ("book_timed", "0m1;")):
            yield (
                name,
                ["--magical-nights", "--import-bn-world", f"demo/{name}/test.sav"],
                menu,
                ".",
            )
    mask = ["--import-bn-world", "demo/mask/test.sav"]
    if minor == 167:
        # Pick up and equip the old mask just before its automatic ten-second drain.
        yield "legacy_mask", mask, ",1.;1e.......", "."
    if minor >= 168:
        # Reopen the weather panel with 90 points absorbed, then spend the last charge.
        yield "mask", mask, ";1a......#", "#.#"
        yield "fungus", ["--import-bn-world", "demo/fungus/test.sav"], ".;2", "!;3!"
    bikes = ["--import-bn-world", "demo/cables/test.sav"]
    if minor == 168:
        # Both ends are ordinary parts. Only the southern bike supplies the cell.
        yield "mounted_cables", bikes, "$]c1*20", "."
    if minor >= 169:
        # Draw from both batteries and recover the same physical cable.
        yield "mounted_cables", bikes, "$]c1*40", ".$]=1."
        yield "cables", bikes, "$=2.$]c1*40", ".$]=1."
    if minor == 169:
        # These tanks had fuel and charges, with no food clock or cooling drain.
        yield "legacy_tanks", ["--import-bn-world", "demo/tank_milk/test.sav"], "", "."
    if minor >= 170:
        yield (
            "tank_milk",
            ["--import-bn-world", "demo/tank_milk/test.sav"],
            "~2~2~1$-1.$]-1*2",
            ".$-",
        )
        yield (
            "tank_water",
            ["--import-bn-world", "demo/tank_water/test.sav"],
            "$-2*8",
            ".$-2*3.",
        )
    if minor >= 170:
        yield (
            "unfinished_hunt",
            ["--import-bn-world", "demo/unfinished_hunt/test.sav"],
            '"m',
            '"',
        )
    if minor >= 171:
        yield (
            "claim_preview",
            ["--import-bn-world", "demo/unfinished_hunt/test.sav"],
            '"!',
            '."l',
        )
        yield (
            "claim_reply",
            ["--campaign", "--quest-id", "MISSION_KILL_100_Z"],
            '"a."!.',
            '"l',
        )
    if minor >= 171:
        # In 0.171 the unassigned cabin job was read-only history.
        yield "tracker_offer", ["--import-bn-world", "demo/tracker/test.sav"], '"', '"'
    if minor >= 172:
        yield (
            "tracker_search",
            ["--import-bn-world", "demo/tracker/test.sav"],
            '"a."m',
            '""]a."c."]c."n',
        )
        yield (
            "tracker_joined",
            ["--import-bn-world", "demo/tracker/test.sav"],
            '"a."]a."m',
            'c."]c."n',
        )
    if minor >= 172:
        yield (
            "horde_decoy",
            ["--import-bn-world", "demo/horde/test.sav"],
            'd"m',
            '"s"mc.',
        )
    if minor >= 173:
        yield (
            "horde_wave",
            ["--import-bn-world", "demo/tracker_road/test.sav"],
            '"a."]a."c."]c."na."nm',
            '"l',
        )
    if minor >= 173:
        # A pack with one singular mission marker used to be read-only.
        yield "old_wolves", ["--import-bn-world", "demo/wolves/test.sav"], "", "d"
    if minor >= 174:
        yield "wolves", ["--import-bn-world", "demo/wolves/test.sav"], '"m', '"d"mc."n'
        yield "cats", ["--import-bn-world", "demo/cats/test.sav"], '"m', "c."
        yield "dog", ["--import-bn-world", "demo/dog/test.sav"], '"m', "u."
    if minor >= 174:
        yield (
            "reserved_pack",
            ["--import-bn-world", "demo/wolves_road/test.sav"],
            "",
            ".",
        )
    if minor >= 175:
        out = (
            # This litter escapes the first attempt under directed capture.
            '"a.' + "d" * 273 + "s" * 10 + ('"e."en.' if minor >= 181 else '"e.'),
            "w" * 10 + "a" * 273 + '"e."c.',
        )
        yield (
            "carried_cat",
            ["--import-bn-world", "demo/cats_road/test.sav"],
            *(chase("cats_road", minor) if minor >= 210 else out),
        )
        yield (
            "forest_pack",
            ["--import-bn-world", "demo/wolves_road/test.sav"],
            '"a.',
            '"m',
        )
    if minor >= 175:
        yield "reserved_dog", ["--import-bn-world", "demo/city_dog/test.sav"], "", "."
    if minor >= 176:
        for job in ("city_dog", "city_mother", "city_center"):
            yield job, ["--import-bn-world", f"demo/{job}/test.sav"], '"m', '""a."m'
    if minor >= 176:
        yield (
            "old_whistle",
            ["--import-bn-world", "demo/city_dog/test.sav"],
            '"a.;2',
            "",
        )
    if minor >= 177:
        yield (
            "lead_dog",
            ["--import-bn-world", "demo/city_dog/test.sav"],
            '"a.' + "d" * 387 + "." * 10 + ";2a",
            "a" * 387 + '"c.',
        )
        yield (
            "whistle_menu",
            ["--import-bn-world", "demo/city_dog/test.sav"],
            '"a.;2',
            "a",
        )
    if minor >= 178:
        out = (
            "d" * 273 + "s" * 10 + '"e.',
            "w" * 10 + "a" * 273 + '"e."c.',
        )
        yield (
            "original_cat",
            ["--import-bn-world", "demo/cats_assigned/test.sav"],
            *(chase("cats_assigned", minor) if minor >= 210 else out),
        )
    if minor >= 179:
        # Only the pet grows at midnight. Its friendly sibling stays a puppy.
        yield "puppies", ["--import-bn-world", "demo/puppies/test.sav"], "", "."
    if minor >= 180:
        # Preserve automatic placement and cost for older imports. Newer
        # saves can resume with the occupied west square selected.
        yield (
            "caged_cat",
            ["--import-bn-world", "demo/cats_caged/test.sav"],
            "w" * 10 + "a" * 273 + ('"eh' if minor >= 181 else '"e'),
            '."el."c.' if minor >= 181 else '."c.',
        )
    if minor >= 181:
        # A v181 whistle can only reach dogs on the current floor.
        yield (
            "dog_stairs",
            ["--import-bn-world", "demo/dog_stairs/test.sav"],
            "]",
            ';2a["u.',
        )
    if minor >= 182:
        # Preserve the selected direction from before leash controls.
        yield "dog_leash", ["--import-bn-world", "demo/dog_leash/test.sav"], "_6", "_."
    if minor >= 183:
        # Keep the identity of the second rope after renaming becomes available.
        yield (
            "second_leash",
            ["--import-bn-world", "demo/dog_leash/test.sav"],
            "_6]",
            "j_6e_6e_6j",
        )
    if minor >= 184:
        # The newer client must preserve the uncommitted Hangul syllable.
        yield (
            "companion_name",
            ["--import-bn-world", "demo/pet_orders/test.sav"],
            "_6n온",
            "빛._4o",
        )
    if minor >= 185:
        # The second native slot is being inspected, not removed individually.
        yield (
            "packed_bag",
            ["--import-bn-world", "demo/pet_packed/test.sav"],
            "_6a]",
            ".",
        )
        yield "purse", ["--import-bn-world", "demo/pet_bag/test.sav"], "_6a[", "._6a."
    if minor >= 186:
        # Finish taking the second item, put it back and empty the bag.
        yield (
            "pet_stash",
            ["--import-bn-world", "demo/pet_stash/test.sav"],
            "_6as._6as._6at]",
            "._6as._6ad.",
        )
    if minor >= 187:
        # Continue on either side of an original staircase with the same lead.
        yield "led_up", ["--import-bn-world", "demo/led_up/test.sav"], "]....h....", "h"
        yield "led_down", ["--import-bn-world", "demo/led_down/test.sav"], "[h", "h"
    if minor >= 188:
        # Keep the exact loose suit selected and remove an original suit separately.
        yield (
            "pet_armor",
            ["--import-bn-world", "demo/pet_armor/test.sav"],
            "_6i]",
            "._6i.",
        )
        yield (
            "pet_armored",
            ["--import-bn-world", "demo/pet_armored/test.sav"],
            "_6i",
            "._6i.",
        )
    if minor >= 189:
        # Preserve the selected serving and each answer to a pending second helping.
        yield (
            "pet_meal",
            ["--import-bn-world", "demo/pet_meal/test.sav"],
            "_6w[",
            "._6w",
        )
        yield (
            "pet_refill",
            ["--import-bn-world", "demo/pet_fed/test.sav"],
            "_6w].",
            "._6w",
        )
        yield (
            "pet_decline",
            ["--import-bn-world", "demo/pet_fed/test.sav"],
            "_6w].",
            "n_6w",
        )
    if minor >= 190:
        # Keep a locally paused game and both forms of imported play on the same clock.
        yield (
            "pet_play",
            ["--import-bn-world", "demo/pet_play/test.sav"],
            "_6yx_6y",
            "._6y",
        )
        yield (
            "pet_playing",
            ["--import-bn-world", "demo/pet_playing/test.sav"],
            "_6y",
            "._6y",
        )
        yield (
            "pet_paused",
            ["--import-bn-world", "demo/pet_paused/test.sav"],
            "_6y",
            "._6y",
        )
    if minor >= 191:
        # A persisted lesson must retain its timer, owner and unconsumed meal.
        yield (
            "pet_train",
            ["--import-bn-world", "demo/pet_train/test.sav"],
            "_6+x_6+",
            "._6+",
        )
        yield (
            "pet_lesson",
            ["--import-bn-world", "demo/pet_lesson/test.sav"],
            "_6+",
            "._6+",
        )
        yield (
            "pet_bonded",
            ["--import-bn-world", "demo/pet_bonded/test.sav"],
            "_6+",
            "._6+",
        )
    if minor >= 192:
        # Preserve a refusal, a trained approach and the next fall roll.
        yield (
            "mount_refusal",
            ["--import-bn-world", "demo/mount_refusal/test.sav"],
            "l",
            "h",
        )
        yield (
            "mount_trained",
            ["--import-bn-world", "demo/mount_trained/test.sav"],
            "l",
            "h",
        )
        yield (
            "mount_spooked",
            ["--import-bn-world", "demo/mount_spooked/test.sav"],
            ".....",
            ".",
        )
    if minor >= 193:
        yield (
            "mount_aligned",
            ["--import-bn-world", "demo/mount_aligned/test.sav"],
            "",
            "]",
        )
        # Resume mounted above the original floor or after refusing a blocked landing.
        yield (
            "mount_stairs",
            ["--import-bn-world", "demo/mount_stairs/test.sav"],
            "]",
            "[",
        )
        yield (
            "mount_ladder",
            ["--import-bn-world", "demo/mount_ladder/test.sav"],
            "]",
            "[",
        )
        yield (
            "mount_push",
            ["--import-bn-world", "demo/mount_push/test.sav"],
            "]n",
            "]y",
        )
        yield (
            "mount_horse_block",
            ["--import-bn-world", "demo/mount_horse_block/test.sav"],
            "m",
            "m",
        )
        yield (
            "mount_dog_block",
            ["--import-bn-world", "demo/mount_dog_block/test.sav"],
            "m",
            "m",
        )
    if minor >= 194:
        # Resume in the middle of a number or with a rejected rope in the selection.
        yield (
            "pet_multi",
            ["--import-bn-world", "demo/pet_multi/test.sav"],
            "_6am2]1",
            "2]x.",
        )
        yield (
            "pet_limited",
            ["--import-bn-world", "demo/pet_limited/test.sav"],
            "_6am2]x",
            ".",
        )
    if minor >= 195:
        # Keep the original transfer queue and the old rider's full dodge rating.
        yield (
            "pet_pending",
            ["--import-bn-world", "demo/pet_pending/test.sav"],
            "_x_",
            ".",
        )
        yield "pet_cancel", ["--import-bn-world", "demo/pet_cancel/test.sav"], "_", "n"
        yield "pet_spill", ["--import-bn-world", "demo/pet_spill/test.sav"], "_x_", "y"
        yield (
            "mount_guard",
            ["--import-bn-world", "demo/mount_guard/test.sav"],
            "_",
            "_.?",
        )
    if minor >= 196:
        # Keep a rider's combat history and an older companion menu without push.
        yield (
            "mount_strike",
            ["--import-bn-world", "demo/mount_strike/test.sav"],
            "l?",
            "?l",
        )
        yield (
            "foot_guard",
            ["--import-bn-world", "demo/foot_guard/test.sav"],
            ".?",
            "?_",
        )
        yield (
            "push_dog",
            ["--import-bn-world", "demo/push_dog/test.sav"],
            "_6",
            "nOrbit.",
        )
    if minor >= 197:
        # Before livestock and direct mount hits were enabled, only the
        # existing pet commands and the original rider defense applied.
        yield "push_drone", ["--import-bn-world", "demo/push_drone/test.sav"], "_3", ">"
        yield "sheep_menu", ["--import-bn-world", "demo/milk/test.sav"], "_6", "nBirch."
        for name in ("horse_melee", "horse_acid"):
            yield name, ["--import-bn-world", f"demo/{name}/test.sav"], "_", "_."
    if minor >= 198:
        # The original companion revision must keep its clock and attack
        # behavior after a save upgrade, even at a new charging boundary.
        yield "old_cell", ["--import-bn-world", "demo/mech_charge/test.sav"], "_", "_._"
        yield "old_spray", ["--import-bn-world", "demo/horse_bile/test.sav"], "", ".?"
        yield "old_fling", ["--import-bn-world", "demo/mech_wall/test.sav"], "lll", "l?"
        yield "old_shot", ["--import-bn-world", "demo/horse_acid/test.sav"], ".?", "?.?"
        yield "milking", ["--import-bn-world", "demo/milk/test.sav"], "_6,]x_", "."
        yield "shearing", ["--import-bn-world", "demo/shear/test.sav"], "_x_", "."
        yield "mech", ["--import-bn-world", "demo/mech/test.sav"], "_6-._6ml", "_4d_6-."
        yield (
            "mech_burst",
            ["--import-bn-world", "demo/mech_burst/test.sav"],
            "_6-._6m*m6",
            ".",
        )
    if minor >= 199:
        # An idle robot in an older campaign keeps its old menu: no card row.
        yield "old_card", ["--import-bn-world", "demo/mech_card/test.sav"], "_6", "_."
    if minor == 200:
        yield (
            "old_bot_off",
            ["--import-bn-world", "demo/bot_off/test.sav"],
            "_6-.",
            "_2-.",
        )
        # A turret in an older campaign keeps its single deactivation row,
        # so `]` stays on it, and `.` still turns it off.
        yield (
            "old_reload",
            ["--import-bn-world", "demo/bot_reload/test.sav"],
            "_6-]",
            ".",
        )
    if minor == 201:
        # A pending placement must resume, and a loaded enemy must stay
        # inert under the rules that were active when the save was made.
        yield (
            "old_deploy",
            ["--import-bn-world", "demo/bot_deploy/test.sav"],
            "_6-.,/bot_turret_light.a",
            "6",
        )
        yield (
            "old_gun",
            ["--import-bn-world", "demo/turret_hostile/test.sav"],
            ".",
            "..",
        )
    if minor == 207:
        # Each of these worlds plays differently under the rules of wave 1.
        # A v0.207 campaign keeps its clear sight, the lasting harm of the
        # vines, the gas that its import left out and its dry clothes.
        yield "old_bile", ["--import-bn-world", "demo/bile_burst/test.sav"], "", "d."
        yield (
            "old_vines",
            ["--magical-nights", "--import-bn-world", "demo/spell_vines/test.sav"],
            "0s;.",
            ".....",
        )
        yield (
            "old_gas",
            ["--import-bn-world", "demo/strange_gas/test.sav"],
            ".",
            ".....",
        )
        yield "old_snow", ["--import-bn-world", "demo/snow_day/test.sav"], "", "~1"
    if minor == 208:
        # A v0.208 campaign ends an imported effect as soon as its time runs
        # out and keeps the plain greeting of an imported resident.
        yield "old_rush", ["--import-bn-world", "demo/modifiers/test.sav"], "]", ".."
        yield "old_greeting", ["--import-bn-world", "demo/dog/test.sav"], "", '"m'
    if minor == 205:
        # Reload just before the killing blow. In v0.205 the cleaner bot
        # left a body and did not explode, and a burning zombie arrived
        # without its fire. Both must stay that way after the upgrade.
        yield "old_blast", ["--import-bn-world", "demo/blast_chain/test.sav"], "", "d"
        yield (
            "old_fire",
            ["--import-bn-world", "demo/burning_zombie/test.sav"],
            ".",
            "....",
        )
    if minor == 204:
        # Reload just before the killing blow. A v0.204 campaign left a
        # worm corpse even after conversion to a newer checkpoint format.
        yield "old_worm", ["--import-bn-world", "demo/split_worm/test.sav"], "", "d"
    if minor == 203:
        # This live fuse originally left an ordinary corpse. Loading
        # a pre-salvage checkpoint must retain that outcome.
        yield (
            "old_robot_corpse",
            ["--import-bn-world", "demo/pulse_emp/test.sav"],
            ";2@7...",
            ".",
        )
    if minor == 202:
        # Before pulse tools were active the throw dropped an inert grenade.
        yield (
            "old_emp",
            ["--import-bn-world", "demo/pulse_emp/test.sav"],
            ";2@7",
            "....",
        )
        yield "old_truce", ["--import-bn-world", "demo/pulse_expiry/test.sav"], ".", "."
    if minor >= 39:
        yield (
            "pyro_practice",
            ["--campaign", "--magical-nights", "--shelter-item", "pyro"],
            f"{shelf}0m3.0m3",
            ".0sl",
        )
    if minor >= 38:
        yield (
            "book_aim",
            ["--campaign", "--magical-nights"],
            f"{shelf}0m.{back}saeddvag>0s;",
            ".0s;.0s;.",
        )


def keys(name):
    """Read the exact route shipped with the guide, independent of the working directory."""
    return (
        (GENERATOR.parent.parent / "docs" / f"{name}.keys").read_text().rstrip("\r\n")
    )


def permit_approval():
    """Reach the refugee center merchant from Dino Dave since 0.219.

    The manual valley detour in dave-approval.keys stalls at (104, 75), so
    follow the guide east into evac_center_19 and walk to the merchant.
    """
    return '"a.aeddvag>>>>>>>>d366666666988666"i.'


def permit_route():
    """Lead the survivor back to Dave and up to the roof since 0.210.

    Nothing grabs the survivor on the way, and Dave has stepped south to fight.
    From the yard door on, the way to the roof is that of the guide.
    """
    back = keys("dave-report").replace("@g", "")
    return back[: back.index("14447888")] + '1414"c.66' + keys("dave-roof")[7:]


def permit_route_219(minor):
    """Return to Dave after permit_approval() and climb to the roof since 0.219."""
    back = keys("dave-report").replace("@g", "")
    # On the 0.273.0 route Dave waits at (101, 78). The old approach
    # stops at (101, 80), one step short of conversation range.
    approach = "14147888" if minor >= 273 else "1414788"
    return (
        back[: back.index("14447888")]
        + approach
        + '"c.>>>>>>>>d>>>>>>>>d>222'
        + "4" * 18
        + "7" * 7
        + "]3323222"
    )


# Match import-smoke.py seeds for cases whose scripted fight or chase depends on them.
SEEDS = {"wolves": "0", "original_cat": "0"}


def chase(name, minor):
    """Give the keys of import-smoke.py for a cat, which flees since 0.210."""
    # Keep the original pursuit keys for earlier releases. At 0.273 both
    # chases end near the southeast corner and require fresh approaches.
    if minor < 273:
        release = '"eh."el."c.'
        if name == "cats_road":
            return (
                '"a.' + "d" * 290 + "ddsddssdsddssssdssd" + '"ej.' * 5,
                "w" * 10 + "a" * 299 + release,
            )
        return "!" + "d" * 300 + "w" * 10 + '"eu.', "s" * 10 + "a" * 300 + release
    script = runpy.run_path(str(GENERATOR.with_name("import-smoke.py")))
    return script["CASES"][name][:2]


def compare(label, old, new):
    if new != old:
        changed = sorted(
            key
            for key in old.keys() | new.keys()
            if key not in old or key not in new or old[key] != new[key]
        )
        raise RuntimeError(f"{label} changed report fields {changed}")


def mount_cables(world):
    """Connect the generated bikes at their pivots, as in a native BN save."""
    (path,) = world.rglob("*.map")
    (chunk,) = json.loads(path.read_bytes())
    x, y, z = chunk["coordinates"]
    north, south = chunk["vehicles"]
    for bike, other in [(north, south), (south, north)]:
        target = [12 * x + other["posx"], 12 * y + other["posy"], z]
        clip = dict(
            id="jumper_cable",
            base=dict(typeid="jumper_cable", charges=3, active=True),
            mount_dx=0,
            mount_dy=0,
        )
        for end in ("first", "second"):
            for axis, value in zip("xyz", target):
                clip[f"target_{end}_{axis}"] = value
        bike["parts"].append(clip)
    path.write_text(json.dumps([chunk]), encoding="utf-8")


def wave_rule(case, report):
    """The values that show whether a campaign follows the rules of a wave."""
    if case == "old_rush":
        return sorted(e["id"] for e in report["tactics"]["native_modifiers"])
    if case == "old_greeting":
        return report["community"]["conversation"]["greeting"]
    if case == "old_bile":
        return (
            report["kills"],
            sorted(report["tactics"]["conditions"]),
            [m.get("move_debt_hundredths") for m in report["monsters"]],
        )
    if case == "old_vines":
        (zombie,) = report["monsters"]
        (held,) = report["powers"]["magic"]["affected"]
        return zombie["hp"], [effect["spell"] for effect in held["effects"]]
    if case == "old_gas":
        omitted = "Unsupported field types were omitted."
        return report["fields"], omitted in report["bn_import"]["warnings"]
    skin = report["exposure"]["parts"]
    return report["weather"]["id"], max(part["wetness"] for part in skin)


# What the previous release and the new one measure in the same world.
WAVE_ONE = {
    "old_bile": ((1, [], [None, None]), (1, ["blinded", "glowing"], [25000, None])),
    "old_vines": ((61, ["druid_veggrasp"]), (67, ["druid_veggrasp"])),
    "old_gas": (({}, True), ({"fd_relax_gas": 3}, False)),
    "old_snow": (("snowstorm", 0), ("snowstorm", 79)),
}
WAVE_TWO = {
    "old_rush": (
        ["adrenaline", "paralyzepoison"],
        ["adrenaline", "antitoxin", "paralyzepoison"],
    ),
    "old_greeting": ("I'm just trying to survive.", "Have you found my dog yet?"),
}
WAVE_RULES = WAVE_ONE | WAVE_TWO


def flushed(line):
    print(line, flush=True)


# `data` gives the BN data directory of each binary.
def verify(folder, data, old, new, case, options, first, second, log=flushed):
    def replay(app, args, keys, save=None):
        command = [app, "--data-dir", data[app], *args, "--replay", keys]
        if save:
            command.extend(["--save", save])
        result = subprocess.run(
            command,
            cwd=folder,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            timeout=180,
        )
        if result.returncode:
            raise RuntimeError(
                f"{case} failed for {app.name} and {keys!r}: {result.stderr.decode(errors='replace')}"
            )
        return json.loads(result.stdout)

    def refuse(app, slot, keys, output, reason):
        before = {path: path.read_bytes() for path in {slot, output}}
        cmd = [app, "--data-dir", data[app], "--load", slot, "--replay", keys, "--save", output]
        result = subprocess.run(
            cmd, cwd=folder, stdin=subprocess.DEVNULL, capture_output=True, timeout=180
        )
        if result.returncode != 1 or reason not in result.stderr:
            raise RuntimeError(f"{case} expected {reason!r}, got {result.stderr!r}")
        if any(path.read_bytes() != content for path, content in before.items()):
            raise RuntimeError(f"{case} modified a protected checkpoint")

    source = folder / "source.json"
    migrated = folder / "upgraded.json"
    final = folder / "finished.json"
    if "--import-bn-world" in options or "--import-bn" in options:
        subprocess.run(
            [sys.executable, GENERATOR, "demo"],
            cwd=folder,
            check=True,
            stdout=subprocess.PIPE,
        )
    if case == "mounted_cables":
        mount_cables(folder / "demo" / "cables")
    seed = ["--seed", SEEDS.get(case, "42")]
    opening = replay(old, [*options, *seed], first, source)
    original = source.read_bytes()
    if case in WAVE_RULES:
        fresh = folder / "wave.json"
        updated = replay(new, [*options, *seed], first + second, fresh)
        if wave_rule(case, updated) != WAVE_RULES[case][1]:
            raise RuntimeError(f"a new campaign got {wave_rule(case, updated)}")
        refuse(old, fresh, "", source, b"save requires CRT")
    if case == "old_blast":
        fresh = folder / "blast.json"
        updated = replay(new, [*options, *seed], first + second, fresh)
        if (
            updated["kills"] != 1
            or updated["tactics"]["corpses"]
            or [m["hp"] for m in updated["monsters"]] != [62, 65]
            or updated["fields"] != {"fd_smoke": 3}
        ):
            raise RuntimeError("new campaign did not explode both robots")
        refuse(old, fresh, "", source, b"save requires CRT")
    if case == "old_fire":
        fresh = folder / "fire.json"
        updated = replay(new, [*options, *seed], first, fresh)
        (zombie,) = updated["monsters"]
        if zombie.get("burning_moves") != 400 or not 70 <= zombie["hp"] <= 75:
            raise RuntimeError("new import lost the fire of the zombie")
        refuse(old, fresh, "", source, b"save requires CRT")
    if case == "old_worm":
        fresh = folder / "split.json"
        updated = replay(new, [*options, *seed], first + second, fresh)
        if (
            updated["kills"] != 1
            or updated["tactics"]["corpses"]
            or [m["id"] for m in updated["monsters"]] != ["mon_halfworm"] * 2
        ):
            raise RuntimeError("new campaign did not split the worm")
        refuse(old, fresh, "", source, b"save requires CRT")
    if case == "old_robot_corpse":
        fresh = folder / "salvage.json"
        updated = replay(new, [*options, *seed], first + second, fresh)
        floor = {
            it["id"]: it
            for it in updated["item_instances"]
            if it["position"] is not None
        }
        if (
            updated["kills"] != 1
            or updated["tactics"]["corpses"]
            or floor["broken_turret_light"]["wreck_damage"] != 2583
            or floor["9mmfmj"]["rounds"] != 17
        ):
            raise RuntimeError("new EMP did not leave the damaged wreck and 17 rounds")
        refuse(old, fresh, "", source, b"save requires CRT")
    if case in ("old_emp", "old_truce"):
        fresh = folder / "pulse.json"
        updated = replay(new, [*options, *seed], first, fresh)
        if case == "old_emp":
            thrown = replay(new, ["--load", fresh], ".")
            (live,) = thrown["active_explosives"]
            if live["item_id"] != "grenade_emp" or live["detonate_at"] != 300:
                raise RuntimeError("new EMP did not arm on release")
        else:
            (ally,) = updated["monsters"]
            if ally["temporary_friendship_moves"] != 100:
                raise RuntimeError("new import lost temporary allegiance")
        refuse(old, fresh, "", source, b"save requires CRT")
    if case == "old_gun":
        fresh = folder / "aimed.json"
        aimed = replay(new, [*options, *seed], first, fresh)
        (turret,) = aimed["monsters"]
        if turret["gun_attacks"][0]["aimed"] != 800:
            raise RuntimeError("new turret did not aim")
        refuse(old, fresh, "", source, b"save requires CRT")
    if case == "old_bot_off":
        # Put a named pet back on the map. Even with a valid old slot as
        # the save destination, the old reader must refuse before writing.
        fresh = folder / "deployed.json"
        deployed = replay(
            new,
            [*options, *seed],
            first + second + ",/bot_hazmatbot.a2",
            fresh,
        )
        (bot,) = deployed["monsters"]
        if (bot["id"], bot.get("name"), bot["robot"]["pet_seconds"]) != (
            "mon_hazmatbot",
            "Bolt",
            1,
        ):
            raise RuntimeError("missing redeployed pet in the new checkpoint")
        refuse(old, fresh, "", source, b"save requires CRT")
    if (folder / "demo").exists():
        shutil.rmtree(folder / "demo")
    expected = replay(old, ["--load", source], second)
    if case == "permit" and version(old) >= 273:
        reported = any(
            "MISSION_BEGGAR_2_PERMISSION" in npc["completed"] for npc in expected["npcs"]
        )
        if not reported or expected["active_zone"] != "level/2/0/1":
            raise RuntimeError("the survivor did not report to Dave and reach the shelter roof")
    if case in WAVE_RULES and wave_rule(case, expected) != WAVE_RULES[case][0]:
        raise RuntimeError(f"the old campaign got {wave_rule(case, expected)}")
    if case == "old_blast":
        (body,) = expected["tactics"]["corpses"]
        if (
            body["monster"] != "mon_hazmatbot"
            or expected["kills"] != 1
            or [m["hp"] for m in expected["monsters"]] != [100, 5, 80]
            or expected["fields"]
            or any(p["hp"] != 84 for p in expected["injuries"]["parts"].values())
        ):
            raise RuntimeError("the old robot death gained a blast")
    if case == "old_fire":
        for report in (opening, expected):
            (zombie,) = report["monsters"]
            if zombie["hp"] != 80 or "burning_moves" in zombie:
                raise RuntimeError("the old campaign burned its zombie")
    if case == "old_worm":
        (body,) = expected["tactics"]["corpses"]
        if (
            body["monster"] != "mon_worm"
            or expected["kills"] != 1
            or expected["monsters"]
        ):
            raise RuntimeError("old worm death lost its original corpse")
    if case == "old_robot_corpse":
        (body,) = expected["tactics"]["corpses"]
        if (
            body["monster"] != "mon_turret_light"
            or expected["kills"] != 1
            or any(it["position"] is not None for it in expected["item_instances"])
        ):
            raise RuntimeError("old EMP lost its original corpse rule")
    if case == "old_truce" and (opening["monsters"] or expected["monsters"]):
        raise RuntimeError("the older import unexpectedly kept the temporary ally")
    if case == "old_emp":
        (turret,) = expected["monsters"]
        (grenade,) = (
            it for it in expected["item_instances"] if it["id"] == "grenade_emp"
        )
        if (
            expected["active_explosives"]
            or expected["powers"]["power_j"] != 50_000
            or turret["hp"] != 15
            or grenade["position"] != [expected["player"][0], expected["player"][1] - 1]
        ):
            raise RuntimeError("old EMP was not an inert item")
    if case == "old_gun":
        (turret,) = expected["monsters"]
        if expected["combat_report"] or turret["robot_ammo"] != {"9mmfmj": 1}:
            raise RuntimeError("the previous campaign enabled monster guns")
    # CRT 0.210 evaluates u_male for Carlos. These default male characters
    # previously saw the fallback line. Keep every other report field exact.
    if case in {"declined_offer", "tutor", "fixed_reward"} and (
        version(old), version(new)
    ) == (209, 210):
        compare(case + " on old reload", opening, replay(old, ["--load", source], ""))
        # The fixed reward opens Carlos's greeting only after continuing.
        reports = (expected,) if case == "fixed_reward" else (opening, expected)
        for report in reports:
            talk = report["community"]["conversation"]
            if talk["greeting"] != "Hello Ma'am, what brings you here?":
                raise RuntimeError(f"{case} got an unexpected greeting in CRT 0.209")
            talk["greeting"] = "Hello Sir, what brings you here?"
    compare(case + " on import", opening, replay(new, ["--load", source], "", migrated))
    # Continuing straight from the old format and upgrading first must agree.
    compare(
        case + " after upgrade",
        expected,
        replay(new, ["--load", migrated], second, final),
    )
    direct = folder / "direct.json"
    compare(
        case + " on direct load",
        expected,
        replay(new, ["--load", source], second, direct),
    )
    if original != source.read_bytes():
        raise RuntimeError(f"{case} modified the old checkpoint")
    if final.read_bytes() != direct.read_bytes():
        raise RuntimeError(f"{case} took a different path after the extra save")
    compare(case + " after restart", expected, replay(new, ["--load", final], ""))
    if case == "old_bot_off":
        # The upgraded campaign must still reject activation and leave its
        # checkpoint untouched, even though the same binary now supports it.
        refuse(new, final, ",/bot_turret_light.a6", final, b"select a deployable robot")
    log(f"Verified {case}")


def verify_all(selected, jobs, data, old, new):
    """Check examples on `jobs` threads, print their lines in order, return the failures."""
    stop = threading.Event()

    def check(case):
        lines = []
        if stop.is_set():
            raise CancelledError
        with TemporaryDirectory() as tmp:
            verify(Path(tmp), data, old, new, *case, log=lines.append)
        return lines

    def halt(future):
        if not future.cancelled() and future.exception() is not None:
            stop.set()
            for other in futures:
                other.cancel()

    failed, skipped = [], []
    with ThreadPoolExecutor(max_workers=jobs) as pool:
        futures = [pool.submit(check, case) for case in selected]
        for future in futures:
            future.add_done_callback(halt)
        try:
            for case, future in zip(selected, futures):
                try:
                    lines = future.result()
                except CancelledError:
                    skipped.append(case[0])
                except Exception as error:
                    failed.append(case[0])
                    message = "".join(traceback.format_exception(error))
                    print(f"FAILED {case[0]}:\n{message}", file=sys.stderr, flush=True)
                else:
                    for line in lines:
                        print(line, flush=True)
        except BaseException:
            # An interrupt must not wait for the queued examples to run.
            stop.set()
            pool.shutdown(wait=True, cancel_futures=True)
            raise
    if skipped:
        print(
            f"Skipped {len(skipped)} examples after a failure: {skipped}",
            file=sys.stderr,
            flush=True,
        )
    return failed


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "previous", type=Path, help="trusted binary from a previous release"
    )
    parser.add_argument("current", type=Path, help="new CRT binary")
    parser.add_argument("--data-dir", type=Path, default=Path("data/json"))
    parser.add_argument(
        "--previous-data-dir",
        type=Path,
        help="data for the previous binary (default: the same as --data-dir)",
    )
    parser.add_argument(
        "--case", action="append", help="limit to a named example, repeatable"
    )
    parser.add_argument(
        "-j",
        "--jobs",
        type=int,
        default=min(os.cpu_count() or 1, 16),
        help="examples to check at once (default: %(default)s)",
    )
    args = parser.parse_args()
    if args.jobs < 1:
        parser.error("--jobs must be at least 1")
    old, new, data, old_data = (
        path.resolve(strict=True)
        for path in (
            args.previous,
            args.current,
            args.data_dir,
            args.previous_data_dir or args.data_dir,
        )
    )
    data = {old: old_data, new: data}
    before, after = version(old), version(new)
    if before < 81 or before >= after:
        parser.error("choose a previous release from 0.81.0 onwards and a newer client")
    cases = list(examples(before))
    unknown = set(args.case or []) - {case[0] for case in cases}
    if unknown:
        parser.error(f"unsupported examples for 0.{before}.0: {sorted(unknown)}")
    print(f"Checking 0.{before}.0 to 0.{after}.0", flush=True)
    selected = [case for case in cases if not args.case or case[0] in args.case]
    if not selected or len({case[0] for case in selected}) != len(selected):
        parser.error("expected at least one uniquely named upgrade example")
    if args.jobs == 1:
        for case in selected:
            with TemporaryDirectory() as tmp:
                verify(Path(tmp), data, old, new, *case)
    else:
        failed = verify_all(selected, args.jobs, data, old, new)
        if failed:
            sys.exit(
                f"{len(failed)} of {len(selected)} checkpoint upgrades failed: {failed}"
            )
    print(
        f"Verified {len(selected)} checkpoint upgrades from 0.{before}.0 to 0.{after}.0."
    )


if __name__ == "__main__":
    main()
