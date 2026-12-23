#!/usr/bin/env python3
"""Generate BN saves, compare CRT imports and resume without the BN files.

Build with just build tiles --tests and cargo build --release --locked --features bn-sqlite.
On Linux, run python3 crates/scripts/native-save-smoke.py --bn-tests
out/build/linux-full/tests/cata_test-tiles. Repeat --case to select several scenarios.
Use --jobs N (-j N) to run N scenarios at once; the default fits CPUs and memory.
The cases in MAGIC load MagicalNights in BN and --magical-nights
in CRT. All worlds and checkpoints live in fresh temporary directories.
"""

import argparse
import hashlib
import json
import os
import re
import shutil
import sqlite3
import subprocess
import sys
import threading
import traceback
import zlib
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
from functools import cache
from pathlib import Path
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[2]
EVOLUTION = {"age_fresh": 0, "age_aged": 91, "age_year": 365, "age_paused": 365}
DEATH_FIELDS = {
    # The first hit on the grub or smoker misses at seed 317.
    "acid": ("fd_acid", "dd", 3, 3),
    "smoke": ("fd_smoke", "dd", 150, 175),
    "gas": ("fd_toxic_gas", "d", 150, 175),
    "haze": ("fd_fungal_haze", "d", 60, 100),
    "bile": ("fd_bile", "d", 14, 16),
}
# The case, the keys that land the killing blow and the pressure beside it.
# The first cut glances off the tank. The chain adds a second blast of 15.
BLASTS = {
    "cleaner": ("death_blasts", "d", 30),
    "raptor": ("death_blasts", "d", 10),
    "tank": ("death_blasts", "dd", 50),
    "light": ("death_blasts", "d", 20),
    "plates": ("death_armor", "d", 30),
    "siege": ("death_armor", "dd", 50),
    "chain": ("death_chain", "d", 45),
    "beam": ("death_beam", "d", 20),
}
# The case, the reported fire and the number of bodies that it leaves.
FLAMES = {
    "fuel": ("death_fire", "fizzled", 0),
    "spark": ("death_fire", "ignited", 0),
    "fuel_lit": ("death_fire", "exploded", 0),
    "burner": ("death_fire", None, 1),
    "fizzle": ("death_fire", None, 1),
    "flash": ("death_fire", "exploded", 0),
    "ember": ("burning", "exploded", 0),
}
BURSTS = ("death_blasts", "death_armor", "death_chain", "death_beam", "death_fire")
BILE = ("boomer", "huge", "boomer_goggles", "huge_goggles")
MAGIC = ("spells", "spell_rules")
# The BN test casts without a spell book. For CRT these stages teach the spell
# whose effect the next stage shows, with the keys that cast it. The shaman's
# and the trap spells have no range and flamebreath needs a component, so the
# script compares only their results. The Rust tests in spell_rules.rs cast them.
SPELLS = {
    "grasp_before": ("druid_veggrasp", "0s;.", "grasp_hit"),
    "roots_before": ("druid_rootstrike", "0s;.", "roots_hit"),
    "blast_before": ("acid_bomb", "0slll.", "blast_after"),
    "cone_before": ("cone_cold", "0slll.", "cone_after"),
    "line_before": ("lightning_bolt", "0slll.", "line_after"),
    "hostile_before": ("druid_veggrasp", "0s;;.", "hostile_after"),
    "everyone_before": ("gravity_well", "0s;;.", "everyone_after"),
    "others_before": ("jolt", "0s;;.", "others_after"),
    "mend_before": ("druidic_healing", "0s;.", "mend_allies"),
    "mend_allies": ("light_healing", "0s;.", "mend_all"),
    "conjure_before": ("vicious_tentacle", "0s.", "conjure_held"),
    "conjure_held": ("stonefist", "0s.", "conjure_bag"),
}

# The first CRT number of a body that BN left on the ground.
IMPORTED_BODY = 1 << 31
DEATH_SPAWNS = ("worm", "rats", "sealed", "split", "ally", "truce", "glob", "nymphs")
STAGES = {
    **{
        case: tuple(
            name + suffix
            for name, (home, *_) in (BLASTS | FLAMES).items()
            if home == case
            for suffix in ("_alive", "")
        )
        for case in BURSTS
    },
    "burning": (
        "burn_4",
        "burn_3",
        "burn_2",
        "burn_1",
        "burn_0",
        "burn_out",
        "smother_4",
        "smother_out",
        "ember_alive",
        "ember",
    ),
    "bile_release": tuple(name + suffix for name in BILE for suffix in ("_alive", "")),
    "field_kinds": (
        "every",
        *(
            f"cells_{level}_{time}"
            for level in (1, 2, 3)
            for time in ("start", "minute", "ten")
        ),
        "plume_start",
        "plume_minute",
        "plume_ten",
        "sources_start",
        "sources_burst",
        "sources_minute",
    ),
    "spell_rules": (
        *(
            f"{spell}_{time}"
            for spell in ("grasp", "roots", "flame")
            for time in ("before", "hit", "later")
        ),
        "acid_before",
        "acid_hit",
        "acid_out",
        "shock_before",
        "shock_hit",
        "wonder_before",
        "wonder_grasp",
        "wonder_heal",
        "wonder_beast",
        *(
            f"{shape}_{time}"
            for shape in ("blast", "cone", "line", "hostile", "everyone", "others")
            for time in ("before", "after")
        ),
        "mend_before",
        "mend_allies",
        "mend_all",
        "conjure_before",
        "conjure_held",
        "conjure_bag",
        "conjure_last",
        "conjure_gone",
        "conjure_after",
    ),
    "death_spawns": tuple(
        name + suffix for name in DEATH_SPAWNS for suffix in ("_alive", "")
    ),
    "death_fields": tuple(
        name + suffix for name in DEATH_FIELDS for suffix in ("_alive", "")
    ),
    "corpses": ("before", "after"),
    "live_explosive": (
        "ground_lit",
        "ground_late",
        "ground_out",
        "reloaded_lit",
        "reloaded_out",
        "carried_lit",
        "carried_late",
        "carried_out",
        "thrown_held",
        "thrown_down",
        "thrown_out",
        "zero_lit",
        "zero_once",
        "zero_out",
    ),
    "doctor": ("before", "offered", "active", "completed"),
    "horde": ("offer", "assigned", "nearby", "decoy", "slain", "reported"),
    "horde_linked": ("offer", "assigned"),
    "tracker": ("offer", "accepted", "joined", "reported", "badge"),
    "claims": ("zero", "even", "certain", "calm", "angry", "complete"),
    "vehicles": ("stopped", "moving", "tandem", "tandem-moving"),
    "fungus": (
        "hour_before",
        "hour_after",
        "six_before",
        "six_after",
        "combined",
        "treated",
        "ending",
        "zero",
        "expired",
    ),
    "filter": ("idle", "eyelids", "hood", "both", "ready", "gas", "haze"),
    "cowl": ("last", "primed", "empty", "layered", "ready", "spent"),
    "cables": ("isolated", "cycle", "draw", "separated", "detached"),
    "tanks": ("start", "mixed", "siphon_1", "siphon_2"),
    "tile_vars": ("tile_vars", "tile_vars_changed"),
    "wolves": ("offer", "assigned", "decoy", "nearby", "slain", "reported"),
    "cats": ("offer", "assigned", "decoy", "nearby", "reported"),
    "dog": ("offer", "assigned", "decoy", "nearby", "reported"),
    "jesse": (
        "offer",
        "assigned",
        "wolves",
        "slain",
        "offered",
        "accepted",
        "polyps",
        "ready",
        "reported",
    ),
    "jesse_full": ("ready", "reported"),
    "claire": ("offer", "assigned", "nearby", "reported"),
    "cat_carrier": ("nearby", "caught", "home"),
    "dog_area": ("offer", "assigned", "nearby", "decoy", "reported"),
    "dog_loss": ("decoy", "lost"),
    "mother": ("offer", "assigned", "nearby", "decoy", "slain", "reported"),
    "dog_return": (
        "offer",
        "assigned",
        "nearby",
        "following",
        "west_72",
        "west_192",
        "west_312",
        "home",
        "reported",
    ),
    "pet_tail": ("tail", "finished"),
    "pet_activity": (
        "first",
        "ready",
        "second",
        "third",
        "fourth",
        "done",
        "filled",
        "spilled",
        "overflow",
    ),
    "pet_multi": ("before", "bandages", "mixed_4", "crowded", "partial_1"),
    "mount_stairs": (
        "horse",
        "horse_ladder",
        "dog",
        "climbed",
        "blocked",
        "returned",
        "dog_ladder",
        "bee",
        "flew",
        "landed",
    ),
    "mount_push": ("aligned", "past", "offset", "declined"),
    "mount_melee": (
        "foot",
        "foot_attack",
        "fresh",
        "mounted",
        "attacked",
        "defended",
        "fallen",
        "refreshed",
        "shared",
        "projectiles",
    ),
    "husbandry": (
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
    ),
    "mechs": (
        "empty",
        "installed",
        "pilot",
        "walked",
        "crouched",
        "ran",
        "exited",
        "removed",
        "automatic",
        "burst",
        "contact",
        "strike",
        "protected",
        "lifter",
        "exposed",
        "charge_before",
        "charge_tick",
        "charge_full",
        "charge_idle",
        "wall_ready",
        "wall_impact",
        "collision_ready",
        "collision_impact",
        "intercepted",
    ),
    "robot_card": (
        "refused",
        "ready",
        "swiped",
        "installed",
        "pilot",
        "bot_ready",
        "bot_swiped",
    ),
    "pay_bot": (
        "neutral",
        "paid",
        "paid_later",
        "extended",
        "last_turn",
        "expired",
        "bag_paid",
        "bag_last",
        "bag_expired",
    ),
    "robot_off": (
        "hauler",
        "hauler_off",
        "mech",
        "mech_off",
        "turret",
        "turret_off",
        "drone",
        "drone_off",
    ),
    "robot_off_full": ("crowded", "crowded_off", "lava", "lava_off"),
    "robot_deploy": (
        "turret_hurt",
        "turret_item",
        "turret_back",
        "hauler_named",
        "hauler_item",
        "hauler_back",
        "blocked",
        "blocked_after",
        "drone",
        "drone_back",
        "hostile_item",
        "hostile_back",
    ),
    "robot_reload": (
        "half",
        "reloaded",
        "full",
        "unloaded",
        "reloaded_again",
        "reloaded_off",
    ),
    "turret_fire": (
        "friendly_start",
        "friendly_aim",
        "friendly_ready",
        "friendly_fired",
        "hostile_start",
        "hostile_aim",
        "hostile_ready",
        "hostile_fired",
        "empty_aim",
        "screened",
        "screened_wait",
        "adjacent",
        "adjacent_fired",
    ),
    "robot_salvage": (
        "emp_ready",
        "emp_destroyed",
        "loose",
        "magazines",
        "empty",
        "sealed",
        "tools",
    ),
    "robot_pulses": (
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
    ),
    "mount_fear": (
        "far",
        "limit",
        "refused",
        "hidden",
        "visible",
        "near",
        "fallen",
        "trained",
        "approached",
    ),
    "pet_horse": ("ready", "trained"),
    "pet_training": (
        "hungry",
        "unskilled",
        "ready",
        "training",
        "later",
        "paused",
        "resumed",
        "last",
        "done",
        "failed",
        "bonded",
        "maximum",
    ),
    "pet_play": ("before", "playing", "later", "paused", "resumed", "done"),
    "pet_food": (
        "before",
        "refused",
        "tamed",
        "declined",
        "refreshed",
        "trusted",
        "bonded",
        "last",
    ),
    "pet_armor": ("crowded", "before", "equipped", "removed", "resistant", "dead"),
    "pet_stash": ("before", "stone", "both", "selected", "restored", "empty"),
    "pet_bag": ("before", "attached", "removed", "loaded", "unpacked", "dead"),
    "pet_push": ("before", "blocked", "moved", "diagonal", "sparks"),
    "pet_orders": (
        "before",
        "named",
        "friendly",
        "quiet",
        "later",
        "alert",
        "wide",
        "limit",
    ),
    "dog_leash": (
        "before",
        "leashed",
        "tied",
        "untied",
        "leading",
        "held",
        "stopped",
        "returned",
        "first",
        "dead",
    ),
    "led_stairs": (
        "start",
        "up",
        "waited",
        "one",
        "paused",
        "two",
        "beside",
        "summit",
        "down",
        "reverse_one",
        "reverse_two",
        "loose",
        "below",
        "blocked",
        "behind",
    ),
    "dog_stairs": (
        "stairs",
        "up",
        "quiet",
        "waited",
        "far",
        "down",
        "sealed",
        "sealed_up",
        "occupied",
        "displaced",
    ),
    "dog_whistle": ("offer", "assigned", "nearby", "two", "three", "docile", "alert"),
    "dog_alone": ("offer", "assigned", "loaded", "nearby", "unloaded", "alone", "back"),
}
for case in EVOLUTION:
    STAGES[case] = ("offer", "assigned", "waiting", "nearby", "reloaded")
STAGES["spells"] = ("spell_before",) + tuple(
    f"{lesson}_{phase}"
    for lesson in ("new", "known")
    for phase in ("start", "paused", "resumed", "last", "done")
)
ROBOT_CASES = ("robot_card", "pay_bot", "robot_off", "robot_off_full", "robot_reload")
STATUS = {"yet_to_start": "offered", "in_progress": "active", "success": "completed"}


def say(text):
    print(text, flush=True)


def check(condition, message):
    if not condition:
        raise RuntimeError(message)


def run(command, directory, env=None):
    result = subprocess.run(
        command,
        cwd=directory,
        env=env,
        stdin=subprocess.DEVNULL,
        capture_output=True,
        timeout=900,
    )
    if result.returncode:
        detail = (result.stdout + result.stderr).decode(errors="replace")
        raise RuntimeError(f"{command!r} failed\n{detail}")
    return result.stdout


def generate(binary, root, case):
    # test_main removes --user-dir at startup. Never accept this path from the caller.
    home = root / case
    home.mkdir()
    (home / "data").symlink_to(
        (ROOT / "data").resolve(strict=True), target_is_directory=True
    )
    if case in (
        *BURSTS,
        "burning",
        "bile_release",
        "field_kinds",
        "spell_rules",
        "corpses",
        "dog_leash",
        "husbandry",
        "mechs",
        "robot_card",
        "pay_bot",
        "robot_off",
        "robot_off_full",
        "robot_deploy",
        "robot_reload",
        "turret_fire",
        "robot_pulses",
        "robot_salvage",
        "death_fields",
        "death_spawns",
        "live_explosive",
        "pet_orders",
        "pet_push",
        "pet_bag",
        "pet_stash",
        "pet_armor",
        "pet_horse",
        "pet_training",
        "pet_play",
        "pet_food",
        "tile_vars",
    ):
        (home / "gfx").symlink_to(
            (ROOT / "data").resolve(strict=True).parent / "gfx",
            target_is_directory=True,
        )
    env = dict(
        os.environ,
        HOME=str(home),
        XDG_CONFIG_HOME=str(home / "config"),
        XDG_CACHE_HOME=str(home / "cache"),
        XDG_DATA_HOME=str(home / "share"),
        SDL_VIDEO_DRIVER="offscreen",
        SDL_AUDIODRIVER="dummy",
        CATA_TEST_COMPUTE_ACCELERATION="cpu",
    )
    user = home / "bn-test-user"
    command = [binary, f"[crt_native_{case}]", "-w", "NoTests", "--rng-seed", "42"]
    if case in MAGIC:
        command.append("--mods=MagicalNights")
    run([*command, f"--user-dir={user}"], home, env)
    return user


def hashes(folder):
    return {
        p.relative_to(folder): hashlib.sha256(p.read_bytes()).digest()
        for p in folder.rglob("*")
        if p.is_file()
    }


def records(db):
    digest = hashlib.sha256()
    for row in db.execute(
        "SELECT path,parent,compression,data FROM files ORDER BY path"
    ):
        for value in row:
            part = value if isinstance(value, bytes) else repr(value).encode()
            digest.update(len(part).to_bytes(8, "little"))
            digest.update(part)
    return digest.digest()


def unpack(data):
    return json.loads(data.split(b"\n", 1)[1] if data.startswith(b"#") else data)


def copy_world(source, target, case):
    """Checkpoint only a disposable copy. Never discard an outstanding WAL."""
    shutil.copytree(source, target)
    path = target / "map.sqlite3"
    check(path.is_file(), f"no map database in {source}")
    with closing(sqlite3.connect(path)) as db:
        original = records(db)
        check(
            db.execute("PRAGMA wal_checkpoint(TRUNCATE)").fetchone()[0] == 0,
            "SQLite checkpoint failed",
        )
    with closing(
        sqlite3.connect(path.as_uri() + "?mode=ro&immutable=1", uri=True)
    ) as db:
        check(
            db.execute("PRAGMA quick_check").fetchall() == [("ok",)]
            and records(db) == original,
            "map database changed during checkpoint",
        )

        def read(key):
            row = db.execute(
                "SELECT compression,data FROM files WHERE path=?", (key,)
            ).fetchone()
            check(row, f"no {key} in {source}")
            codec, data = row
            check(codec in (None, "", "zlib"), f"unsupported compression {codec}")
            return unpack(zlib.decompress(data) if codec == "zlib" else data)

        cells = read("maps/3.3.0/100.100.0.map")
        if case == "cables":
            # The northern pair is across the y=2400 submap boundary.
            cells.extend(read("maps/3.3.0/100.99.0.map"))
        if case == "field_kinds":
            # The test area is south of the survivor's room. Its clouds drift
            # over the rest of the area that CRT imports.
            for (key,) in db.execute(
                "SELECT path FROM files WHERE path GLOB 'maps/*.0.map'"
            ).fetchall():
                x, y, _ = map(int, Path(key).stem.split("."))
                if (x, y) != (100, 100) and max(abs(x - 100), abs(y - 100)) <= 2:
                    cells.extend(read(key))
        if case == "tile_vars":
            # The room covers four map records. Two more tiles lie south of it.
            for name in ("99.99", "100.99", "99.100", "100.101"):
                cells.extend(read(f"maps/3.3.0/{name}.0.map"))
        return read("o.0.0")["npcs"], cells


def equipment(slot, actor, source):
    """Match physical gear by the live NPC's item IDs, including fitted clothing."""
    inventory = json.loads(slot.read_bytes())["game"]["state"]["world"]["inventory"]
    items = {item["object"]["id"]: item for item in inventory["cargo"]}
    gear = actor["gear"]
    clothing = [items[i]["object"] for i in gear["worn"]]
    check(
        sorted(
            (item["kind"], item.get("alterations", {}).get("fitted", False))
            for item in clothing
        )
        == sorted(
            (item["typeid"], "FIT" in item.get("item_tags", []))
            for item in source["worn"]
        ),
        "resident clothing or fit",
    )
    gun, raw = items[gear["weapon"]], source["weapon"]
    check(gun["object"]["kind"] == raw["typeid"], "resident weapon")
    check(gun["gun_condition"]["dirt"] == int(raw["item_vars"]["dirt"]), "weapon dirt")
    contents = raw["contents"]["items"]
    if "curammo" in raw:
        load = [raw["curammo"], raw["charges"]]
        check(
            [mod["kind"] for mod in gun["gun_mods"]] == [i["typeid"] for i in contents],
            "installed gun mods",
        )
    else:
        (magazine,) = contents
        check(gun["magazine"]["kind"] == magazine["typeid"], "installed magazine")
        (ammo,) = magazine["contents"]["items"]
        load = [ammo["typeid"], ammo["charges"]]
    check(gun["load"] == load, "resident ammunition")


def check_supplies(report, expected, carried):
    """Compare BN supply counts independently of the live CRT instance IDs."""
    instances = set()
    for kind, count in expected.items():
        objects = [item for item in report["item_instances"] if item["id"] == kind]
        check(len(objects) == count, f"physical {kind} count")
        if carried:
            check(
                report["inventory"].get(kind, 0) == count
                and all(
                    item["position"] is None and not item["equipped"]
                    for item in objects
                ),
                f"{kind} not delivered to inventory",
            )
        instances.update((kind, item["instance"]) for item in objects)
    return instances


def doctor(stage, report, player, npc, master):
    (actor,) = report["npcs"]
    journal = report["bn_import"]["missions"]
    contact = journal["contacts"][str(npc["id"])]
    check(
        actor["name"] == npc["name"] == "CRT Physician"
        and npc["myclass"] == "NC_DOCTOR",
        "physician identity",
    )
    check(journal["next_mission_id"] == master["next_mission_id"], "mission counter")
    for key in ("missions", "missions_assigned"):
        check(contact[key] == npc["chatbin"][key], key)
    check(
        actor["native_contact"]["completed"] == len(player["completed_missions"]),
        "completion count",
    )
    missions = [
        m
        for m in master["active_missions"]
        if m["npc_id"] == npc["id"]
        and m["type_id"] in ("MISSION_GET_SOFTWARE", "MISSION_GET_ZOMBIE_BLOOD_ANAL")
    ]
    check(len(missions) == (1 if stage == "before" else 2), "unexpected mission count")
    files = []
    for mission in missions:
        record = journal["records"][str(mission["uid"])]
        check(record["status"] == STATUS[mission["status"]], "mission status")
        for field in (
            "type_id",
            "npc_id",
            "item_id",
            "item_count",
            "follow_up",
            "value",
            "target",
            "deadline",
        ):
            check(record["terms"][field] == mission[field], f"mission {field}")
        if mission["status"] == "in_progress":
            files.append((mission["item_id"], mission["uid"]))
    check(
        files
        == [
            (f["file"], f["mission_uid"])
            for f in report.get("native_mission_files", [])
        ],
        "tagged software",
    )
    supplies = {
        kind: sum(item["typeid"] == kind for item in player["inv"])
        for kind in ("usb_drive", "vacutainer")
    }
    check_supplies(report, supplies, carried=True)
    return {m["type_id"]: m for m in missions}, supplies


def native_horde(stage, report, source, world, slot, play):
    """Keep saved spawn centers, active actors and the original UID separate."""
    master = unpack((world / "master.gsav").read_bytes())
    (job,) = [
        m
        for m in master["active_missions"]
        if m["type_id"] == "MISSION_KILL_HORDE_MASTER"
    ]
    uid = job["uid"]
    journal = report["bn_import"]["missions"]
    row = journal["records"][str(uid)]
    check(
        journal["native_horde"]
        and row["status"] == STATUS[job["status"]]
        and row["read_only"] == ("history" if stage == "reported" else None)
        and all(
            row["terms"][key] == job[key]
            for key in ("type_id", "target", "step", "npc_id", "value")
        )
        and journal["source_kills"] == source["kill_tracker"]["kills"]
        and journal["avatar"]["active_missions"] == source["player"]["active_missions"]
        and journal["avatar"]["completed_missions"]
        == source["player"]["completed_missions"],
        f"{stage} horde assignment",
    )
    initial = json.loads(slot.read_bytes())["game"]["compatibility"]["imported"]
    areas = [initial["nearby"], *initial["floors"]]
    states = [m for a in areas for m in a["actors"].get("states", [])]
    tagged = [m for m in states if m.get("mission") and m["mission"][0] == uid]
    live = [m for m in source["active_monsters"] if m["mission_id"] == uid]
    name = "Demonic Soul"
    if stage in ("offer", "reported", "slain"):
        check(not tagged and not live, f"{stage} horde leader returned")
    else:
        (leader,) = tagged
        check(
            leader["mission"] == [uid, [2676, 2411, 0]]
            and leader["name"] == name
            and leader["kind"] == "mon_zombie_master",
            f"{stage} horde leader",
        )
    if stage == "assigned":
        uri = (world / "map.sqlite3").as_uri() + "?mode=ro&immutable=1"
        with closing(sqlite3.connect(uri, uri=True)) as db:
            codec, data = db.execute(
                "SELECT compression,data FROM files WHERE path=?",
                ("maps/3.3.0/111.100.0.map",),
            ).fetchone()
        cells = unpack(zlib.decompress(data) if codec == "zlib" else data)
        markers = []
        for c in sorted(cells, key=lambda c: c["coordinates"][1::-1]):
            sx, sy, _ = c["coordinates"]
            for kind, count, x, y, _, mission, _, label in c["spawns"]:
                markers.extend(
                    [(kind, sx * 12 + x, sy * 12 + y, mission, label)] * count
                )

        def forest_actors(imported):
            (forest,) = [
                a for a in imported["floors"] if a["origin"] == [2592, 2352, 0]
            ]
            return forest["actors"]

        # Unvisited submaps roll overdue upgrades at import. Pause evolution in
        # a second copy to verify the exact original forms and collision rolls.
        paused = world.with_name("paused")
        shutil.copytree(world, paused)
        path = paused / "worldoptions.json"
        options = json.loads(path.read_bytes())
        (factor,) = [row for row in options if row["name"] == "MONSTER_UPGRADE_FACTOR"]
        clock = initial["missions"]["evolution"]
        check(
            clock["turn"] == source["turn"]
            and clock["calendar_start"] == source["calendar_start"]
            and clock["day_offset"] == master["evolution_day_offset"]
            and clock["factor"] == round(float(factor["value"]) * 100) > 0,
            "dormant horde clock",
        )
        factor["value"] = "0.00"
        path.write_text(json.dumps(options), encoding="utf-8")
        (avatar,) = paused.glob("*.sav")
        play("paused", ["--import-bn-world", avatar, "--seed", "317"], "")
        control = json.loads(slot.with_name("paused").read_bytes())["game"][
            "compatibility"
        ]["imported"]
        check(
            control["missions"]["evolution"] == {**clock, "factor": 0},
            "paused horde clock",
        )
        actors = forest_actors(initial)
        originals = forest_actors(control)["states"]
        spawned = actors["states"]
        check(len(markers) == len(spawned) > 3 and not live, "dormant horde size")
        used = set()
        for m, (kind, x, y, mission, label), original, (at, species, health) in zip(
            spawned, markers, originals, actors["monsters"], strict=True
        ):
            p = m["position"]
            actual = (2592 + p["x"], 2352 + p["y"])
            check(
                original["kind"] == kind
                and original["position"] == at == p
                and species == m["kind"]
                and m["evolution"]["last_updated"] == source["turn"]
                and m.get("mission") == original.get("mission")
                and m.get("mission", [-1])[0] == mission
                and m.get("name", "NONE") == original.get("name", "NONE") == label
                and m["spawn_center"]
                == original["spawn_center"]
                == {"x": x - 2592, "y": y - 2352}
                and max(abs(x - actual[0]), abs(y - actual[1])) <= 3
                and actual not in used,
                f"misplaced dormant horde member {kind} at {actual}",
            )
            check_spawn_evolution(f"dormant horde at {actual}", kind, m, health, clock)
            used.add(actual)
        check(
            any(
                m["kind"] != o["kind"] for m, o in zip(spawned, originals, strict=True)
            ),
            "dormant horde failed to age",
        )
    elif stage in ("nearby", "decoy", "slain", "reported"):
        expected = {
            tuple(m["pos_abs"]): (m["typeid"], m["hp"], m.get("unique_name", ""))
            for m in source["active_monsters"]
            if [m["pos_abs"][0] // 24, m["pos_abs"][1] // 24, m["pos_abs"][2]]
            == [111, 100, 0]
        }
        actual = {
            (m["position"][0] + 2616, m["position"][1] + 2352, 0): (
                m["id"],
                m["hp"],
                m.get("name", ""),
            )
            for m in report["monsters"]
            if 48 <= m["position"][0] < 72 and 48 <= m["position"][1] < 72
        }
        check(
            actual == expected
            and len(live) == int(stage in ("nearby", "decoy"))
            and sum(m[2] == name for m in actual.values())
            == {"nearby": 2, "decoy": 1, "slain": 0, "reported": 0}[stage]
            and job["step"] == int(stage in ("slain", "reported")),
            f"{stage} active horde or wrong target",
        )


def continue_horde(case, play, folder):
    """Accept on a fresh map, or resume with BN's own pending or active leader."""
    accepted = play("forest", ["--load", "offer"], '"a."m')
    check(
        accepted["elapsed_moves"] == 100 and accepted["npcs"][0]["duty"] == "follow",
        "horde acceptance",
    )
    for stage in ("forest", "assigned", "nearby", "decoy"):
        if not (folder / stage).is_file():
            continue
        report = play("again", ["--load", stage], "" if stage == "forest" else '"m')
        menu = report["community"]
        check(
            menu["native_objective"] == {"hunt": {"slain": 0, "total": 1}}
            and menu["horde_target"] == [111, 100, 0]
            and menu["horde_name"] == "Demonic Soul"
            and menu["quest"]["status"] == "active",
            f"{stage} active horde",
        )
        if stage == "forest":
            check(
                report == accepted
                and (folder / stage).read_bytes() == (folder / "again").read_bytes(),
                "horde regenerated",
            )
            world = json.loads((folder / stage).read_bytes())["game"]["state"]["world"]
            (zone,) = [a for a in world["zones"] if a["id"] == "bn/2592/2352/0"]
            check(
                len(zone["monsters"]) > 3
                and world["community"]["events"]["hordes"]["waves"]
                == [{"uid": 2, "at": 0}],
                "new horde not recorded on the forest map",
            )
    if case == "horde_linked":
        arrival = play("walk", ["--load", "offer"], "l" * 276 + "j" * 11)
        check(
            arrival["elapsed_moves"] == 28700
            and arrival["bn_import"]["current_position"] == [2676, 2411, 0]
            and not arrival["monsters"],
            "forest crossing before accepting",
        )
        check(
            play("again", ["--load", "walk"], "") == arrival, "forest crossing reload"
        )
        return
    ready = play("ready", ["--load", "slain"], '"m')
    check(
        ready["community"]["native_objective"] == "ready"
        and "horde_target" not in ready["community"],
        "leader still alive",
    )
    done = play("done", ["--load", "ready"], "c.")
    giver = done["npcs"][0]
    check(
        done["elapsed_moves"] == 100
        and giver["credit"] == 0
        and giver["quest"]["status"] == "completed"
        and not giver.get("other_quests")
        and done["community_report"]["completed"] == "MISSION_KILL_HORDE_MASTER"
        and done["community_report"]["received"] == 0
        and done["mission_opinions"]["1"]
        == dict(trust=12, fear=-1, value=27, anger=-2),
        "horde report or reward",
    )
    check(play("again", ["--load", "done"], "") == done, "horde report reload")


def native_tracker(stage, report, player, people, master):
    """Join both resident journals to the assignment and the player's follower IDs."""
    index = STAGES["tracker"].index(stage)
    jobs = {r["uid"]: r for r in master["active_missions"]}
    source = report["bn_import"]["missions"]
    avatar = source["avatar"]
    residents = {n["id"]: n for n in people}
    actors = {n["template"]: n for n in report["npcs"]}
    check(
        source["native_tracker"]
        and source["next_mission_id"] == master["next_mission_id"]
        and avatar["followers"]
        == player["followers"]
        == ([2, 3] if index >= 2 else [2])
        and avatar["active_missions"] == player["active_missions"]
        and avatar["completed_missions"] == player["completed_missions"]
        and avatar["failed_missions"] == player["failed_missions"] == []
        and len(actors) == len(residents) == (2 if index else 1),
        f"{stage} player journal and residents",
    )
    for uid in range(2, master["next_mission_id"]):
        raw, saved = jobs[uid], source["records"][str(uid)]
        check(
            raw["npc_id"] == saved["terms"]["npc_id"]
            and raw["type_id"] == saved["terms"]["type_id"]
            and STATUS[raw["status"]] == saved["status"]
            and saved["read_only"]
            == ("history" if raw["status"] == "success" else None),
            f"{stage} mission {uid}",
        )
    for uid, raw in residents.items():
        who = actors[f"bn_resident_{uid}"]
        contact = source["contacts"][str(uid)]
        check(
            who["name"] == raw["name"]
            and who["faction"] == raw["my_fac"]
            and who["credit"] == raw["op_of_u"]["owed"]
            and who["duty"] == ("follow" if uid in avatar["followers"] else "guard")
            and all(
                contact[k] == raw["chatbin"][k]
                for k in ("missions", "missions_assigned")
            ),
            f"{stage} resident {uid} and their current jobs",
        )
    recruit = source["records"]["3"]["terms"]
    check(
        recruit["target"]
        == jobs[3]["target"]
        == ([100, 100, 0] if index else [-(2**31)] * 3)
        and recruit["target_npc_id"] == jobs[3]["target_npc_id"] == (3 if index else -1)
        and jobs[3]["follow_up"] == "MISSION_KILL_HORDE_MASTER",
        f"{stage} cabin and recruit",
    )
    if index:
        check(
            residents[3]["abs_pos"] == [2411, 2411, 0]
            and actors["bn_resident_3"]["position"] == {"x": 59, "y": 59}
            and jobs[4]["type_id"] == "MISSION_JOIN_TRACKER"
            and jobs[4]["npc_id"] == 3,
            f"{stage} badge issuer and cabin position",
        )
    if index >= 3:
        check(
            actors["bn_resident_2"]["quest"]["native_uid"] == 5
            and jobs[5]["type_id"] == "MISSION_KILL_HORDE_MASTER",
            f"{stage} follow-up",
        )


def continue_tracker(play, initial):
    """The new ally can be reported even when there is no badge to deliver."""
    for stage, keys, elapsed in (
        ("offer", '"a."]a."c."n', 300),
        ("accepted", '"]a."c."n', 200),
        ("joined", '"c."n', 100),
    ):
        end = play("later", ["--load", stage], keys)
        hunter, tracker = end["npcs"]
        job = end["community"]["quest"]
        check(
            end["bn_import"]["missions"] == initial[stage]["bn_import"]["missions"]
            and end["elapsed_moves"] == elapsed
            and hunter["duty"] == tracker["duty"] == "follow"
            and hunter["credit"] == tracker["credit"] == 0
            and hunter["quest"]["native_uid"] == 3
            and hunter["quest"]["status"] == "completed"
            and tracker["quest"]["native_uid"] == 4
            and tracker["quest"]["status"] == "active"
            and "badge_deputy" not in end["inventory"]
            and job["id"] == "MISSION_KILL_HORDE_MASTER"
            and job["native_uid"]
            == initial["reported"]["npcs"][0]["quest"]["native_uid"]
            == 5
            and job["status"] == "offered"
            and job["followup_of"] == 3
            and end["community_report"]["received"] == 0,
            f"{stage} report the new follower separately from the badge",
        )
        check(play("again", ["--load", "later"], "") == end, f"{stage} recruit reload")


def native_claim(stage, report, avatar, npc, master):
    """Inspect the actual assigned kill quota, both speakers and the pending choice."""
    player = avatar["player"]
    (actor,) = report["npcs"]
    (uid,) = player["active_missions"]
    (job,) = [m for m in master["active_missions"] if m["uid"] == uid]
    kills = avatar["kill_tracker"]["kills"]["mon_zombie"]
    menu = report["community"]
    check(
        job["type_id"] == actor["quest"]["id"] == "MISSION_KILL_100_Z"
        and actor["quest"]["native_uid"] == uid == npc["chatbin"]["mission_selected"]
        and job["npc_id"] == npc["id"]
        and actor["name"] == npc["name"] == "CRT Hunter"
        and actor["credit"] == npc["op_of_u"]["owed"] == 97
        and actor["quest"]["status"] == STATUS[job["status"]] == "active"
        and actor["quest"]["kills"] == kills == (100 if stage == "complete" else 99)
        and job["kill_count_to_reach"] == job["monster_kill_goal"] == 100,
        f"{stage} assigned hunt",
    )
    if stage == "complete":
        check(menu["input"] == "complete" and "claim_chance" not in menu, "real kill")
        return

    def talk(speaker):
        return (
            speaker["int_cur"]
            + speaker["per_cur"]
            + 3 * speaker["skills"]["speech"]["level"]
        )

    score = 10 + talk(player) - talk(npc) + 8 * npc["op_of_u"]["trust"]
    chance = {"even": 50, "certain": 100}.get(stage, 0)
    check(
        menu["input"] == "claim_victory"
        and menu["claim_chance"] == min(100, max(0, score)) == chance,
        f"{stage} lie chance",
    )
    opinion = npc["op_of_u"]
    threshold = 20 + opinion["fear"] - npc["personality"]["aggression"]
    check((opinion["anger"] + 5 >= threshold) == (stage == "angry"), f"{stage} anger")


def continue_claims(play, initial):
    """Resolve the trial only after the original saves and maps have been removed."""
    for stage, start in initial.items():
        saved = stage + "-report"
        end = play(saved, ["--load", stage], ".")
        report = end["community_report"]
        (actor,) = end["npcs"]
        claim = report.get("claim")
        if stage == "complete":
            check(claim is None and report["input"] == "complete", "genuine completion")
            success = True
        else:
            chance = start["community"]["claim_chance"]
            success = claim["success"]
            practice = (100 - chance) // (10 if success else 7)
            check(
                report["input"] == "claim_victory"
                and claim
                == dict(
                    mission="MISSION_KILL_100_Z",
                    at=0,
                    chance=chance,
                    success=success,
                    practice=practice,
                )
                and (chance != 0 or not success)
                and (chance != 100 or success)
                and end["training"]["practice"].get("speech", 0) == practice,
                f"{stage} speech trial",
            )
            if not success:
                change = end["mission_opinions"]["1"]
                check(
                    [change[key] for key in ("trust", "value", "anger")] == [-5, -1, 5]
                    and actor["quest"]["status"] == "active"
                    and not actor["completed"]
                    and not report["completed"]
                    and bool(report.get("message")) == (stage != "angry"),
                    f"{stage} exposed claim",
                )
        check(
            end["elapsed_moves"] == report["moves"] == 100
            and actor["quest"]["kills"] == start["npcs"][0]["quest"]["kills"]
            and actor["hostile"] == (stage == "angry")
            and actor["credit"] == (250097 if success else 97)
            and (report["completed"] == "MISSION_KILL_100_Z") == success
            and end["bn_import"]["missions"]["source_kills"]
            == start["bn_import"]["missions"]["source_kills"],
            f"{stage} unchanged kills and payment",
        )
        check(end == play("checked", ["--load", saved], ""), f"{stage} restored report")


ANIMAL_JOBS = {
    "wolves": ("MISSION_ISHERWOOD_JESSE_1", "mon_wolf", 4, 8),
    "cats": ("MISSION_ISHERWOOD_CLAIRE_3", "mon_cat", 3, 6),
    "dog": ("MISSION_RESCUE_DOG", "mon_dog", 1, 1),
}


def animal_supplies(case, stage):
    live = stage != "offer"
    done = stage == "reported"
    return {
        "chicken_cage": int(case == "cats" and live),
        "dog_whistle": int(case == "dog" and live),
        "horse_tack": int(case == "wolves" and done),
        "isherwood_herbal_remedies": int(case == "cats" and done),
    }


def native_map_record(world, path):
    """Read one map or overmap record from the checkpointed database."""
    uri = (world / "map.sqlite3").as_uri() + "?mode=ro&immutable=1"
    with closing(sqlite3.connect(uri, uri=True)) as db:
        codec, data = db.execute(
            "SELECT compression,data FROM files WHERE path=?", (path,)
        ).fetchone()
    check(codec in (None, "", "zlib"), f"unexpected compression in {path}")
    return unpack(zlib.decompress(data) if codec == "zlib" else data)


def animal_spawns(world, job):
    """Read the selected city or forest tile from the already checkpointed copy."""
    x, y, z = job["target"]
    path = f"maps/{x // 32}.{y // 32}.{z}/{x}.{y}.{z}.map"
    cells = native_map_record(world, path)
    return [s for c in cells for s in c["spawns"] if s[5] == job["uid"]]


def native_animals(case, stage, report, avatar, people, world, slot):
    """Compare the actual mission UID, pending spawns, live animals and receipts."""
    mission, species, low, high = ANIMAL_JOBS[case]
    master = unpack((world / "master.gsav").read_bytes())
    player = avatar["player"]
    (job,) = [j for j in master["active_missions"] if j["type_id"] == mission]
    uid = job["uid"]
    (keeper,) = [p for p in people if p["id"] == job["npc_id"]]
    (giver,) = [
        n for n in report["npcs"] if n["template"] == f"bn_resident_{keeper['id']}"
    ]
    journal = report["bn_import"]["missions"]
    row = journal["records"][str(uid)]
    contact = journal["contacts"][str(keeper["id"])]
    active = stage not in ("offer", "reported")
    check(
        keeper["name"] == giver["name"] == "CRT Keeper"
        and row["status"] == STATUS[job["status"]]
        and all(
            row["terms"][key] == job[key]
            for key in ("type_id", "target", "step", "npc_id", "value", "follow_up")
        )
        and journal["avatar"]["active_missions"]
        == player["active_missions"]
        == ([uid] if active else [])
        and journal["avatar"]["completed_missions"]
        == player["completed_missions"]
        == ([uid] if stage == "reported" else [])
        and contact["missions_assigned"] == keeper["chatbin"]["missions_assigned"]
        and contact["missions"] == keeper["chatbin"]["missions"]
        and contact["mission_selected"] == keeper["chatbin"].get("mission_selected")
        and journal["source_kills"] == avatar["kill_tracker"]["kills"],
        f"{case} {stage} native journal",
    )
    if stage in ("nearby", "slain"):
        check(row["read_only"] is None, f"{case} {stage} marked objective unavailable")
    if row["read_only"] is None:
        check(
            giver["quest"]["native_uid"] == uid
            and giver["quest"]["status"] == row["status"],
            f"{case} {stage} wrong playable assignment",
        )
    tagged = [m for m in avatar["active_monsters"] if m["mission_id"] == uid]
    saved = json.loads(slot.read_bytes())["game"]["compatibility"]["imported"]["nearby"]
    states = saved["actors"].get("states", [])
    actual = {
        tuple(m["mission"][1]): (m["kind"], m["mood"]["friendly"])
        for m in states
        if m.get("mission") and m["mission"][0] == uid
    }
    expected = {tuple(m["pos_abs"]): (m["typeid"], m["friendly"] < 0) for m in tagged}
    check(
        actual == expected
        and len(actual) == len(tagged)
        and all(
            kind == species and friendly == (case == "dog")
            for kind, friendly in actual.values()
        ),
        f"{case} {stage} animal identity or friendliness",
    )
    pending = animal_spawns(world, job) if stage != "offer" else []
    if stage in ("assigned", "decoy"):
        (spawn,) = pending
        check(
            spawn[0] == species
            and low <= spawn[1] <= high
            and spawn[6] == (case == "dog")
            and not tagged
            and job["step"] == 0,
            f"{case} {stage} dormant group",
        )
    else:
        check(not pending, f"{case} {stage} consumed spawn reappeared")
    if stage == "decoy":
        if case == "wolves":
            check(journal["source_kills"].get(species) == 1, "unmarked wolf kill")
        else:
            check(
                any(m["kind"] == species and not m.get("mission") for m in states),
                f"{case} unrelated animal marked",
            )
    if stage in ("nearby", "slain", "reported"):
        killed = int(case == "wolves" and stage != "nearby")
        check(
            low <= len(tagged) + killed <= high and job["step"] == killed,
            f"{case} {stage} marked group or step",
        )
    items = animal_supplies(case, stage)
    check(
        all(
            sum(i["typeid"] == item for i in player["inv"]) == count
            for item, count in items.items()
        ),
        f"{case} {stage} native supplies",
    )
    check_supplies(report, items, carried=False)
    return len(tagged), pending[0][1] if pending else 0


def continue_animals(case, play, initial, counts):
    """After removing the BN inputs, report the hunt or rescue and reload it."""
    pack = counts["assigned"][1]
    left = pack - int(case == "wolves")
    check(
        counts["decoy"] == (0, pack)
        and counts["nearby"] == (pack, 0)
        and counts["reported"] == (left, 0)
        and (case != "wolves" or counts["slain"] == (left, 0)),
        f"{case} spawn counts, first marked kill or survivors",
    )
    ready = "slain" if case == "wolves" else "nearby"
    mission = ANIMAL_JOBS[case][0]
    end = play("animal-done", ["--load", ready], '"u.' if case == "dog" else '"c.')
    (actor,) = [n for n in end["npcs"] if n["name"] == "CRT Keeper"]
    native = initial["reported"]
    (expected,) = [n for n in native["npcs"] if n["name"] == "CRT Keeper"]
    outcome = end["community_report"]
    check(
        actor["quest"]["status"] == "completed"
        and actor["quest"]["id"] == outcome["completed"] == mission
        and actor["credit"] == expected["credit"] == 0
        and outcome["moves"] == end["elapsed_moves"] == 100
        and outcome["received"] == int(case != "dog")
        and end["reputation"] == native["reputation"]
        and end["mission_variables"] == native["mission_variables"],
        f"{case} native report or rewards",
    )
    who = str(actor["id"])
    base = end["mission_opinions"][who]
    waived = end.get("volunteer_opinions", {}).get(who, {})
    opinion = {
        key: base.get(key, 0) + waived.get(key, 0)
        for key in ("trust", "fear", "value", "anger")
    }
    # Independent rounding of sqrt(1000) gives 31 or 32 favor for rescue missions.
    check(
        opinion["trust"] in ((5,) if case == "wolves" else (7, 8))
        and all(
            opinion[key] == expected["native_contact"][key]
            for key in ("fear", "value", "anger")
        ),
        f"{case} final opinion",
    )
    if case == "wolves":
        check(len(actor.get("other_quests", [])) == 1, "missing second Jesse offer")
        (follow,) = actor["other_quests"]
        journal = native["bn_import"]["missions"]
        parent = actor["quest"]["native_uid"]
        keeper = journal["records"][str(parent)]["terms"]["npc_id"]
        (next_uid,) = journal["contacts"][str(keeper)]["missions"]
        check(
            follow["id"] == "MISSION_ISHERWOOD_JESSE_2"
            and follow["native_uid"] == next_uid
            and follow["followup_of"] == actor["quest"]["native_uid"]
            and follow["status"] == "offered",
            "second Jesse assignment",
        )
    check_supplies(end, animal_supplies(case, "reported"), carried=False)
    check(
        play("animal-restored", ["--load", "animal-done"], "") == end,
        f"{case} report changed after reload",
    )


JOURNEYS = ("jesse", "jesse_full", "claire")
JESSE_TWO = "MISSION_ISHERWOOD_JESSE_2"


def journey_keeper(report):
    (keeper,) = [n for n in report["npcs"] if n["name"] == "CRT Keeper"]
    return keeper


def carrier_reference(raw, initial):
    """Compare BN's cage payload before and after the trip, then the released animal."""
    evidence = {}
    for stage in (
        "nearby",
        "escaped",
        "caught",
        "home",
        "blocked",
        "released",
        "reported",
    ):
        (save,) = (raw / stage).glob("*.sav")
        data = unpack(save.read_bytes())
        player = data["player"]
        (cage,) = [i for i in player["inv"] if i["typeid"] == "chicken_cage"]
        variables = cage.get("item_vars", {})
        uid = journey_keeper(initial)["quest"]["native_uid"]
        live = [m for m in data["active_monsters"] if m["mission_id"] == uid]
        check(
            player["active_missions"] == ([] if stage == "reported" else [uid])
            and player["completed_missions"] == ([uid] if stage == "reported" else [])
            and not player["failed_missions"]
            and not data["kill_tracker"]["kills"],
            f"{stage} native carrier journal",
        )
        check(
            player["moves"] == (0 if stage == "escaped" else 100),
            f"{stage} native cage cost",
        )
        if stage in ("nearby", "escaped"):
            check(
                not variables and len(live) == 6, f"{stage} empty cage and full litter"
            )
            evidence[stage] = {
                "at": player["abs_pos"],
                "count": len(live),
                "cats": live,
            }
            continue
        if stage in ("caught", "home", "blocked"):
            cat = json.loads(variables["contained_json"])
            check(
                cat["typeid"] == "mon_cat"
                and cat["mission_id"] == uid
                and cat["hp"] > 0
                and cat["pos_abs"] not in [m["pos_abs"] for m in live]
                and len(live) == (5 if stage == "caught" else 0),
                f"{stage} native cat is inside the cage",
            )
        else:
            (cat,) = live
            check(
                not {"contained_json", "contained_name", "weight"} & variables.keys()
                and all(
                    cat[k] == evidence["home"]["cat"][k]
                    for k in ("typeid", "hp", "mission_id", "friendly")
                )
                and sum(
                    i["typeid"] == "isherwood_herbal_remedies" for i in player["inv"]
                )
                == int(stage == "reported"),
                f"{stage} native cat release and reward",
            )
        evidence[stage] = {
            "cat": cat,
            "at": player["abs_pos"],
            "count": len(live),
            "weight": int(variables.get("weight", 250_000)),
        }
    check(
        evidence["nearby"]["cats"] == evidence["escaped"]["cats"]
        and evidence["nearby"]["at"]
        == evidence["escaped"]["at"]
        == evidence["caught"]["at"]
        and evidence["caught"]["cat"] in evidence["escaped"]["cats"]
        and evidence["caught"]["cat"]
        == evidence["home"]["cat"]
        == evidence["blocked"]["cat"],
        "caged cat changed in transit",
    )
    return evidence


def check_carrier(stage, result, evidence, slot, original, *, imported=False):
    """Check one mission cat is either held or released, including after BN import."""
    ref = evidence[stage]
    cat = evidence["caught"]["cat"]
    uid = cat["mission_id"]
    held = stage in ("caught", "home", "blocked")
    game = json.loads(slot.read_bytes())["game"]
    (cage,) = [i for i in result["item_instances"] if i["id"] == "chicken_cage"]
    cats = [m for m in result["monsters"] if m["id"] == "mon_cat"]
    check(cage["weight_mg"] == ref.get("weight", 250_000), f"{stage} cage weight")
    trips = game["state"]["world"]["community"].get("cat_trips", {})
    if not imported and stage in ("escaped", "caught", "blocked", "released"):
        x, y = result["player"]
        ax, ay, _ = ref["at"]
        target = journey_keeper(result)["position"] if stage == "blocked" else None
        if target is None:
            tx, ty, _ = (ref["cat"] if stage == "released" else cat)["pos_abs"]
            target = {"x": x + tx - ax, "y": y + ty - ay}
        check(
            result["cat_report"]
            == {
                "outcome": "captured" if stage == "caught" else stage,
                "uid": uid,
                "cage": cage["instance"],
                "at": target,
                "one_in": 10 if stage in ("escaped", "caught") else None,
                "moves": 100 if stage == "escaped" else 0,
            },
            f"{stage} capture odds, action cost or selected target",
        )
    if stage == "escaped":
        check(
            str(uid) not in trips
            and not cage.get("caged_cat")
            and len(cats) == ref["count"]
            and result["field_target"]["action"] == "capture"
            and result["field_target"]["native_uid"] == uid
            and result["bn_import"]["current_position"] == ref["at"]
            and check_supplies(result, {"chicken_cage": 1}, carried=True) == original,
            "escape must leave the full litter and the original empty cage",
        )
        return
    trip = trips[str(uid)]
    marker = {"id": cat["typeid"], "native_uid": uid, "hp": cat["hp"]}
    check(
        trip["cage"] == cage["instance"]
        and trip["origin"] == cat["pos_abs"]
        and trip["hp"] == cat["hp"]
        and (trip["released"] is None) == held
        and cage.get("caged_cat") == (marker if held else None)
        and len(cats) == ref["count"]
        and result["bn_import"]["current_position"] == ref["at"]
        and check_supplies(result, {"chicken_cage": 1}, carried=True) == original,
        f"{stage} cat identity, cage or location",
    )
    if imported:
        journal = result["bn_import"]["missions"]
        (owner,) = game["compatibility"]["imported"]["caged_animals"]
        occupant = owner["cat"]
        check(
            occupant["hp"] == cat["hp"]
            and occupant["state"]["mission"] == [uid, cat["pos_abs"]]
            and occupant["state"]["kind"] == cat["typeid"]
            and journal["avatar"]["active_missions"] == [uid]
            and journey_keeper(result)["quest"]["native_uid"] == uid
            and journal["records"][str(uid)]["read_only"] is None,
            f"{stage} imported live cat and playable mission",
        )
    if stage in ("home", "blocked"):
        check(
            result["field_target"]["action"] == "release"
            and result["field_target"]["native_uid"] == uid
            and journey_keeper(result)["quest"]["status"] == "active",
            "return before opening the cage",
        )
    if not held:
        (released,) = cats
        px, py = result["player"]
        x, y, z = ref["at"]
        rx, ry = released["position"]
        check(
            released["hp"] == cat["hp"]
            and [x + rx - px, y + ry - py, z] == ref["cat"]["pos_abs"],
            f"{stage} released cat HP and chosen square",
        )


def continue_carrier(play, initial, evidence, folder):
    """Continue from the cabin, a filled cage or a save at the keeper's door."""
    check(
        initial["nearby"]["field_target"]["action"] == "capture",
        "missing cat beside the empty cage",
    )
    x, y, _ = evidence["caught"]["at"]
    hx, hy, _ = evidence["home"]["at"]
    walk = "k" * (y - hy) + "h" * (x - hx)
    # Cancel the preview, try the occupied west square, then place the cat to the east.
    steps = {
        "escaped": '"e.',
        "caught": '"e.',
        "home": walk,
        "blocked": '"el""eh.',
        "released": '"el.',
        "reported": '"c.',
    }
    costs = {"escaped": 100, "home": 100 * len(walk), "reported": 100}
    for origin, report in initial.items():
        original = check_supplies(report, {"chicken_cage": 1}, carried=True)
        current = origin
        if origin != "nearby":
            check_carrier(
                origin, report, evidence, folder / origin, original, imported=True
            )
        offset = 0 if origin == "nearby" else list(steps).index(origin) + 1
        tail = list(steps.items())[offset:]
        for stage, keys in tail:
            destination = f"cat-{origin}-{stage}"
            result = play(destination, ["--load", current], keys)
            check(
                result["elapsed_moves"] - report["elapsed_moves"]
                == costs.get(stage, 0),
                f"{origin} to {stage} cage action time",
            )
            check_carrier(stage, result, evidence, folder / destination, original)
            report = result
            current = destination
        check_supplies(result, {"isherwood_herbal_remedies": 1}, carried=False)
        check(
            result["community_report"]["completed"] == "MISSION_ISHERWOOD_CLAIRE_3"
            and play("carrier-restored", ["--load", current], "") == result
            and play("nonstop", ["--load", origin], "".join(keys for _, keys in tail))
            == result
            and (folder / "nonstop").read_bytes() == (folder / current).read_bytes(),
            f"carrier journey and uninterrupted report differ from {origin}",
        )


def native_journey(case, stage, report, avatar, people, world, slot):
    """Check both IDs when a second assignment reuses the previous hunt's forest."""
    source = report["bn_import"]["missions"]
    player = avatar["player"]
    master = unpack((world / "master.gsav").read_bytes())
    (keeper,) = [p for p in people if p["name"] == "CRT Keeper"]
    contact = source["contacts"][str(keeper["id"])]
    live = journey_keeper(report)
    check(
        source["next_mission_id"] == master["next_mission_id"]
        and source["source_kills"] == avatar["kill_tracker"]["kills"]
        and all(
            source["avatar"][k] == player[k]
            for k in ("active_missions", "completed_missions", "failed_missions")
        )
        and all(
            contact[k] == keeper["chatbin"].get(k)
            for k in ("missions", "missions_assigned", "mission_selected")
        )
        and live["credit"] == keeper["op_of_u"]["owed"] == 0,
        f"{case} {stage} keeper and journal",
    )
    if case == "claire":
        if stage != "reported":
            check(live["quest"] is not None, f"{stage} Claire assignment unavailable")
        return native_animals("cats", stage, report, avatar, people, world, slot)
    jobs = {
        j["type_id"]: j
        for j in master["active_missions"]
        if j["npc_id"] == keeper["id"]
        and j["type_id"] in (ANIMAL_JOBS["wolves"][0], JESSE_TWO)
    }
    first = jobs[ANIMAL_JOBS["wolves"][0]]
    second = jobs.get(JESSE_TWO)
    check(
        first["follow_up"] == JESSE_TWO
        and (second is not None) == (first["status"] == "success")
        and (
            not second
            or first["uid"] + 1 == second["uid"] == master["next_mission_id"] - 1
        ),
        f"{stage} Jesse follow-up allocated once",
    )
    saved = json.loads(slot.read_bytes())["game"]["compatibility"]["imported"]["nearby"]
    states = saved["actors"].get("states", [])
    pending = 0
    for job in jobs.values():
        uid = job["uid"]
        row = source["records"][str(uid)]
        done = job["status"] == "success"
        check(
            row["status"] == STATUS[job["status"]]
            and row["read_only"] == ("history" if done else None)
            and all(
                row["terms"][k] == job[k]
                for k in ("type_id", "npc_id", "step", "target", "follow_up", "value")
            )
            and (
                done
                or (
                    live["quest"]["native_uid"] == uid
                    and live["quest"]["status"] == row["status"]
                )
            ),
            f"{case} {stage} mission {uid}",
        )
        tagged = sorted(
            (m["pos_abs"], m["typeid"])
            for m in avatar["active_monsters"]
            if m["mission_id"] == uid
        )
        check(
            tagged
            == sorted(
                (m["mission"][1], m["kind"])
                for m in states
                if m.get("mission") and m["mission"][0] == uid
            ),
            f"{stage} exact live pack {uid}",
        )
        if not done:
            if stage in ("assigned", "accepted"):
                (spawn,) = animal_spawns(world, job)
                wolf = stage == "assigned"
                check(
                    job["target"] == [116, 100, 0]
                    and spawn[0] == ("mon_wolf" if wolf else "mon_flying_polyp")
                    and (4 <= spawn[1] <= 8 if wolf else 3 <= spawn[1] <= 6)
                    and not spawn[6]
                    and not tagged,
                    f"{stage} forest spawn {uid}",
                )
                pending = spawn[1]
            elif stage in ("wolves", "polyps"):
                check(not animal_spawns(world, job), f"{stage} requeued pack")
    tack = sum(i["typeid"] == "horse_tack" for i in player["inv"])
    check(tack == int(second is not None), f"{stage} native saddle issued once")
    check_supplies(report, {"horse_tack": tack}, carried=False)
    if stage == "reported":
        horse = [m for m in avatar["active_monsters"] if m["typeid"] == "mon_horse"]
        check(len(horse) == int(case == "jesse"), f"{case} native horse count")
        if horse:
            (pet,) = horse
            check(
                pet["unique_name"] == "Steve"
                and pet["friendly"] == -1
                and pet["mission_id"] == -1
                and "pet" in pet["effects"]
                and "pacified" not in pet["effects"]
                and pet["pos_abs"] == [2403, 2400, 0],
                "original Steve position and allegiance",
            )
    return (
        pending,
        sum(m["mission_id"] == first["uid"] for m in avatar["active_monsters"]),
        sum(m["mission_id"] == second["uid"] for m in avatar["active_monsters"])
        if second
        else 0,
    )


def continue_journey(case, play, initial, counts):
    """Accept the saved offers, then compare reports with BN after deleting its files."""

    def accept(start, keys, expected, elapsed):
        result = play("accepted-here", ["--load", start], keys)
        giver = journey_keeper(result)
        goal = journey_keeper(initial[expected])["quest"]
        quests = [giver["quest"], *giver.get("other_quests", [])]
        (job,) = [q for q in quests if q["native_uid"] == goal["native_uid"]]
        check(
            job["status"] == "active"
            and job["id"] == goal["id"]
            and result["bn_import"]["missions"]
            == initial["slain" if start == "horse-tack" else start]["bn_import"][
                "missions"
            ]
            and result["elapsed_moves"] == elapsed
            and result["community_report"]["moves"] == 100,
            f"{case} accept {start}",
        )
        check_supplies(
            result,
            {
                "chicken_cage": int(case == "claire"),
                "horse_tack": int(expected == "accepted"),
            },
            carried=False,
        )
        check(
            play("reloaded", ["--load", "accepted-here"], "") == result,
            f"{case} accepted {start} reload",
        )

    if case != "jesse_full":
        accept("offer", '"a.', "assigned", 100)
    if case == "claire":
        check(
            counts["assigned"][1] == counts["nearby"][0] == counts["reported"][0],
            "Claire live cats after reporting",
        )
    if case == "jesse":
        check(
            counts["assigned"][0] == counts["wolves"][1] == counts["polyps"][1] + 1
            and counts["accepted"][0] == counts["polyps"][2],
            "Jesse mixed packs",
        )
        first = play("horse-tack", ["--load", "slain"], '"c.')
        giver = journey_keeper(first)
        (follow,) = giver["other_quests"]
        check(
            follow["id"] == JESSE_TWO
            and giver["quest"]["status"] == "completed"
            and follow["status"] == "offered"
            and follow["followup_of"] == giver["quest"]["native_uid"]
            and follow["native_uid"]
            == journey_keeper(initial["offered"])["quest"]["native_uid"],
            "Jesse second offer",
        )
        accept("horse-tack", '"na.', "accepted", 200)
        accept("offered", '"a.', "accepted", 100)
    check_journey_report(case, play, initial)


def check_journey_report(case, play, initial):
    """A full stable affects only the pet, while mission completion still persists."""
    ready = "nearby" if case == "claire" else "ready"
    end = play("journey-done", ["--load", ready], '"c.')
    actor = journey_keeper(end)
    native = initial["reported"]
    check(
        actor["quest"]["status"] == "completed"
        and actor["quest"]["id"] == end["community_report"]["completed"]
        and actor["credit"] == 0
        and end["elapsed_moves"] == 100
        and end["reputation"] == native["reputation"]
        and end["mission_variables"] == native["mission_variables"],
        f"{case} report and recruitment variables",
    )
    check_supplies(
        end,
        animal_supplies("cats" if case == "claire" else "wolves", "reported"),
        carried=False,
    )
    expected = journey_keeper(native)["native_contact"]
    change = end["mission_opinions"][str(actor["id"])]
    before = journey_keeper(initial[ready])["native_contact"]
    check(
        all(
            before[key] + change.get(key, 0) == expected[key]
            for key in ("fear", "value", "anger")
        )
        and change["trust"] in ((7, 8) if case == "claire" else (7,)),
        f"{case} report opinion",
    )
    pets = end["mission_pets"]
    check(
        len(pets)
        == int(case == "jesse")
        == sum(m["id"] == "mon_horse" for m in end["monsters"])
        == len(end["mission_rewards"]["pets"]),
        f"{case} placed pet count",
    )
    if pets:
        (pet,) = pets
        (original,) = [m for m in native["monsters"] if m["id"] == "mon_horse"]
        check(
            pet["id"] == original["id"]
            and pet["name"] == original["name"] == "Steve"
            and pet["hp"] == original["hp"]
            and [pet["at"]["x"], pet["at"]["y"]] == original["position"],
            "named horse at the one free stall",
        )
    check(
        play("journey-restored", ["--load", "journey-done"], "") == end,
        f"{case} restored settlement",
    )


ESCORTS = ("dog_return", "dog_whistle", "dog_alone", "dog_stairs")
CITY_JOBS = ("dog_area", "dog_loss", "mother", *ESCORTS, *EVOLUTION)


@cache
def evolution_catalog():
    """Read the BN monster and group files once, including JSONC trailing commas."""

    def load(path):
        raw = path.read_text(encoding="utf-8")
        return json.loads(
            re.sub(r",(?=\s*[}\]])", "", raw) if path.suffix == ".jsonc" else raw
        )

    data = ROOT / "data/json"
    monsters = {
        row.get("id", row.get("abstract")): row
        for path in (data / "monsters").iterdir()
        if path.suffix in (".json", ".jsonc")
        for row in load(path)
        if row.get("type") == "MONSTER"
    }
    groups = {}
    for name in ("zombie_upgrades.jsonc", "zombies.json"):
        for row in load(data / "monstergroups" / name):
            if row["type"] == "monstergroup":
                groups[row["name"]] = row
    return monsters, groups


@cache
def monster_upgrades(base):
    """Follow only the upgrade paths reachable from this exact BN spawn."""
    monsters, groups = evolution_catalog()
    pending = [base]
    choices = {}
    while pending:
        kind = pending.pop()
        if kind in choices:
            continue
        lineage = [monsters[kind]]
        while parent := lineage[-1].get("copy-from"):
            lineage.append(monsters[parent])
        hp = lineage[-1]["hp"]
        upgrade = {}
        for row in reversed(lineage):
            hp = row.get("hp", hp)
            hp = int(hp * row.get("proportional", {}).get("hp", 1))
            hp += row.get("relative", {}).get("hp", 0)
            upgrade = row.get("upgrades", upgrade) or {}
        choices[kind] = (hp, upgrade.get("half_life"))
        if "into" in upgrade:
            pending.append(upgrade["into"])
        elif "into_group" in upgrade:
            group = groups[upgrade["into_group"]]
            pending.append(group["default"])
            pending.extend(
                mon["monster"] for mon in group["monsters"] if mon["freq"] > 0
            )
    return choices


def check_evolution(case, stage, source, master, world, imported, actor, original):
    """Compare exact live clocks and check pending rolls against BN's allowed range."""
    options = {
        row["name"]: row["value"]
        for row in json.loads((world / "worldoptions.json").read_bytes())
    }
    factor = float(options["MONSTER_UPGRADE_FACTOR"])
    day = (source["turn"] - source["calendar_start"]) // 86400
    # The ordinary mother job is assigned in the default summer world.
    if case == "mother":
        age = 91
    else:
        age = 0 if stage == "assigned" else EVOLUTION[case]
    check(
        day == age
        and factor == (0 if case == "age_paused" else 2)
        and imported["missions"]["evolution"]
        == {
            "turn": source["turn"],
            "calendar_start": source["calendar_start"],
            "day_offset": master["evolution_day_offset"],
            "factor": round(100 * factor),
            "max_iters": int(options["EVOLVE_MAX_ITERS"]),
            "always_evolve": options["ALWAYS_EVOLVE"] == "true",
            "animal_scaling": int(
                options["ANIMAL_LIFE_CYCLE_SCALING"].removesuffix("%")
            ),
            "season_days": int(options["SEASON_LENGTH"]),
        },
        f"{case} {stage} age and world settings",
    )
    evolution = actor["evolution"]
    due = evolution["upgrade_time"]
    enabled = evolution["upgrades"]
    check(
        evolution["last_updated"]
        == (original["last_updated"] if original is not None else source["turn"]),
        f"{case} {stage} monster action clock",
    )
    kind = actor["kind"]
    (health,) = [
        hp
        for area in [imported["nearby"], *imported["floors"]]
        for at, species, hp in area["actors"]["monsters"]
        if species == kind
        and area["origin"][2] == 0
        and [area["origin"][0] + at["x"], area["origin"][1] + at["y"]] == [2796, 2412]
    ]
    if original is not None:
        check(
            due == original["upgrade_time"]
            and enabled == original["upgrades"]
            and health == original["hp"],
            f"{case} {stage} sampled evolution clock",
        )
        return
    check_spawn_evolution(
        f"{case} {stage}",
        "mon_zombie",
        actor,
        health,
        imported["missions"]["evolution"],
    )


def check_spawn_evolution(label, base, actor, health, clock):
    """Check the species, HP and deadline allowed for an unmaterialized spawn."""
    kind = actor["kind"]
    evolution = actor["evolution"]
    due = evolution["upgrade_time"]
    enabled = evolution["upgrades"]
    factor = clock["factor"] / 100
    day = (clock["turn"] - clock["calendar_start"]) // 86400 + clock["day_offset"]
    choices = monster_upgrades(base)
    check(kind in choices, f"{label} unreachable species {base} -> {kind}")
    expected, half_life = choices[kind]
    check(
        health == expected and (day > 0 and factor > 0 or kind == base),
        f"{label} reachable species and health",
    )
    if factor == 0:
        valid = enabled == (half_life is not None) and due == -1
    elif enabled:
        limit = clock["max_iters"] * int((half_life or 0) * factor) + 1
        base_day = 0 if kind == base else day
        valid = half_life is not None and day < due <= base_day + limit
    else:
        valid = (kind == base and due == -1) or (kind != base and 0 < due <= day)
    check(valid, f"{label} possible upgrade date for {kind}")


def native_city(case, stage, report, source, people, world, slot):
    """Compare a tagged city spawn with its living, upgraded or deceased counterpart."""
    mother = case == "mother" or case in EVOLUTION
    task = "MISSION_KILL_ZOMBIE_MOM" if mother else "MISSION_RESCUE_DOG"
    master = unpack((world / "master.gsav").read_bytes())
    (job,) = [
        j for j in master["active_missions"] if j["type_id"] == task and j["uid"] == 2
    ]
    uid = job["uid"]
    (keeper,) = [p for p in people if p["id"] == job["npc_id"]]
    if case in ESCORTS:
        check(keeper["abs_pos"] == [2399, 2400, 0], f"{case} {stage} keeper moved")
    journal = report["bn_import"]["missions"]
    row = journal["records"][str(uid)]
    contact = journal["contacts"][str(keeper["id"])]
    history = stage in ("reported", "lost")
    status = "failed" if job["status"] == "failure" else STATUS[job["status"]]
    check(
        row["status"] == status
        and row["read_only"] == ("history" if history else None)
        and all(
            row["terms"][k] == job[k]
            for k in ("type_id", "npc_id", "step", "target", "value")
        )
        and journal["source_kills"] == source["kill_tracker"]["kills"]
        and journal["next_mission_id"] == master["next_mission_id"]
        and all(
            journal["avatar"][k] == source["player"][k]
            for k in ("active_missions", "completed_missions", "failed_missions")
        )
        and all(
            contact[k] == keeper["chatbin"].get(k)
            for k in ("missions", "missions_assigned", "mission_selected")
        ),
        f"{case} {stage} native status and UID",
    )
    if not history:
        quest = journey_keeper(report)["quest"]
        check(
            quest["native_uid"] == uid and quest["status"] == status,
            f"{case} {stage} playable assignment",
        )
    items = {"dog_whistle": int(not mother and stage != "offer")}
    check(
        sum(i["typeid"] == "dog_whistle" for i in source["player"]["inv"])
        == items["dog_whistle"],
        f"{stage} original whistle",
    )
    check_supplies(report, items, carried=False)
    imported = json.loads(slot.read_bytes())["game"]["compatibility"]["imported"]
    tagged = [
        m
        for area in [imported["nearby"], *imported["floors"]]
        for m in area["actors"].get("states", [])
        if m.get("mission") and m["mission"][0] == uid
    ]
    live = [m for m in source["active_monsters"] if m["mission_id"] == uid]
    if stage in ("offer", "slain", "lost") or (mother and stage == "reported"):
        check(
            not tagged and not live, f"{case} {stage} missing or dead target reappeared"
        )
        if stage == "lost":
            check(
                journal["avatar"]["failed_missions"] == [uid]
                and contact["missions_assigned"] == [uid]
                and job["step"] == 0,
                "failed rescue stays assigned pending acknowledgement",
            )
        return
    (actor,) = tagged
    position = [2796, 2412, 0]
    archived = stage in ("unloaded", "alone")
    original = None
    if stage in ("assigned", "waiting"):
        (spawn,) = animal_spawns(world, job)
        kind = spawn[0]
        name = spawn[7] if mother else ""
        check(
            not live
            and job["target"] == [116, 100, 0]
            and kind == ("mon_zombie" if mother else "mon_dog")
            and spawn[1:7] == [1, 0, 0, -1, uid, not mother]
            and (not mother or name not in ("", "NONE")),
            f"{case} chosen house spawn",
        )
    else:
        if archived:
            records = native_map_record(world, "o.0.0")["monster_map"]
            ((submap, original),) = [
                (at, m)
                for at, m in zip(records[::2], records[1::2], strict=True)
                if m["mission_id"] == uid
            ]
            check(
                not live and not animal_spawns(world, job) and submap == [233, 201, 0],
                f"{stage} dormant dog was duplicated",
            )
        else:
            (original,) = live
        if case in ("dog_return", "dog_stairs"):
            position = original["pos_abs"]
        if case == "dog_stairs":
            native_stair_dogs(stage, source, report, imported)
        if case in ESCORTS:
            docile = "docile" in original["effects"]
            check(
                actor.get("archived", False) == archived
                and actor.get("docile", False)
                == docile
                == (stage in ("docile", "quiet", "waited", "far"))
                and original["hp"] == 30
                and "pet" not in original["effects"],
                f"{case} {stage} dog condition",
            )
            if case == "dog_whistle":
                (dog,) = [m for m in report["monsters"] if m["id"] == "mon_dog"]
                check(
                    dog.get("docile", False) == docile,
                    f"{stage} whistle state",
                )
        kind, name = original["typeid"], original["unique_name"]
        check(
            original["pos_abs"] == position
            and original["friendly"] == (0 if mother else -1),
            f"{stage} original marked resident",
        )
    if mother:
        check_evolution(case, stage, source, master, world, imported, actor, original)
        if original is None:
            kind = actor["kind"]
    check(
        actor["mission"] == [uid, position]
        and actor["kind"] == kind
        and (actor.get("name") or "") == name
        and actor["mood"]["friendly"] == (not mother),
        f"{case} {stage} city actor position and identity",
    )
    if stage == "decoy":
        check(
            job["step"] == 0 and journal["source_kills"][kind] == 1,
            f"{case} same-name decoy",
        )


def pet_bag(report):
    (dog,) = stair_dogs(report)
    return dog["bag"]


def bag_ground(report):
    x, y = report["player"]
    return sorted(
        (i["id"], i["position"][0] - x, i["position"][1] - y)
        for i in report["item_instances"]
        if i["position"] is not None
    )


def pet_duration(dog, effect):
    rows = dog["effects"].get(effect)
    if not rows:
        return 0
    (row,) = rows.values()
    return row["duration"]


def multi_supplies(report):
    """Ammo uses rounds, food uses portions and bandages use ordinary charges."""
    return sorted(
        (it["id"], it["pack_charges"])
        for it in report["item_instances"]
        if not it["equipped"] and it["position"] is None
    )


def multi_contents(report):
    return [
        (it["kind"], it["count"], it["weight_mg"], it["volume_ml"])
        for it in pet_bag(report)["contents"]
    ]


def native_pet_multi(stage, report, source, ground=()):
    """Use BN charge counts to check every slot, including duplicate items."""
    (dog,) = source["active_monsters"]
    bag = pet_bag(report)
    weight = {
        "fanny": 272000,
        "bandages": 70000,
        "9mm": 7000,
        "chocolate": 34000,
        "rope_6": 216000,
        "rock": 500000,
    }
    stack = {"bandages": 9, "9mm": 50, "chocolate": 3}
    expected = []
    for item in dog["inv"]:
        kind = item["typeid"]
        n = 1 if kind == "fanny" else item["charges"]
        batch = stack.get(kind, 1)
        ml = 360 if kind == "rope_6" else (250 * n + batch - 1) // batch
        expected.append((kind, n, weight[kind] * n, ml))
    check(
        multi_contents(report) == expected
        and bag["kind"] == dog["storage_item"]["typeid"] == "fanny"
        and bag["native_bag"]
        and bag["capacity_ml"] == 3000
        and bag["weight_mg"] == 272000 + sum(row[2] for row in expected)
        and bag["volume_ml"] == sum(row[3] for row in expected)
        and [entry["slot"] for entry in bag["contents"]]
        == [{"native": i} for i in range(len(expected))]
        and multi_supplies(report)
        == sorted((it["typeid"], it["charges"]) for it in source["player"]["inv"])
        and stash_floor(report) == sorted(ground),
        f"{stage} partial stacks, cargo weight, volume and remaining supplies",
    )


def stash_floor(report):
    x, y = report["player"]
    return sorted(
        (
            item["id"],
            item["pack_charges"],
            item["position"][0] - x,
            item["position"][1] - y,
        )
        for item in report["item_instances"]
        if item["position"] is not None
    )


def native_pet_activity(stage, report, source, cells):
    """Resolve each queued BN item reference and compare the exact live balance."""
    player = source["player"]
    (dog,) = source["active_monsters"]
    x, y, z = player["abs_pos"]
    ground = []
    for cell in cells:
        sx, sy, sz = cell["coordinates"]
        pile = cell.get("items", [])
        for index in range(0, len(pile), 3):
            dx, dy, items = pile[index : index + 3]
            ground.extend(
                (item["typeid"], item["charges"], sx * 12 + dx - x, sy * 12 + dy - y)
                for item in items
                if sz == z
            )
    native_pet_multi(stage, report, source, ground)
    job = player["activity"]
    task = report["movement"].get("pet_stash_activity")
    if stage in ("done", "overflow", "finished"):
        check(
            task is None
            and job["type"] == "ACT_NULL"
            and not pet_duration(dog, "ai_waiting"),
            f"{stage} finished stash",
        )
        return
    actor = job["actor"]["actor_data"]
    target = [
        n + offset for n, offset in zip(player["abs_pos"], actor["relpos"], strict=True)
    ]
    # Each inventory stack in this fixture has a different kind. BN safe
    # references are u64 values, independent of the IDs assigned by CRT.
    source_items = player["inv"] + player["worn"]
    by_id = {item["id"]: item["typeid"] for item in source_items if "id" in item}
    carried = {
        item["id"]: item["instance"]
        for item in report["item_instances"]
        if item["position"] is None
    }
    items = [
        dict(id=carried[by_id[ref]], kind=by_id[ref], quantity=quantity, moves=moves)
        for ref, quantity, moves in actor["items"]
    ]
    check(
        job["type"] == job["actor"]["actor_type"] == "ACT_STASH"
        and target == dog["pos_abs"]
        and len(carried) == len(source_items)
        and task
        == dict(
            at=target,
            credit=player["moves"],
            waiting_seconds=pet_duration(dog, "ai_waiting"),
            remaining_moves=sum(item["moves"] for item in items),
            items=items,
        ),
        f"{stage} queued stacks, target, credit or waiting duration",
    )


def continue_pet_tail(play, initial):
    """The two zero-cost entries follow a 250-move takeoff in the same tick."""
    task = initial["tail"]["movement"]["pet_stash_activity"]
    result = play("detached", ["--load", "tail"], "_x")
    expected = initial["finished"]
    check(
        task["credit"] == 100
        and [item["moves"] for item in task["items"]] == [250, 0, 0]
        and result["elapsed_moves"] == 0
        and "pet_stash_activity" not in result["movement"]
        and multi_contents(result) == multi_contents(expected)
        and multi_supplies(result) == multi_supplies(expected)
        and not any(item["id"] == "fanny" for item in result["item_instances"])
        and not stash_floor(result)
        and play("restored", ["--load", "detached"], "") == result,
        "the worn bag or its free contents were charged twice or left behind",
    )


def continue_pet_activity(play, initial, folder):
    """Compare positive and negative credit, interrupted transfers and spills."""

    def state(report):
        task = report["movement"].get("pet_stash_activity")
        if task:
            # IDs can differ when a saved ground pile was imported first.
            task = {
                **task,
                "items": [
                    (i["kind"], i["quantity"], i["moves"]) for i in task["items"]
                ],
            }
        return (
            task,
            multi_contents(report),
            multi_supplies(report),
            stash_floor(report),
            leash_state(report),
        )

    for start, stage, moves in (
        ("first", "second", 100),
        ("ready", "second", 0),
        ("second", "third", 100),
        ("third", "fourth", 100),
        ("filled", "spilled", 100),
    ):
        result = play("tick-" + start, ["--load", start], "_x")
        check(
            result["elapsed_moves"] == moves and state(result) == state(initial[stage]),
            f"{start} stash tick or move credit",
        )
    for start, finish in (("first", "done"), ("filled", "overflow")):
        direct = play("direct", ["--load", start], "_x_y")
        resumed = play("resumed", ["--load", "tick-" + start], "_y")
        check(
            direct == resumed == play("single", ["--load", start], "_y")
            and direct["elapsed_moves"] == 400
            and state(direct) == state(initial[finish])
            and (folder / "direct").read_bytes() == (folder / "resumed").read_bytes(),
            f"{start} stash diverged after save or changed dropped quantities",
        )
    cancelled = play("cancelled", ["--load", "first"], "_n")
    check(
        cancelled["elapsed_moves"] == 0
        and state(cancelled) == (None, *state(initial["first"])[1:])
        and play("reopened", ["--load", "cancelled"], "") == cancelled,
        "cancelled stash took items or resumed on reload",
    )


def continue_pet_multi(play, initial, folder):
    """Drive one split, an unsorted batch and a bag with only 82 ml left."""

    def stash(start, stage, selected, cost, skip=()):
        opened = play("choose", ["--load", start], "_6am")
        menu = opened["mobility"]
        ids = {
            item["id"]: item["instance"]
            for item in opened["item_instances"]
            if not item["equipped"]
        }
        rows = [entry["id"] for entry in menu["stash_items"]]
        counts = {entry["id"]: entry["count"] for entry in menu["stash_items"]}
        index = rows.index(menu["stash"]["cursor"])
        keys = ""
        choices = []
        for kind, quantity in selected:
            item_id = ids[kind]
            target = rows.index(item_id)
            keys += "]" * (target - index) + "[" * (index - target)
            keys += "x" if counts[item_id] == quantity else str(quantity)
            choices.append({"id": item_id, "count": quantity})
            index = target
        pending = play("planned", ["--load", "choose"], keys)
        preview = pending["mobility"]["stash_preview"]
        original = pet_bag(opened)
        expected = initial[stage]
        bag = pet_bag(expected)
        skipped = [
            choice for choice in choices if choice["id"] in [ids[k] for k in skip]
        ]
        accepted = [choice for choice in choices if choice not in skipped]
        check(
            pending["mobility"]["stash"]["selected"] == choices
            and sorted(preview["accepted"], key=lambda item: item["id"])
            == sorted(accepted, key=lambda item: item["id"])
            and preview["skipped"] == skipped
            and preview["moves"] == cost
            and preview["weight_mg"] == bag["weight_mg"] - original["weight_mg"]
            and preview["volume_ml"] == bag["volume_ml"] - original["volume_ml"]
            and pet_bag(pending) == original
            and pending["elapsed_moves"] == opened["elapsed_moves"],
            f"{stage} preview changed cargo or miscalculated the selected amounts",
        )
        after = play("done-" + stage, ["--load", "planned"], ".")
        check(
            after["elapsed_moves"] == opened["elapsed_moves"] + cost
            and multi_contents(after) == multi_contents(expected)
            and multi_supplies(after) == multi_supplies(expected)
            and leash_state(after) == leash_state(expected)
            and not bag_ground(after),
            f"{stage} stash order, quantities or cost",
        )
        return "_6am" + keys + "."

    keys = stash("before", "bandages", [("bandages", 2)], 102)
    keys += stash(
        "done-bandages",
        "mixed_4",
        [("rope_6", 1), ("chocolate", 2), ("rock", 1), ("9mm", 7)],
        439,
    )
    straight = play("straight", ["--load", "before"], keys)
    check(
        straight["elapsed_moves"] == 541
        and (folder / "straight").read_bytes()
        == (folder / "done-mixed_4").read_bytes(),
        "saving the selection changed the completed batch",
    )
    stash(
        "crowded",
        "partial_1",
        [("9mm", 43), ("bandages", 1), ("chocolate", 1)],
        101,
        ("9mm", "chocolate"),
    )
    # The first and last native slots are both bandages, with different counts.
    retrieved = play("retrieved", ["--load", "partial_1"], "_6at" + "]" * 11 + ".")
    check(
        retrieved["elapsed_moves"] == 0
        and multi_supplies(retrieved) == multi_supplies(initial["crowded"])
        and multi_contents(retrieved) == multi_contents(initial["crowded"])
        and pet_bag(retrieved)["contents"][0]["slot"] == {"native": 0}
        and play("reloaded", ["--load", "retrieved"], "") == retrieved
        and (folder / "retrieved").read_bytes() == (folder / "reloaded").read_bytes(),
        "retrieving one bandage changed the first stack or lost the chosen slot",
    )


def native_mount_stairs(stage, report, source):
    """Compare the mounted pair and distinguish a poor climber from a missing landing."""
    rider = source["player"]
    (pet,) = source["active_monsters"]
    (animal,) = report["monsters"]
    mount = report["movement"]["mount"]
    stairs = report["stairs"]
    reason = {"horse": "stairs", "horse_ladder": "ladder", "dog_ladder": "ladder"}.get(
        stage
    )
    allowed = reason is None and stage != "blocked"
    upper = stage in ("climbed", "blocked", "flew")
    check(
        rider["abs_pos"] == pet["pos_abs"] == report["bn_import"]["current_position"]
        and rider["moves"] == 100
        and rider["mounted_creature"] == 0
        and rider["id"] == pet["mounted_player_id"]
        and animal["position"] == report["player"]
        and animal["ridden"]
        and report["movement"]["mode"] == "ride"
        and animal["id"] == mount["id"] == pet["typeid"]
        and animal["name"] == pet["unique_name"]
        and animal["hp"] == mount["hp"] == pet["hp"]
        and mount["speed"] == pet["speed"],
        f"{stage} rider, mount and landing",
    )
    check(
        stairs["up"] == (allowed and not upper)
        and stairs["down"] == (allowed and upper)
        and stairs.get("mount_block", {}) == ({"up": reason} if reason else {})
        and stairs.get("mounted_moves") == (0 if allowed else None),
        f"{stage} accessible stairs and mount restrictions",
    )


def continue_mount_stairs(play, initial, folder):
    """Resume on the upper floor and compare the return journey with a single replay."""

    def landing(report, stage):
        reference = initial[stage]
        (pet,) = report["monsters"]
        check(
            report["elapsed_moves"] == 0
            and report["bn_import"]["current_position"]
            == reference["bn_import"]["current_position"]
            and report["movement"]["mount"] == reference["movement"]["mount"]
            and report["stairs"] == reference["stairs"]
            and pet["position"] == report["player"]
            and pet["name"] == reference["monsters"][0]["name"]
            and pet["ridden"],
            f"{stage} mounted passage changed position, identity or time",
        )

    for start, up, down in (("dog", "climbed", "returned"), ("bee", "flew", "landed")):
        summit = play("summit", ["--load", start], "]")
        landing(summit, up)
        back = play("back", ["--load", "summit"], "[")
        landing(back, down)
        check(
            play("both", ["--load", start], "][") == back
            and (folder / "back").read_bytes() == (folder / "both").read_bytes(),
            f"{start} mounted round trip diverged across a save",
        )
    # Replays stop at invalid moves. Check the reason and ensure that no
    # rejected move writes or replaces a save.
    for stage, step, reason in (
        ("horse", "]", "dismount before using these stairs"),
        ("horse_ladder", "]", "dismount before using this ladder"),
        ("dog_ladder", "]", "dismount before using this ladder"),
        ("blocked", "[", "no accessible stairs in that direction"),
    ):
        before = (folder / stage).read_bytes()
        try:
            play("denied", ["--load", stage], step)
        except RuntimeError as error:
            if reason not in str(error):
                raise
        else:
            raise RuntimeError(f"{stage} permitted a blocked mounted step")
        check(
            before == (folder / stage).read_bytes()
            and not (folder / "denied").exists(),
            f"{stage} rejected stair move changed a save",
        )


def native_mount_push(stage, report, source):
    """BN prompts at offset stairs but moves automatically on an aligned pair."""
    rider = source["player"]
    dog, enemy = source["active_monsters"]
    (mount,) = [m for m in report["monsters"] if m.get("ridden", False)]
    stairs = report["stairs"]
    check(
        rider["abs_pos"] == dog["pos_abs"] == report["bn_import"]["current_position"]
        and rider["moves"] == (80 if stage == "past" else 100)
        and rider["mounted_creature"] == 0
        and rider["id"] == dog["mounted_player_id"]
        and mount["position"] == report["player"]
        and mount["name"] == dog["unique_name"]
        and mount["id"] == dog["typeid"] == "mon_dog"
        and mount["hp"] == dog["hp"]
        and enemy["typeid"] == "mon_zombie"
        and "confirm" not in stairs,
        f"{stage} rider and occupied landing",
    )
    if stage == "past":
        (blocker,) = [m for m in report["monsters"] if not m.get("ridden", False)]
        check(
            blocker["id"] == enemy["typeid"]
            and blocker["hp"] == enemy["hp"]
            and blocker["position"] == [report["player"][0] - 1, report["player"][1]]
            and enemy["pos_abs"] == [2407, 2406, 1]
            and dog["pos_abs"] == [2408, 2406, 1],
            "aligned crossing moved the blocker",
        )
        return
    direct = stage == "aligned"
    x, y, z = enemy["pos_abs"]
    plan = dict(
        blocker=enemy["typeid"],
        landing=[x, y, z],
        to=[x + 1, y, z],
        moves=20,
        elapsed_moves=14,
    )
    plan["from"] = rider["abs_pos"]
    check(
        stairs["up"] == direct
        and not stairs["down"]
        and stairs.get("mounted_moves") == (20 if direct else None)
        and stairs.get("bypass", {}) == ({"up": plan} if direct else {})
        and stairs.get("push", {}) == ({} if direct else {"up": plan}),
        f"{stage} stair layout, landing or move cost",
    )


def continue_mount_push(play, initial, folder):
    """Only the offset prompt needs consent, and a reload must forget it."""
    prompt = play("prompt", ["--load", "offset"], "]")
    check(
        prompt["stairs"].get("confirm") == "up"
        and prompt["elapsed_moves"] == 0
        and play("forgotten", ["--load", "prompt"], "") == initial["offset"],
        "stair prompt changed the world or survived a reload",
    )
    refused = play("refused", ["--load", "offset"], "]n")
    check(
        refused == initial["offset"]
        and refused["stairs"] == initial["declined"]["stairs"]
        and (folder / "refused").read_bytes() == (folder / "offset").read_bytes(),
        "declining a stair push changed the save",
    )
    for start, key, field in (("aligned", "]", "bypass"), ("offset", "]y", "push")):
        after = play("crossed", ["--load", start], key)
        plan = initial[start]["stairs"][field]["up"]
        expected = initial["past"]
        (dog,) = [m for m in after["monsters"] if m.get("ridden", False)]
        (enemy,) = [m for m in after["monsters"] if not m.get("ridden", False)]
        check(
            after["bn_import"]["current_position"] == plan["to"]
            and after["elapsed_moves"] == plan["elapsed_moves"]
            and after["movement"]["mount"] == expected["movement"]["mount"]
            and dog["position"] == after["player"]
            and enemy["position"] == [dog["position"][0] - 1, dog["position"][1]]
            and enemy["id"] == plan["blocker"]
            and enemy["hp"] == 80
            and "confirm" not in after["stairs"]
            and play("crossed-again", ["--load", "crossed"], "") == after
            and (folder / "crossed-again").read_bytes()
            == (folder / "crossed").read_bytes(),
            f"{start} rider, enemy or move cost after pushing past",
        )


def single_item(report, kind):
    (target,) = [it for it in report["item_instances"] if it["id"] == kind]
    return target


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


def machine(report):
    (frame,) = [m for m in report["monsters"] if "mech" in m]
    return frame


def native_mechs(stage, report, source):
    frame = machine(report)
    status = frame["mech"]
    (mech,) = [m for m in source["active_monsters"] if m["typeid"] == frame["id"]]
    rider = source["player"]
    piloting = "riding" in rider["effects"]
    cell = mech.get("battery_item")
    charge = cell["contents"]["items"][0]["charges"] if cell else None
    loose = [it for it in report["item_instances"] if it["id"] == status["battery"]]
    check(
        frame["hp"] == mech["hp"]
        and status["charges"] == charge
        and status["capacity"] == 100000
        and frame["ridden"] == piloting
        and bool(report["movement"].get("mech")) == piloting
        and len(loose) == int(not cell)
        and not any(it["id"] == status["weapon"] for it in report["item_instances"]),
        f"{stage} mech HP, ownership or power",
    )
    if loose:
        check(
            loose[0]["battery"]["charges"] == (90001 if stage == "empty" else 89995)
            and loose[0]["position"]
            == (None if stage == "empty" else report["player"]),
            f"{stage} loose battery position or charge",
        )
    if piloting:
        check(
            frame["position"] == report["player"]
            and report["movement"]["rider_hit_denominator"]
            == (None if status["defensive"] else 2),
            f"{stage} rider position or cockpit defense",
        )
        if status["weapon"]:
            gun = report["equipment"]["ranged"]
            check(
                gun["weapon"] == rider["weapon"]["typeid"] == status["weapon"]
                and gun["integrated"]
                and gun["battery_charges"] == charge
                and gun["rounds"] == charge // status["shot_cost"]
                and gun["mode"]
                == ("AUTO" if stage in ("automatic", "burst") else "DEFAULT"),
                f"{stage} native weapon, mode or shots",
            )
    parts = report["injuries"]["parts"]
    check(
        all(p["hp"] == rider["body"][name]["hp_cur"] for name, p in parts.items()),
        f"{stage} pilot injuries",
    )
    if stage.startswith("charge_"):
        expected = {
            "charge_before": {"gain": 200, "in_moves": 100},
            "charge_tick": {"gain": 99, "in_moves": 72000},
        }.get(stage)
        check(status.get("next_charge") == expected, f"{stage} charge boundary")
    if stage.startswith(("wall_", "collision_")) or stage == "intercepted":
        x, y = report["player"]
        hulks = sorted(
            (m for m in report["monsters"] if m["id"] == "mon_zombie_hulk"),
            key=lambda m: m["position"],
        )
        original = sorted(
            (m for m in source["active_monsters"] if m["typeid"] == "mon_zombie_hulk"),
            key=lambda m: m["pos_abs"],
        )
        check(
            len(hulks) == len(original) == (2 if stage.startswith("collision_") else 1)
            and all(
                live["position"] == [x + i, y]
                and live["hp"] == saved["hp"]
                and live.get("sap_moves", 0) == 100 * pet_duration(saved, "sap")
                for i, (live, saved) in enumerate(zip(hulks, original), 1)
            ),
            f"{stage} actual impact target, landing, sap or health",
        )
        if stage == "intercepted":
            check(
                frame["hp"] + hulks[0]["hp"] == 320 + 480 - 16
                and 0 < hulks[0]["sap_moves"] < 1600,
                "a glob missed both bodies or hit the rider through a closed cockpit",
            )
    if stage in ("protected", "exposed"):
        loss = sum(p["max_hp"] - p["hp"] for p in parts.values())
        check(
            (loss == 0 and frame["hp"] == 320 - 32)
            if stage == "protected"
            else (0 < loss < 16 and loss + 400 - frame["hp"] == 16),
            f"{stage} diverted melee or projectile",
        )


def continue_mechs(play, initial, folder):
    def charges(report):
        return machine(report)["mech"]["charges"]

    for begin, key, end in (
        ("empty", "_6-.", "installed"),
        ("installed", "_6m", "pilot"),
        ("pilot", "l", "walked"),
        ("walked", "_ch", "crouched"),
        ("crouched", "_u!l!", "ran"),
        ("ran", "_4d", "exited"),
        ("exited", "_6-.", "removed"),
        ("contact", "l", "strike"),
        ("automatic", "*6.", "burst"),
        ("charge_before", ".", "charge_tick"),
    ):
        after = play("action", ["--load", begin], key)
        target = initial[end]
        check(
            charges(after) == charges(target)
            and machine(after)["ridden"] == machine(target)["ridden"]
            and after["bn_import"]["current_position"]
            == target["bn_import"]["current_position"],
            f"{begin} action {key} did not match {end}",
        )
        check(
            after == play("again", ["--load", "action"], ""),
            f"{end} changed on restore",
        )
        if end == "strike":
            check(
                after["combat_report"]["attacks"][0]["attacker"]
                == {"monster": "mon_mech_recon"}
                and after["survivor"]["stamina"]
                >= initial[begin]["survivor"]["stamina"],
                "frame did not pay for the strike",
            )

    # BN flings the stationary bodies directly. The CRT pilot rolls the
    # hydraulic strike on swing four. Exclude the first three hits from
    # the comparison and allow the two engines to roll different forces.
    def hulks(report):
        return sorted(
            (m for m in report["monsters"] if m["id"] == "mon_zombie_hulk"),
            key=lambda m: m["position"],
        )

    for case, low, high in (("wall", 116, 248), ("collision", 188, 380)):
        ready, impact = f"{case}_ready", f"{case}_impact"
        before = play("aim", ["--load", ready], "lll")
        after = play("flung", ["--load", "aim"], "l")
        hits = after["combat_report"]["attacks"]
        x, y = after["player"]
        check(
            len(hits) == len(hulks(after)) == len(hulks(initial[impact]))
            and charges(before) - charges(after) == 5
            and hits[0].get("trajectory")
            == {
                "aim": None,
                "origin": {"x": x + 1, "y": y},
                "path": [{"x": x + 2, "y": y}],
                "landing": {"x": x + 1, "y": y},
            },
            f"{case} incorrect hydraulic trajectory or power cost",
        )
        for start, finish in ((initial[ready], initial[impact]), (before, after)):
            bodies = hulks(finish)
            losses = [
                a["hp"] - b["hp"] for a, b in zip(hulks(start), bodies, strict=True)
            ]
            check(
                len(set(losses)) == 1
                and low <= losses[0] <= high
                and [m["position"] for m in bodies]
                == [m["position"] for m in hulks(initial[impact])],
                f"{case} wrong landing or unequal impact force {losses}",
            )
        check(
            after == play("continuous", ["--load", ready], "llll")
            and (folder / "continuous").read_bytes() == (folder / "flung").read_bytes()
            and after == play("reopened", ["--load", "flung"], ""),
            f"{case} impact changed across a checkpoint",
        )
    original = single_item(initial["empty"], "huge_atomic_battery_cell")["instance"]
    ride = play("ride", ["--load", "empty"], "_6-._6ml")
    check(
        machine(ride)["mech"]["cell"] == original,
        "installation replaced the chosen battery",
    )
    exit_keys = "_ch_u!l!_4d_6-."
    exit_report = play("exit", ["--load", "ride"], exit_keys)
    loose = single_item(exit_report, "huge_atomic_battery_cell")
    check(
        loose["instance"] == original
        and loose["position"] == exit_report["player"]
        and loose["battery"]["charges"] == 89995
        and exit_report == play("full", ["--load", "empty"], "_6-._6ml" + exit_keys)
        and (folder / "full").read_bytes() == (folder / "exit").read_bytes(),
        "battery exchange changed after resuming in the cockpit",
    )


def robot_actor(report):
    """The robot in a native case, or None once it is deactivated."""
    rows = [m for m in report["monsters"] if "robot" in m]
    check(len(rows) <= 1, "more than one robot")
    return rows[0] if rows else None


def bn_robot(source):
    rows = source["active_monsters"]
    check(len(rows) <= 1, "more than one BN robot")
    return rows[0] if rows else None


def bn_effect(robot, effect):
    """The single num_bp row of a BN effect, which BN keys by the token 12."""
    rows = robot.get("effects", {}).get(effect)
    if not rows:
        return None
    check(
        list(rows) == ["12"] and rows["12"]["bp"] == "num_bp",
        f"{effect} body-part key {list(rows)}",
    )
    return rows["12"]


def robot_allegiance(report):
    actor = robot_actor(report)
    return actor and actor["robot"]


def bn_allegiance(robot):
    pet = bn_effect(robot, "pet")
    paid = bn_effect(robot, "paid")
    return {
        "friendly": robot["friendly"] < 0,
        "pet_seconds": pet["duration"] if pet else None,
        "paid_seconds": paid["duration"] if paid and paid["duration"] > 0 else None,
    }


def carried(source):
    """BN carried and worn item counts, as CRT reports its inventory."""
    player = source["player"]
    rows = player.get("inv", []) + player.get("worn", [])
    if player.get("weapon"):
        rows.append(player["weapon"])
    counts = {}
    for row in rows:
        counts[row["typeid"]] = counts.get(row["typeid"], 0) + 1
    return counts


def floor_items(source, cells):
    """Yield individual BN items with positions relative to the survivor."""
    x, y, z = source["player"]["abs_pos"]
    for cell in cells:
        sx, sy, sz = cell["coordinates"]
        if sz != z:
            continue
        pile = cell.get("items", [])
        for i in range(0, len(pile), 3):
            dx, dy, items = pile[i : i + 3]
            for it in items:
                yield it, sx * 12 + dx - x, sy * 12 + dy - y


def bn_ground(source, cells):
    """Every BN floor item as (id, dx, dy, charges) around the survivor."""
    return sorted(
        ((it["typeid"], x, y, it.get("charges")) for it, x, y in floor_items(source, cells)),
        key=str,
    )


def count_bodies(report):
    """List an imported body as BN does, as an item. CRT makes it a corpse."""
    if "item_instances" not in report:
        return report
    for body in report.get("tactics", {}).get("corpses", []):
        if body["slot"] >= IMPORTED_BODY:
            at = body["position"]
            row = {
                "instance": body["slot"],
                "id": "corpse",
                "position": [at["x"], at["y"]],
                "count": 1,
                "equipped": False,
            }
            report["item_instances"].append(row)
    return report


def crt_ground(report):
    x, y = report["player"]
    return sorted(
        (
            i["id"],
            i["position"][0] - x,
            i["position"][1] - y,
            i.get("pack_charges"),
        )
        for i in report["item_instances"]
        if i["position"] is not None
    )


def ground_ids(rows):
    return sorted(row[:3] for row in rows)


def cash(report):
    """Cash-card charges in physical id order, which is BN's carried order."""
    return [
        i["tool_charges"]
        for i in sorted(report["item_instances"], key=lambda i: i["instance"])
        if i["id"] == "cash_card"
    ]


def bn_cash(source):
    return [
        row.get("charges", 0)
        for row in source["player"]["inv"]
        if row["typeid"] == "cash_card"
    ]


NUMPAD = {(-1, 1): "1", (0, 1): "2", (1, 1): "3", (-1, 0): "4"}
NUMPAD |= {(1, 0): "6", (-1, -1): "7", (0, -1): "8", (1, -1): "9"}


def neighbor_key(report, actor):
    """The numpad key that selects the robot from the survivor's square."""
    x, y = report["player"]
    dx, dy = actor["position"][0] - x, actor["position"][1] - y
    check((dx, dy) in NUMPAD, f"robot not adjacent: {dx},{dy}")
    return NUMPAD[(dx, dy)]


def bn_neighbor_key(source):
    """The numpad key for BN's robot, or None when it is not adjacent."""
    robot = bn_robot(source)
    x, y, z = source["player"]["abs_pos"]
    rx, ry, rz = robot["pos_abs"]
    return NUMPAD.get((rx - x, ry - y)) if rz == z else None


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


def native_pay_bot(stage, report, source, cells):
    robot = bn_robot(source)
    actor = robot_actor(report)
    clock = robot["special_attacks"]["PAID_BOT"]
    x, y = report["player"]
    bx, by, _ = source["player"]["abs_pos"]
    check(
        actor["id"] == robot["typeid"]
        and actor["position"]
        == [robot["pos_abs"][0] - bx + x, robot["pos_abs"][1] - by + y]
        and actor["robot"] == bn_allegiance(robot)
        # check_money_left resets the cooldown only when friendship ends.
        # CRT keeps an imported clock but never needs it after a lapse,
        # because a new payment lasts at least one minute.
        and clock == {"cooldown": int(stage.endswith("expired")), "enabled": True},
        f"{stage} paid friendship, position or PAID_BOT clock",
    )
    check(cash(report) == bn_cash(source), f"{stage} cash-card debit order")
    bag = robot.get("storage_item")
    contents = sorted(it["typeid"] for it in robot.get("inv", []))
    # CRT reports a bag only for a pet. The floor check below shows that
    # only the contents dropped; continue_pay_bot checks the kept bag.
    check(("bag" in actor) == actor["robot"]["friendly"], f"{stage} bag report")
    if bag and "bag" in actor:
        state = actor["bag"]
        check(
            state["kind"] == bag["typeid"]
            and sorted(it["kind"] for it in state["contents"]) == contents
            and state["native_bag"] == ("has_bag" in robot["effects"]),
            f"{stage} bag, contents or has_bag",
        )
    check(
        ground_ids(crt_ground(report)) == ground_ids(bn_ground(source, cells)),
        f"{stage} floor items",
    )
    # compare() selects BN's robot wherever it stands next to the survivor.
    # The bot has not moved yet before the first turns run.
    preview = report["mobility"].get("bot_payment")
    adjacent = bn_neighbor_key(source) is not None
    check(
        adjacent == (preview is not None)
        and (adjacent or stage not in ("neutral", "paid", "bag_paid")),
        f"{stage} payment preview offered",
    )
    # BN keeps a `paid` effect at 0 for one turn. That friendly save has
    # no paid time left, so bn_allegiance reports it like a missing effect.
    paid = bn_effect(robot, "paid")
    seconds = paid and paid["duration"]
    check(
        seconds is None
        if stage == "neutral" or stage.endswith("expired")
        else seconds == 0
        if stage in ("last_turn", "bag_last")
        else seconds > 0,
        f"{stage} BN paid effect {seconds}",
    )
    if preview:
        cents = sum(bn_cash(source))
        check(
            preview["cents"] == cents
            and preview["max_minutes"] == cents // 10
            and preview["pet_seconds"] == actor["robot"]["pet_seconds"]
            and preview["paid_seconds"] == actor["robot"]["paid_seconds"],
            f"{stage} payment preview",
        )
    return {"paid_seconds": seconds, "preview": preview is not None}


def checkpoint_bot(folder, slot):
    """The grocery bot's imported record and its runtime state in a checkpoint."""
    game = json.loads((folder / slot).read_bytes())["game"]
    (record,) = game["compatibility"]["imported"]["nearby"]["actors"]["states"]
    (live,) = [
        m
        for zone in game["state"]["world"]["zones"]
        for m in zone.get("monsters", [])
        if m["kind"]["id"] == "mon_grocerybot"
    ]
    return record, live


def continue_pay_bot(play, initial, expected, folder, say):
    def state(report):
        actor = robot_actor(report)
        bag = actor.get("bag")
        return (
            actor["robot"],
            cash(report),
            bag and (bag["kind"], bag["native_bag"], len(bag["contents"])),
        )

    def dropped(report):
        """Floor items relative to the bot, which wanders in both engines."""
        actor = robot_actor(report)
        x, y = actor["position"]
        return sorted(
            (i["id"], i["position"][0] - x, i["position"][1] - y)
            for i in report["item_instances"]
            if i["position"] is not None
        )

    def wait(turns):
        return "_" + "." * turns

    for begin, keys, end in (
        ("neutral", "-2.", "paid"),
        ("paid", wait(30), "paid_later"),
        ("paid_later", None, "extended"),
        ("extended", wait(150), "last_turn"),
        ("last_turn", wait(1), "expired"),
        ("extended", wait(151), "expired"),
        ("bag_paid", wait(60), "bag_last"),
        ("bag_last", wait(1), "bag_expired"),
        ("bag_paid", wait(61), "bag_expired"),
    ):
        if keys is None:
            # BN's bot wandered off the east square, so select it where it is.
            keys = neighbor_key(initial[begin], robot_actor(initial[begin])) + "-1."
        after = play("action", ["--load", begin], keys)
        target = initial[end]
        # A payment takes no time. Each wait is one 100-move turn.
        turns = keys.count(".") if keys.startswith("_") else 0
        check(
            state(after) == state(target)
            and after["elapsed_moves"] - initial[begin]["elapsed_moves"] == 100 * turns
            and dropped(after) == dropped(target),
            f"{begin} {keys!r} did not match {end}",
        )
        if end in ("last_turn", "bag_last"):
            # The paid time ends on this very move, yet the bot stays
            # friendly until its next turn, as with BN's 0-second effect.
            record, live = checkpoint_bot(folder, "action")
            allegiance = live.get("timers", {}).get("allegiance")
            until = (
                allegiance["paid_until"]
                if allegiance
                else 100 * record["paid_duration"]
            )
            check(until == after["elapsed_moves"], f"{begin} paid time left {until}")
        if end == "bag_expired":
            # The lapse empties the bag and clears has_bag, but the bag
            # itself stays attached to the bot, as in BN.
            _, live = checkpoint_bot(folder, "action")
            check(
                live["timers"]["bag"]
                == {
                    "fitted": None,
                    "removed": False,
                    "taken": [0, 1],
                    "unflagged": True,
                },
                f"{begin} lapse detached the bag or kept its contents",
            )
        check(
            after == play("again", ["--load", "action"], ""),
            f"{end} changed on restore",
        )
    for stage in initial:
        # BN resets the PAID_BOT cooldown to one turn when friendship ends.
        # CRT keeps that imported clock and the native bag of a lapsed bot.
        record, _ = checkpoint_bot(folder, stage)
        lapsed = stage.endswith("expired")
        check(
            record.get("paid_bot")
            == ({"cooldown": 1, "enabled": True} if lapsed else None)
            and bool(record["items"]) == stage.startswith("bag_")
            # CRT skips every 0-second monster effect on import. BN removes
            # such a `paid` row before the bot's next PAID_BOT check, so
            # both engines end the friendship on that turn.
            and record.get("paid_duration")
            == (expected[stage]["paid_seconds"] or None),
            f"{stage} imported PAID_BOT clock, bag or paid time",
        )
    checked = [stage for stage in initial if expected[stage]["preview"]]
    say(f"Verified the payment preview at {', '.join(checked)}")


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


def saved_fields(slot, report):
    """Index the simulated cells by BN's absolute tile coordinates."""
    layout = report["bn_import"]["world"]
    ox, oy, _ = layout["origin"]
    width, _ = layout["size"]
    world = json.loads(slot.read_bytes())["game"]["state"]["world"]
    return {
        (ox + int(index) % width, oy + int(index) // width, kind): (
            cloud["intensity"],
            cloud["age"],
        )
        for index, fields in world["environment"]["here"].items()
        for kind, cloud in fields.items()
    }


def bn_fields(cells, floor):
    """Index the fields of BN submaps like `saved_fields`."""
    fields = {}
    for cell in cells:
        sx, sy, z = cell["coordinates"]
        rows = cell.get("fields", []) if z == floor else []
        for offset in range(0, len(rows), 3):
            x, y, entries = rows[offset : offset + 3]
            for kind, density, age in zip(*[iter(entries)] * 3):
                fields[sx * 12 + x, sy * 12 + y, kind] = (density, age)
    return fields


def corpse_rows(report):
    """Every body on the ground around the survivor, from the game's own list."""
    x, y = report["player"]
    return {
        (c["position"]["x"] - x, c["position"]["y"] - y): c
        for c in report["tactics"]["corpses"]
    }


def risen_rows(report):
    x, y = report["player"]
    return sorted(
        (m["position"][0] - x, m["position"][1] - y, m["id"], m["hp"], m["base_speed"])
        for m in report["monsters"]
    )


def native_corpses(stage, report, source, cells, slot):
    """Compare species, birthday, rot, damage and tags of every BN body."""
    bodies = {
        (x, y): it
        for it, x, y in floor_items(source, cells)
        if it["typeid"] == "corpse"
    }
    lists = corpse_rows(report)
    world = json.loads(slot.read_bytes())["game"]["state"]["world"]
    zones = world["lifecycle"]["zones"].values()
    rows = [row for zone in zones for row in zone.get("bodies", [])]
    saved = {row["remains"]["slot"]: row["found"] for row in rows}
    down = {"FIELD_DRESS", "FIELD_DRESS_FAILED", "QUARTERED", "SKINNED", "PULPED"}
    check(
        len(bodies) == {"before": 9, "after": 7}[stage]
        and lists.keys() == bodies.keys()
        and len(saved) == len(bodies),
        f"{stage} number and places of the bodies",
    )
    for at, body in bodies.items():
        row, tags = lists[at], set(body.get("item_tags", []))
        found, damage = saved[row["slot"]], body.get("damaged", 0)
        rises = damage < 4000 and not tags & down and body["corpse"] == "mon_zombie"
        check(
            row["monster"] == found["monster"] == body["corpse"]
            and found.get("age", 0) == source["turn"] - body["bday"]
            and row["age_seconds"] == found.get("rot", 0) == body.get("rot", 0)
            and found.get("damage", 0) == damage
            and set(found.get("marks", [])) == tags
            and row["pulped"] == (damage == 4000)
            and (row["revive_at"] is not None) == rises,
            f"{stage} body at {at}: {row} {found} {body}",
        )
    x, y, _ = source["player"]["abs_pos"]
    actors = [
        (m["pos_abs"][0] - x, m["pos_abs"][1] - y, m["typeid"], m["hp"], m["speed"])
        for m in source["active_monsters"]
    ]
    check(
        risen_rows(report) == sorted(actors) and len(actors) == 9 - len(bodies),
        f"{stage} creatures {risen_rows(report)} {actors}",
    )


def continue_corpses(play, initial):
    """Let the first body rise without BN, and smash one before it can."""
    before, after = initial["before"], initial["after"]
    risen = {row[:2]: row[2:] for row in risen_rows(after)}
    start = "before"
    for minute in range(2 * 601 // 60 + 2):
        report = play(f"minute-{minute}", ["--load", start], "~1")
        start = f"minute-{minute}"
        if report["monsters"]:
            break
    left, origin = corpse_rows(report), corpse_rows(before)
    gone = origin.keys() - left.keys()
    stats = sorted((m["id"], m["hp"], m["base_speed"]) for m in report["monsters"])
    check(
        gone
        and gone <= risen.keys()
        and stats == sorted(risen[at] for at in gone)
        and {c["slot"] for c in left.values()}
        == {origin[at]["slot"] for at in origin.keys() - gone},
        f"revival of {gone}: {stats}",
    )
    # Two steps northeast the survivor reaches both bodies that rise in BN.
    smashed = play("smashed", ["--load", "before"], "uu@cx")
    slot = min(origin[at]["slot"] for at in risen)
    (body,) = [c for c in smashed["tactics"]["corpses"] if c["slot"] == slot]
    resumed = play("smashed-again", ["--load", "smashed"], "")
    check(
        body["pulped"]
        and body["revive_at"] is None
        and resumed["tactics"]["corpses"] == smashed["tactics"]["corpses"],
        "smashed body",
    )


def native_death_spawns(stage, report, source, cells):
    """Import both generations, including the original split's individual HP."""
    ox, oy, z = report["bn_import"]["world"]["origin"]
    expected = sorted(
        (
            m["pos_abs"],
            m["typeid"],
            m["hp"],
            m["speed"],
            m["friendly"] < 0,
            max(m["friendly"], 0) * 100,
        )
        for m in source["active_monsters"]
    )
    actual = sorted(
        (
            [ox + m["position"][0], oy + m["position"][1], z],
            m["id"],
            m["hp"],
            m["base_speed"],
            m["robot"]["friendly"],
            m.get("temporary_friendship_moves", 0),
        )
        for m in report["monsters"]
    )
    # BN stacks the three portions of a dissolved blob. CRT numbers them
    # separately. A native corpse is still an ordinary imported floor item.
    ground = sorted(
        (item, x, y)
        for item, x, y, charges in bn_ground(source, cells)
        for _ in range(charges or 1)
    )
    check(
        (bool(expected) or stage == "glob")
        and actual == expected
        and ground_ids(crt_ground(report)) == ground
        and report["kills"] == 0,
        f"{stage} changed a BN creature, allegiance or drop during import",
    )


def continue_death_spawns(play, initial, say):
    """Kill each original parent after deleting BN. Check both random streams."""
    for stage in DEATH_SPAWNS:
        before = stage + "_alive"
        (parent,) = initial[before]["monsters"]
        x, y = parent["position"]
        result = play("slain", ["--load", before], "d")
        native = initial[stage]
        brood = result["monsters"]
        sites = {tuple(m["position"]) for m in brood}
        bodies = result["tactics"]["corpses"]
        check(
            parent["hp"] == result["kills"] == 1
            and len(sites) == len(brood) == len(native["monsters"])
            and ((x, y) in sites or stage == "glob")
            and all(abs(px - x) <= 1 and abs(py - y) <= 1 for px, py in sites)
            and all(m["offspring"] and m["hp"] == m["max_hp"] for m in brood)
            and len(bodies) == int(stage == "nymphs")
            and all(b["monster"] == parent["id"] for b in bodies)
            and ground_ids(crt_ground(result))
            == [it for it in ground_ids(crt_ground(native)) if it[0] != "corpse"],
            f"{stage} changed the population, placement, body or slime yield",
        )
        if stage in ("split", "truce", "ally"):
            for children in (native["monsters"], brood):
                masses = {m["base_speed"] for m in children}
                (mass,) = masses
                kind = "mon_blob_small" if mass < 50 else "mon_blob"
                check(
                    30 <= parent["base_speed"] - mass <= 50
                    and all(m["hp"] == mass and m["id"] == kind for m in children)
                    and all(m["attitude"] == parent["attitude"] for m in children),
                    f"{stage} split lost its mass or changed sides",
                )
        else:

            def stats(actors):
                return sorted((m["id"], m["hp"], m["base_speed"]) for m in actors)

            check(stats(brood) == stats(native["monsters"]), f"{stage} child stats")
        check(play("again", ["--load", "slain"], "") == result, f"{stage} reload")
        if stage == "truce":
            left = parent["temporary_friendship_moves"] - result["elapsed_moves"]
            check(
                left > 0
                and all(m["temporary_friendship_moves"] == left for m in brood),
                "the split restarted its inherited clock",
            )
            ending = play("ending", ["--load", "slain"], "." * ((left - 1) // 100))
            after = play("expired", ["--load", "ending"], ".")
            check(
                len(ending["monsters"]) == len(after["monsters"]) == 2
                and all(
                    m["temporary_friendship_moves"] == 93 for m in ending["monsters"]
                )
                and all(
                    m["attitude"] == "attack" and "temporary_friendship_moves" not in m
                    for m in after["monsters"]
                )
                and play("again", ["--load", "expired"], "") == after,
                "the fragments disagreed on truce expiry",
            )
    say("Verified eight death spawns before and after the killing blow")


def native_burst(stage, report, source, cells, slot):
    """Compare every victim, the fire on it, the survivor, the fields and the loot."""
    ox, oy, z = report["bn_import"]["world"]["origin"]
    expected = []
    for m in source["active_monsters"]:
        fire = bn_effect(m, "onfire")
        # BN removes the effect on the turn after its duration reached zero.
        moves = 100 * (fire["duration"] + 1) if fire else None
        expected.append((m["pos_abs"], m["typeid"], m["hp"], moves))
    actual = [
        (
            [ox + m["position"][0], oy + m["position"][1], z],
            m["id"],
            m["hp"],
            m.get("burning_moves"),
        )
        for m in report["monsters"]
    ]
    check(
        sorted(actual) == sorted(expected), f"{stage} victims {actual}, BN {expected}"
    )
    body = source["player"]["body"]
    x, y, _ = source["player"]["abs_pos"]
    # `cells` holds the 24x24 tiles around the survivor. Wrecks elsewhere in
    # the region can shed nails of their own.
    ground = [
        row
        for row in ground_ids(crt_ground(report))
        if ((x + row[1]) // 24, (y + row[2]) // 24) == (x // 24, y // 24)
    ]
    check(
        saved_fields(slot, report) == bn_fields(cells, z)
        and ground == ground_ids(bn_ground(source, cells))
        and all(
            part["hp"] == body[name]["hp_cur"]
            for name, part in report["injuries"]["parts"].items()
        )
        and report["kills"] == 0,
        f"{stage} changed a BN field, item or wound during import",
    )
    if stage == "beam_alive":
        # The searchlight keeps its aim in three processors, and one more is
        # on its square. They must be there to show that its death takes them.
        state = json.loads(slot.read_bytes())["game"]["compatibility"]["imported"]
        (light,) = state["nearby"]["actors"]["states"]
        check(
            [it["id"] for it in light["items"]]
            == [it["typeid"] for it in source["active_monsters"][0]["inv"]]
            == ["processor"] * 3
            and [row[0] for row in crt_ground(report)] == ["processor"],
            "the searchlight lost its processors during import",
        )
    if stage == "chain":
        check(
            source["kill_tracker"]["kills"] == {"mon_hazmatbot": 1},
            "BN credited the survivor with the second blast",
        )


def continue_bursts(stages, play, initial, folder, say):
    """Kill the original creature after deleting BN and compare what BN left."""

    def victims(report):
        return sorted((m["position"], m["id"], m["hp"]) for m in report["monsters"])

    def loot(report):
        """Rounds are counted, as BN spreads them over two squares. The debris
        of t_wall comes from an item group that CRT does not resolve."""
        rows = {}
        for name, _, _, charges in crt_ground(report):
            if name not in ("corpse", "nail", "pipe", "splinter", "wood_panel"):
                rows[name] = rows.get(name, 0) + (charges or 1)
        return rows

    for stage in stages:
        source = stage + "_alive"
        native = initial[stage]
        # Every victim stands one step east of the survivor.
        tx, ty = native["player"][0] + 1, native["player"][1]
        _, keys, damage = BLASTS.get(stage, (None, "d", 0))
        start = source
        for n, key in enumerate(keys, 1):
            slot = f"hit_{n}"
            result = play(slot, ["--load", start], key)
            check(
                result["kills"] == int(n == len(keys)),
                f"{stage} hit {n} did not go as planned",
            )
            start = slot
        bodies = sum(row[0] == "corpse" for row in crt_ground(native))
        check(
            victims(result) == victims(native)
            and loot(result) == loot(native)
            and len(result["tactics"]["corpses"]) == bodies,
            f"{stage} left {victims(result)} and {loot(result)}, "
            f"BN {victims(native)} and {loot(native)}",
        )
        ox, oy, _ = native["bn_import"]["world"]["origin"]
        released, expected = (
            {
                (x - ox - tx, y - oy - ty, kind): density
                for (x, y, kind), (density, _) in saved_fields(folder / at, r).items()
            }
            for at, r in ((start, result), (stage, native))
        )
        # A creature that dies in CRT leaves no blood. BN's mdeath::normal does.
        expected = {at: n for at, n in expected.items() if at[2] != "fd_blood"}
        if stage in FLAMES:
            _, outcome, dead = FLAMES[stage]
            check(
                [f["outcome"] for f in result.get("flame_deaths", [])]
                == ([outcome] if outcome else [])
                and bodies == dead
                and sorted(released.values()) == sorted(expected.values())
                and released.get((0, 0, "fd_fire")) == expected.get((0, 0, "fd_fire")),
                f"{stage} fire {released}, BN {expected}",
            )
        else:
            # Both games leave random smoke on the outer half of a blast. The
            # light of the searchlight stays where its last beam fell.
            def core(cloud):
                return {p for p in cloud if max(abs(p[0]), abs(p[1])) <= 1}

            def lit(cloud):
                return {at: n for at, n in cloud.items() if at[2] == "fd_spotlight"}

            reach = {"chain": 5, "raptor": 2, "light": 2, "beam": 2}.get(stage, 3)
            check(
                core(released) == core(expected) != set()
                and lit(released) == lit(expected)
                and {(k, n) for (_, _, k), n in released.items()}
                == {("fd_smoke", 3)} | ({("fd_spotlight", 1)} if stage == "beam" else set())
                and all(-3 <= x <= reach and abs(y) <= 3 for x, y, _ in released),
                f"{stage} smoke {released}, BN {expected}",
            )
            for report in (result, native):
                for name, part in report["injuries"]["parts"].items():
                    limit = damage if name in ("torso", "head") else damage * 5 // 4
                    check(
                        0 < part["max_hp"] - part["hp"] <= limit,
                        f"{stage} pressure on {name}",
                    )
            world = json.loads((folder / start).read_bytes())["game"]["state"]["world"]
            width, _ = native["bn_import"]["world"]["size"]
            opened = {
                (int(i) % width - tx, int(i) // width - ty): edit["current"]["terrain"]
                for zone in world["settlement"]["zones"].values()
                for i, edit in zone["changes"].items()
            }
            check(
                opened
                == ({(0, -1): "t_rock_floor_no_roof"} if stage == "tank" else {}),
                f"{stage} opened {opened}",
            )
        check(
            play("again", ["--load", start], "") == result
            and (folder / "again").read_bytes() == (folder / start).read_bytes(),
            f"{stage} changed on reload",
        )
        say(f"Verified the death of {stage} against BN")


def continue_burning(play, initial, folder, say):
    """Burn on from the first BN save and meet each later one on its own turn."""

    def target(report):
        (monster,) = report["monsters"]
        return monster["id"], monster["position"], monster.get("burning_moves")

    for fire, stages in (
        ("burn_4", ("burn_3", "burn_2", "burn_1", "burn_0", "burn_out")),
        ("smother_4", ("smother_out",)),
    ):
        start, before = fire, initial[fire]["monsters"][0]["hp"]
        for stage in stages:
            result = play("tick_" + stage, ["--load", start], ".")
            loss = before - result["monsters"][0]["hp"]
            check(
                target(result) == target(initial[stage])
                and loss in (range(5, 11) if fire == "burn_4" else range(1)),
                f"{stage} is {target(result)} after losing {loss}",
            )
            start, before = "tick_" + stage, result["monsters"][0]["hp"]
        result = play("cold", ["--load", start], ".")
        check(result["monsters"][0]["hp"] == before, f"{fire} burned one turn too long")
        check(
            play("nonstop", ["--load", fire], "." * (len(stages) + 1)) == result
            and (folder / "nonstop").read_bytes() == (folder / "cold").read_bytes(),
            f"{fire} depends on where it was saved",
        )
    # The last tick kills the gasoline zombie, which is still alight then.
    result = play("consumed", ["--load", "ember_alive"], ".")
    check(
        not result["monsters"]
        and result["kills"] == 0
        and [f["outcome"] for f in result["flame_deaths"]] == ["exploded"],
        "the last tick must explode the fuel and credit nobody",
    )
    say("Verified six ticks of a 4-turn fire and one of a stopped fire")


def omits(report, warning):
    return warning in report["bn_import"]["warnings"]


def native_bile(stage, report, source, cells, slot):
    """Compare the blindness, the goo and the bile right after a boomer burst."""
    native_burst(stage, report, source, cells, slot)
    player = source["player"]
    expected = {
        name: 100 * effect["duration"]
        for name, effect in (
            ("blinded", bn_effect(player, "boomered")),
            ("glowing", bn_effect(player, "glowing")),
        )
        if effect
    }
    worn = [it["typeid"] for it in player["worn"]]
    monsters = source["active_monsters"]
    check(
        report["tactics"]["conditions"] == expected
        and all(report["inventory"].get(kind) == 1 for kind in worn)
        # CRT has no goo on monsters and drops the time that a wild one owes.
        # It must say so.
        and omits(report, "Unsupported monster effects were omitted.")
        == any("glowing" in m["effects"] for m in monsters)
        and omits(report, "Negative moves of non-friendly monsters were omitted.")
        == any(m["moves"] < 0 for m in monsters)
        == (not stage.endswith("_alive")),
        f"{stage} conditions {report['tactics']['conditions']}, BN {expected}",
    )


def continue_bile(play, initial, folder, say):
    """Kill each boomer after deleting BN, then let the effects of BN run out."""

    def actors(report):
        return sorted((m["position"], m["id"], m["hp"]) for m in report["monsters"])

    for stage in BILE:
        native = initial[stage]
        result = play("burst", ["--load", stage + "_alive"], "d")
        left = {
            name: moves - result["elapsed_moves"]
            for name, moves in native["tactics"]["conditions"].items()
        }
        check(
            result["kills"] == 1
            and actors(result) == actors(native)
            and result["tactics"]["conditions"] == left
            and result["injuries"]["parts"] == native["injuries"]["parts"]
            and not result["tactics"]["corpses"]
            and not crt_ground(result),
            f"{stage} left {actors(result)} and {result['tactics']['conditions']}",
        )
        # Both games fill the first ring and scatter the rest over the second.
        ox, oy, _ = native["bn_import"]["world"]["origin"]
        x, y = ox + native["player"][0] + 1, oy + native["player"][1]
        clouds = [
            {
                (px - x, py - y, kind): density
                for (px, py, kind), (density, _) in saved_fields(folder / at, r).items()
            }
            for at, r in (("burst", result), (stage, native))
        ]
        inner, outer = (
            [
                {p: n for p, n in cloud.items() if (max(map(abs, p[:2])) <= 1) == near}
                for cloud in clouds
            ]
            for near in (True, False)
        )
        peak = 2 if stage.startswith("huge") else 1
        check(
            inner[0] == inner[1]
            and len(inner[0]) == 9
            and set(inner[0].values()) == {peak}
            and all(0 < sum(ring.values()) <= 6 * peak for ring in outer)
            and all(
                kind == "fd_bile" and max(abs(px), abs(py)) == 2 and n <= peak
                for ring in outer
                for (px, py, kind), n in ring.items()
            ),
            f"{stage} bile {clouds[0]}, BN {clouds[1]}",
        )
        check(play("again", ["--load", "burst"], "") == result, f"{stage} reload")
    # The zombies are still stunned when the eyes are clean again.
    for stage in ("boomer", "huge"):
        conditions = initial[stage]["tactics"]["conditions"]
        turns = conditions["blinded"] // 100
        last = play("blind", ["--load", stage], "." * (turns - 1))
        clear = play("clear", ["--load", "blind"], ".")
        goo = {k: n - 100 * turns for k, n in conditions.items() if k == "glowing"}
        check(
            last["tactics"]["conditions"].get("blinded") == 100
            and clear["elapsed_moves"] == 100 * turns
            and clear["tactics"]["conditions"] == goo,
            f"{stage} effects end at the wrong time",
        )
    say("Verified four bile bursts on both sides of the killing blow")


# These kinds keep the minute tick and the random stream of older campaigns.
CLASSIC_FIELDS = {
    "fd_fire",
    "fd_smoke",
    "fd_toxic_gas",
    "fd_nuke_gas",
    "fd_web",
    "fd_fungal_haze",
    "fd_acid",
    "fd_electricity",
    "fd_fog",
    "fd_cold_air2",
    "fd_water",
    "fd_fungicidal_gas",
    "fd_bile",
    "fd_milk",
}


def native_field_kinds(stage, report, source, cells, slot):
    """Compare the tile, intensity and age of every field in the imported area."""
    expected = bn_fields(cells, source["player"]["abs_pos"][2])
    actual = saved_fields(slot, report)
    wrong = sorted(expected.items() ^ actual.items())
    kinds = {kind for _, _, kind in expected}
    check(
        expected
        and not wrong
        and (stage != "every" or len(kinds) == len(expected) == 85)
        and not report["weather"]["precipitation"]
        and not report["monsters"],
        f"{stage} changed a BN field during import: {wrong[:8]}",
    )


def continue_field_kinds(play, initial, folder, say):
    """Let the fields of BN age in CRT and meet each later BN save on its turn."""

    def later(slot, start, keys, moves):
        report = play(slot, ["--load", start], keys)
        check(report["elapsed_moves"] == moves, f"{start} waited for the wrong time")
        return saved_fields(folder / slot, report)

    def native(stage):
        return saved_fields(folder / stage, initial[stage])

    def levels(fields):
        return {at: n for at, (n, _) in fields.items() if at[2] not in CLASSIC_FIELDS}

    # In a closed cell only the half-life and the outdoor age count.
    for level in (1, 2, 3):
        stage = f"cells_{level}"
        for start, keys, moves, end in (
            (f"{stage}_start", "~1", 6_000, "minute"),
            (f"{stage}_minute_crt", "~1" * 9, 60_000, "ten"),
        ):
            actual = levels(later(f"{stage}_{end}_crt", start, keys, moves))
            expected = levels(native(f"{stage}_{end}"))
            wrong = sorted(actual.items() ^ expected.items())
            check(expected and not wrong, f"{stage} after {end}: {wrong[:8]}")
    # A gas in an open pen moves by chance. BN and CRT may lose a level of it
    # on different turns, but none of it may leave the pen or grow.
    pens = {kind: (x, y) for x, y, kind in native("plume_start")}
    for start, keys, moves, end in (
        ("plume_start", "~1", 6_000, "minute"),
        ("plume_minute_crt", "~1" * 9, 60_000, "ten"),
    ):
        actual, expected = (
            levels(fields)
            for fields in (
                later(f"plume_{end}_crt", start, keys, moves),
                native(f"plume_{end}"),
            )
        )
        for kind, (x, y) in pens.items():
            if kind in CLASSIC_FIELDS:
                continue
            mine, theirs = (
                sum(n for (*_, name), n in cloud.items() if name == kind)
                for cloud in (actual, expected)
            )
            check(
                abs(mine - theirs) <= 1
                and all(
                    max(abs(px - x), abs(py - y)) <= 1
                    for px, py, name in actual
                    if name == kind
                ),
                f"{kind} plume after {end} at ({x}, {y}): {mine}, BN {theirs}",
            )
    # A vent waits for one turn and then fills 25 tiles. The bolts of a shock
    # vent are random, and CRT moves a swarm of bees instead of copying it. The
    # new gas can be a second older in BN, which visits the tiles in its order.
    check(
        later("vents", "sources_start", ".", 100).keys()
        == native("sources_start").keys(),
        "a vent opened on its first turn",
    )
    actual, expected = (
        {
            at: n
            for at, (n, _) in cloud.items()
            if at[2] not in ("fd_electricity", "fd_bees")
        }
        for cloud in (later("vents", "vents", ".", 200), native("sources_burst"))
    )
    wrong = sorted(actual.items() ^ expected.items())
    check(len(expected) == 79 and not wrong, f"the vents differ: {wrong[:8]}")
    say("Verified the age and spread of imported fields for ten minutes")


def conjured(slot):
    """The turns that are left for each conjured item when BN is imported."""
    world = json.loads(slot.read_bytes())["game"]["state"]["world"]
    return {
        row["object"]["kind"]: row["object"]["native"]["conjured"]
        for row in world["inventory"]["carried"]
        if "conjured" in row["object"].get("native", {})
    }


def created(report):
    """The seconds left of each item that a spell made in CRT."""
    creations = report["powers"]["magic"]["arcana"]["creations"]
    items = {it["instance"]: it["id"] for it in report["item_instances"]}
    return {items[row["instance"]]: row["effect"]["seconds"] for row in creations}


def teach(path, spell):
    """Give the survivor of a copied save one spell and the wits to cast it.

    Intelligence raises the damage, but not the reach or the time. The spells
    of the druid keep the average intelligence of the BN test, so that their
    damage compares.
    """
    head, text = path.read_text(encoding="utf-8").split("\n", 1)
    save = json.loads(text)
    player = save["player"]
    check(head.startswith("#") and not spellbook(player), f"{path} knows a spell")
    if not spell.startswith("druid_"):
        player["int_max"] = player["int_cur"] = 20
    player["magic"].update(mana=2200, spellbook=[dict(id=spell, xp=0)])
    player["skills"]["spellcraft"].update(level=10, highestlevel=10)
    path.write_text(f"{head}\n{json.dumps(save)}", encoding="utf-8")


def native_spell_rules(stage, report, source, cells, slot):
    """Compare what a spell did to its targets, the ground and the hands.

    Return the turns that BN has left for each binding and conjured item.
    """
    native_burst(stage, report, source, cells, slot)
    ox, oy, z = report["bn_import"]["world"]["origin"]
    player = source["player"]
    pets = [m["pos_abs"] for m in source["active_monsters"] if m["friendly"] < 0]
    friends = [
        [ox + m["position"][0], oy + m["position"][1], z]
        for m in report["monsters"]
        if m["attitude"] == "friend"
    ]
    weapon = [player["weapon"]] if "typeid" in player.get("weapon", {}) else []
    items = [*weapon, *player["worn"], *player["inv"]]
    lasting = {
        it["typeid"]: int(it["item_vars"]["ethereal"])
        for it in items
        if "ethereal" in it.get("item_vars", {})
    }
    effects = {name for m in source["active_monsters"] for name in m["effects"]}
    check(
        friends == pets
        and report["inventory"] == {it["typeid"]: 1 for it in items}
        and report["equipment"]["weapon"] == (weapon[0]["typeid"] if weapon else None)
        and conjured(slot) == lasting,
        f"{stage} changed a pet or a conjured item during import",
    )
    # CRT does not keep these effects on a monster of a BN save. It must say so.
    check(
        omits(report, "Unsupported monster effects were omitted.")
        == bool(effects & {"entangled", "root_impale", "corroding", "zapped"})
        and effects
        <= {"entangled", "root_impale", "corroding", "zapped", "stunned", "pet"},
        f"{stage} lost {effects} in silence",
    )
    return lasting | {
        name: effect["duration"]
        for m in source["active_monsters"]
        for name in ("entangled", "root_impale")
        if (effect := bn_effect(m, name))
    }


def continue_casts(play, initial, expected, folder, say):
    """Cast in CRT what the BN test cast and compare who and what it reached."""

    def health(report):
        found = {m["id"]: m["hp"] for m in report["monsters"]}
        return found | {"player": sum(wounds(report).values())}

    def wounds(report):
        return {name: part["hp"] for name, part in report["injuries"]["parts"].items()}

    def strengths(slot, report):
        return {key: field[0] for key, field in saved_fields(slot, report).items()}

    def held(report):
        (row,) = report["powers"]["magic"]["affected"]
        (effect,) = row["effects"]
        return effect["seconds"]

    for stage, (spell, keys, after) in SPELLS.items():
        # Even a master can fail. Then the same keys try again.
        for tries in range(1, 7):
            result = play("cast", ["--load", stage], keys * tries)
            if result["powers"]["report"]["complete"]:
                break
        else:
            raise RuntimeError(f"{spell} failed {tries} times")
        before, native = initial[stage], initial[after]
        rule = stage.split("_")[0]
        if rule in ("grasp", "roots"):
            later = play("later", ["--load", "cast"], "." * 10)
            (target,) = before["monsters"]
            (hurt,), (rested,) = result["monsters"], later["monsters"]
            # The limits of the BN test, which are 90% to 110% behind armor.
            least, most = {"grasp": (7, 8), "roots": (0, 3)}[rule]
            binding = {"grasp": "entangled", "roots": "root_impale"}[rule]
            ok = (
                least <= target["hp"] - hurt["hp"] <= most
                and rested["hp"] == hurt["hp"]
                # The cast itself takes up to two of the turns that BN has left.
                and 0 <= expected[after][binding] - held(result) <= 2
                and held(result) - held(later)
                == expected[after][binding] - expected[f"{rule}_later"][binding]
            )
        elif rule in ("blast", "cone", "line"):
            ok = strengths(folder / "cast", result) == strengths(folder / after, native)
        elif rule == "mend":
            # The dog may bite the zombie in the meantime, but nothing heals it.
            now, then = health(result), health(native)
            ok = (
                now["mon_dog"] == then["mon_dog"]
                and now["mon_zombie"] <= then["mon_zombie"]
            )
        elif rule == "conjure":
            weapon = result["equipment"]["weapon"]
            made = expected[after].items() - expected[stage].items()
            ok = weapon == "tentacle_whip" and created(result) == dict(made)
        else:
            hit = [
                {name for name, hp in health(before).items() if now.get(name, 0) < hp}
                for now in (health(result), health(native))
            ]
            # The dog may also bite the zombie, so count the hits of the spell.
            struck = len(hit[1] - {"player"})
            ok = hit[0] == hit[1] and result["powers"]["report"]["hits"] == struck
        check(ok, f"{spell} did not do in CRT what {after} shows in BN")
        resumed = play("reopened", ["--load", "cast"], "")
        check(
            (folder / "reopened").read_bytes() == (folder / "cast").read_bytes()
            and resumed["monsters"] == result["monsters"],
            f"{spell} changed on reload",
        )
    say(f"Verified {len(SPELLS)} spells against BN")


def continue_spell_rules(play, initial, say):
    """Hold the conjured weapons of BN until their last turn."""

    def hands(report):
        return report["inventory"], report["equipment"]["weapon"]

    for start, keys, end in (
        ("conjure_last", ".", "conjure_gone"),
        ("conjure_gone", "~1" * 58, "conjure_gone"),
        ("conjure_wait", "~1", "conjure_after"),
    ):
        after = play("conjure_wait", ["--load", start], keys)
        check(
            hands(after) == hands(initial[end]),
            f"{start} left {hands(after)}, BN {hands(initial[end])}",
        )
    check(after["elapsed_moves"] == 354_000, "the conjured whip was not waited out")
    say("Verified the last turn of two conjured weapons")


def native_death_fields(stage, report, source, cells, slot):
    """Compare every intensity and age, including tiles outside player sight."""
    actual = saved_fields(slot, report)
    if stage.endswith("_alive"):
        (native,) = source["active_monsters"]
        (target,) = report["monsters"]
        check(
            not actual
            and native["typeid"] == target["id"]
            and target["hp"] == native["hp"] == 1,
            f"{stage} expected an injured creature on clear ground",
        )
        return
    expected = bn_fields(cells, source["player"]["abs_pos"][2])
    check(
        # Each capture has a single material on an initially clear map.
        len({kind for _, _, kind in expected}) == 1
        and expected == actual
        and not report["monsters"]
        and not source["active_monsters"]
        and not bn_ground(source, cells)
        and not crt_ground(report),
        f"{stage} failed to preserve a native death field",
    )


def continue_death_fields(play, initial, folder, say):
    """Hit the original creature after removing the BN saves, then reload."""
    for stage, (kind, keys, low, high) in DEATH_FIELDS.items():
        source = stage + "_alive"
        start = ["--load", source]
        if len(keys) == 2:
            missed = play("missed", start, keys[0])
            check(
                not missed["kills"] and len(missed["monsters"]) == 1,
                f"{stage} expected a dodge before the killing blow",
            )
            start = ["--load", "missed"]
        result = play("killed", start, keys[-1])
        released = saved_fields(folder / "killed", result)
        native = saved_fields(folder / stage, initial[stage])
        x, y, _ = initial[source]["bn_import"]["current_position"]
        center = (x + 1, y, kind)
        amount = sum(n for n, _ in released.values())
        check(
            result["kills"] == 1
            and not result["monsters"]
            and not crt_ground(result)
            and not result["tactics"]["corpses"]
            and center in native
            and released.get(center) == native[center]
            and all(f == kind and px <= x + 1 for px, _, f in released)
            and low <= amount <= high
            and result["fields"] == initial[stage]["fields"],
            f"{stage} wrong death yield, source or wall crossing",
        )
        resumed = play("reopened", ["--load", "killed"], "")
        check(
            resumed == result
            and (folder / "reopened").read_bytes() == (folder / "killed").read_bytes(),
            f"{stage} changed a cloud or corpse on reload",
        )
    say("Verified five death fields on both sides of the killing blow")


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
        result = play("picked", ["--load", stage], f",/{kind}..")
        (carried_item,) = (it for it in result["item_instances"] if it["id"] == kind)
        check(
            floor["instance"] == carried_item["instance"]
            and carried_item["position"] is None
            and carried_item["wreck_damage"] == damage
            and result == play("retained", ["--load", "picked"], ""),
            f"{stage} changed physical wreck during pickup or reload",
        )
    start = ["--load", "emp_ready"]
    armed = play("armed", start, ";2@7...")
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
        and after == play("direct", start, ";2@7....")
        and after == play("again", ["--load", "after"], ""),
        "EMP lost rounds, changed wear, or counted excess damage as HP",
    )
    say("Verified wrecks and ammunition after deleting all BN inputs")


def native_explosive(stage, report, source, cells):
    """A lit stick explodes in the turn that finds its charges used up."""
    player = source["player"]
    held = [*player.get("inv", []), *filter(None, [player.get("weapon")])]
    sticks = [
        (it, x, y)
        for it, x, y in [
            *((it, 0, 0) for it in held),
            *floor_items(source, cells),
        ]
        if it["typeid"] == "dynamite_act"
    ]
    check(len(sticks) == (not stage.endswith("_out")), f"{stage} BN sticks")
    x, y = report["player"]
    ids = {i["instance"] for i in report["item_instances"] if i["id"] == "dynamite_act"}
    fuses = [
        (
            bomb["item"] in ids,
            bomb["position"]["x"] - x,
            bomb["position"]["y"] - y,
            bomb["detonate_at"],
        )
        for bomb in report["active_explosives"]
    ]
    check(
        fuses
        == [
            (
                True,
                dx,
                dy,
                100 * max(1, it.get("charges", 0) + 1 - it.get("turns_active", 0)),
            )
            for it, dx, dy in sticks
        ]
        and len(ids) == len(sticks)
        and report["inventory"] == carried(source)
        and ground_ids(crt_ground(report)) == ground_ids(bn_ground(source, cells))
        # The fish that BN spawns in a river are far outside the imported map.
        and zombie_health(report)
        == sorted(
            (*m["pos_abs"], m["hp"])
            for m in source["active_monsters"]
            if m["typeid"] == "mon_zombie"
        ),
        f"{stage} fuse, place, equipment or creature health",
    )


def zombie_health(report):
    """BN positions, because a blast in the hand also throws the survivor."""
    x, y, z = report["bn_import"]["world"]["origin"]
    return sorted(
        (x + m["position"][0], y + m["position"][1], z, m["hp"])
        for m in report["monsters"]
    )


def continue_explosives(play, initial, say):
    """Burn each imported fuse down without BN and compare it with BN's blast."""
    for stage, keys, end in (
        ("ground_lit", "", "ground_out"),
        ("ground_late", "", "ground_out"),
        ("reloaded_lit", "", "reloaded_out"),
        # The survivor carries the stick two squares before it goes off.
        ("carried_late", "66", "carried_out"),
        ("thrown_held", None, "thrown_out"),
        ("thrown_down", "", "thrown_out"),
        ("zero_lit", "", "zero_once"),
    ):
        start = ["--load", stage]
        (bomb,) = initial[stage]["active_explosives"]
        deadline = bomb["detonate_at"]
        if keys is None:
            # The cursor starts on the nearest zombie, five squares east.
            keys = f";{bomb['item']}@44444."
        burning = play("burning", start, keys)
        waits = (deadline - 1 - burning["elapsed_moves"]) // 100
        burning = play("burning", start, keys + "." * waits)
        (live,) = burning["active_explosives"]
        check(
            live["detonate_at"] == deadline
            and live["item"] == bomb["item"]
            and 0 < deadline - burning["elapsed_moves"] <= 100
            and all(m["hp"] == 80 for m in burning["monsters"]),
            f"{stage} changed the fuse or exploded early",
        )
        after = play("after", ["--load", "burning"], ".")
        native = initial[end]
        check(
            after == play("direct", start, keys + "." * (waits + 1))
            and not after["active_explosives"]
            and "dynamite_act" not in after["inventory"]
            and not crt_ground(after)
            and zombie_health(after) == zombie_health(native),
            f"{stage} blast differs from BN or changes across a save",
        )
        rest = play("rest", ["--load", "after"], "...")
        check(
            [m["hp"] for m in rest["monsters"]] == [m["hp"] for m in after["monsters"]]
            and not rest["active_explosives"],
            f"{stage} exploded twice",
        )
        say(f"Verified {stage} until its only blast")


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
    for item, spent in (("grenade_emp", 381), ("scrambler", 383)):
        start = ["--load", item + "_before"]
        armed = play("fuse", start, ";2@7...")
        (live,) = armed["active_explosives"]
        x, y = armed["player"]
        check(
            live["detonate_at"] == 300
            and live["position"] == {"x": x, "y": y - 1}
            and live["item_id"] == item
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
            and after == play("direct", start, ";2@7...."),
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
                == 3300 - (spent - 300)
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


def continue_turret(play, initial, say):
    """Run from every intermediate save, without the BN files or the RNG stream."""

    def player_hp(report):
        return sum(part["hp"] for part in report["injuries"]["parts"].values())

    def hulk(report):
        return next(m for m in report["monsters"] if m["id"] == "mon_zombie_hulk")

    def advance(begin, turns):
        result = play("after", ["--load", begin], "." * turns)
        check(result == play("again", ["--load", "after"], ""), f"{begin} shot resume")
        return result

    def state(report):
        turret = light_turret(report)
        return (
            turret["gun_attacks"],
            turret.get("move_debt_hundredths", 0),
            turret["robot_ammo"],
        )

    def shots(report):
        return (report["combat_report"] or {}).get("attacks", [])

    for side, rounds in (("friendly", 4), ("hostile", 1)):
        stages = [f"{side}_{phase}" for phase in ("start", "aim", "ready", "fired")]
        before = initial[stages[0]]
        for turn, begin in enumerate(stages[:-1]):
            for steps in range(1, 4 - turn):
                end = stages[turn + steps]
                reference = initial[end]
                result = advance(begin, steps)
                check(
                    state(result) == state(reference)
                    and result["elapsed_moves"] == 100 * steps,
                    f"{begin} +{steps} differs from BN {end}",
                )
                fired = rounds if end == stages[-1] else 0
                hits = shots(result)
                check(len(hits) == fired, f"{begin} +{steps} projectile count")
                for hit in hits:
                    trajectory = hit["trajectory"]
                    check(
                        hit["result"] == "hit"
                        and hit["defender"]
                        == (
                            {"monster": "mon_zombie_hulk"}
                            if side == "friendly"
                            else "player"
                        )
                        and trajectory["landing"]
                        == trajectory["aim"]
                        == trajectory["path"][-1]
                        and trajectory["gun"]
                        == {
                            "attack": "gun",
                            "weapon": "ksub2000_turret_fake",
                            "ammo": "9mmfmj",
                        }
                        and hit["damage"]
                        == [{"kind": "bullet", "raw": 31, "blocked": 0, "dealt": 31}],
                        f"{begin} +{steps} shot {hit}",
                    )
                # BN rounds each fractional hit to 30 or 31. CRT applies
                # one deterministic rounding step after armor on each hit.
                damage = player_hp(before) - player_hp(result)
                measured = player_hp(before) - player_hp(reference)
                if side == "friendly":
                    check(damage == measured == 0, f"{begin} friendly fire")
                    damage = hulk(before)["hp"] - hulk(result)["hp"]
                    measured = hulk(before)["hp"] - hulk(reference)["hp"]
                    check(
                        bool(hulk(result)["bleeding"]) == bool(fired),
                        f"{begin} bleeding",
                    )
                check(
                    30 * fired <= measured <= 31 * fired == damage,
                    f"{begin} +{steps} CRT damage {damage}, BN {measured}",
                )
                say(f"Verified {begin} +{steps} against BN {end}")

    for begin in ("screened", "adjacent"):
        result = advance(begin, 3)
        reference = initial["screened_wait" if begin == "screened" else begin]
        check(
            state(result) == state(reference)
            and not shots(result)
            and hulk(result)["hp"] == 480
            and player_hp(result) == player_hp(reference),
            f"{begin} failed to protect the survivor",
        )
    check(state(initial["adjacent_fired"])[2] == {"9mmfmj": 86}, "BN adjacent burst")
    empty = advance("hostile_fired", 1)
    gun = light_turret(empty)["gun_attacks"][0]
    check(
        state(initial["empty_aim"])[1] == 15000
        and gun["shots"] == gun["aimed"] == gun["cooldown"] == 0
        and state(empty)[1] == 0
        and not shots(empty),
        "empty turret tried to aim",
    )
    say("Verified friendly fire protection and no new aim after the last shot")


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


def native_mount_melee(stage, report, source):
    """Compare both sides of a turn boundary, including the saved rider bonus."""
    rider = source["player"]
    animals = {m["id"]: m for m in report["monsters"]}
    check(
        len(report["monsters"]) == len(source["active_monsters"]) == 2,
        f"{stage} duplicated or missing actor",
    )
    horse = animals["mon_horse"]
    ridden = "riding" in rider["effects"]
    x, y, _ = rider["abs_pos"]
    px, py = report["player"]
    for original in source["active_monsters"]:
        actor = animals[original["typeid"]]
        ax, ay, _ = original["pos_abs"]
        check(
            actor["hp"] == original["hp"]
            and actor["position"] == [px + ax - x, py + ay - y],
            f"{stage} {original['typeid']} injury or position",
        )
    parts = report["injuries"]["parts"]
    check(
        horse["ridden"] == ridden
        and (horse["position"] == report["player"]) == ridden
        and horse["name"] == "Willow"
        and report["survivor"]["stamina"] == rider["stamina"]
        and set(parts) == {"head", "torso", "arm_l", "arm_r", "leg_l", "leg_r"}
        and all(
            part["hp"] == rider["body"][name]["hp_cur"] for name, part in parts.items()
        ),
        f"{stage} rider, stamina or injury",
    )
    movement = report["movement"]
    current = -rider["dodge_bonus"]
    following = 4 if ridden else 0
    transition = (
        None if current == following else {"current": current, "next_turn": following}
    )
    check(
        movement.get("mount_dodge_change") == transition
        and ("mount" in movement) == ridden
        and (not ridden or movement["mount"]["dodge_penalty"] == current),
        f"{stage} cached dodge or next stat refresh",
    )
    if stage in ("shared", "projectiles"):
        damage = sum(p["max_hp"] - p["hp"] for p in parts.values())
        check(
            0 < damage < 16 and damage + 90 - horse["hp"] == 16,
            "direct horse hits lost or duplicated damage",
        )


def continue_mount_melee(play, initial, folder):
    """Rider and horse share a tile, but only the rider trades these attacks."""
    zombie = {"monster": "mon_zombie"}
    for stage, key, reference in (
        ("foot", "h", "foot_attack"),
        ("mounted", "l", "attacked"),
    ):
        before = initial[stage]
        cost = 56 if stage == "foot" else 19
        after = play("strike", ["--load", stage], key)
        first = after["combat_report"]["attacks"][0]
        check(
            first["attacker"] == "player"
            and first["defender"] == zombie
            and after["elapsed_moves"] == before["equipment"]["attack_cost"] == cost
            and before["survivor"]["stamina"] - after["survivor"]["stamina"]
            == before["equipment"]["stamina_cost"]
            == 50
            and after["survivor"]["stamina"]
            == initial[reference]["survivor"]["stamina"]
            and after["bn_import"]["current_position"]
            == before["bn_import"]["current_position"],
            f"{stage} rider attack, cost or position",
        )
        # A horse is fast enough to finish the strike before the zombie acts.
        defended = after
        if stage == "mounted":
            defended = play("defend", ["--load", "strike"], ".")
            check(
                defended == play("both", ["--load", stage], "l.")
                and (folder / "defend").read_bytes() == (folder / "both").read_bytes()
                and defended["elapsed_moves"] == 53,
                "mounted counterattack changed across a reload",
            )
        last = defended["combat_report"]["attacks"][-1]
        horse = next(m for m in defended["monsters"] if m["id"] == "mon_horse")
        check(
            last["attacker"] == zombie
            and last["defender"] == "player"
            and last["dodge_roll"] == (30 if stage == "foot" else 10)
            and defended["survivor"]["stamina"] == after["survivor"]["stamina"]
            and horse["hp"] == 90
            and horse["ridden"] == (stage == "mounted"),
            f"{stage} counterattack target, defense or stamina",
        )
    # The same counterattack before process_turn still uses the on-foot roll.
    early = play("early", ["--load", "fresh"], "l.")
    attack = early["combat_report"]["attacks"][-1]
    check(
        early["elapsed_moves"] == 53
        and attack["attacker"] == zombie
        and attack["defender"] == "player"
        and attack["dodge_roll"] == 30
        and early["movement"]["mount_dodge_change"] == {"current": 0, "next_turn": 4},
        "rider penalty changed before the first turn",
    )
    for start, expected, keys, elapsed in (
        ("fresh", "mounted", "...", 102),
        ("fallen", "refreshed", ".", 100),
    ):
        moved = play("turn", ["--load", start], keys)
        check(
            moved["elapsed_moves"] == elapsed
            and "mount_dodge_change" not in moved["movement"]
            and moved["movement"].get("mount", {}).get("dodge_penalty")
            == initial[expected]["movement"].get("mount", {}).get("dodge_penalty"),
            f"{start} dodge did not refresh on the new turn",
        )


def native_mount_fear(stage, report, source):
    """Match the rider, horse and visible threat to BN before replaying any input."""
    rider = source["player"]
    original, enemy = source["active_monsters"]
    horse, foe = report["monsters"]
    movement = report["movement"]
    trained = stage in ("trained", "approached")
    riding = stage != "fallen"
    ox, oy, z = report["bn_import"]["world"]["origin"]

    def absolute(actor):
        x, y = actor["position"]
        return [ox + x, oy + y, z]

    check(
        horse["id"] == original["typeid"] == "mon_horse"
        and horse["name"] == original["unique_name"] == "Willow"
        and absolute(horse) == original["pos_abs"]
        and horse["hp"] == original["hp"]
        and horse["combat_mount"] == bool(original["monster_flags"]) == trained
        and horse["ridden"] == (rider.get("mounted_creature") == 0) == riding
        and (original["mounted_player_id"] == rider["id"]) == riding
        and foe["id"] == enemy["typeid"] == "mon_zombie"
        and absolute(foe) == enemy["pos_abs"]
        and foe["attitude"] == "attack"
        and foe["visible"] == (stage != "hidden"),
        f"{stage} mounted player and threat",
    )
    check(
        report["injuries"]["parts"]["leg_l"]["hp"] == rider["body"]["leg_l"]["hp_cur"]
        and report["injuries"]["pain"] == rider["pain"]
        and report["tactics"]["conditions"].get("downed", 0)
        == 100 * pet_duration(rider, "downed")
        and not movement["mount_refusal"]
        and "mount_fall" not in movement,
        f"{stage} imported fall injuries and effects",
    )
    if not riding:
        check(
            movement["mode"] == "walk"
            and "mount" not in movement
            and movement["posture"] == rider["move_mode"] == "prone"
            and pet_duration(original, "ai_waiting") == 5
            and rider["moves"] == -150
            and rider["pain"] == 6,
            "fallen rider still mounted or missing the fall penalty",
        )
        return
    refused = []
    if stage in ("limit", "refused", "visible"):
        refused = ["north_east", "east", "south_east"]
    elif stage == "near":
        # Walls leave only one possible step or landing.
        refused = ["east"]
    mount = movement["mount"]
    check(
        movement["mode"] == "ride"
        and horse["position"] == report["player"]
        and mount["speed"] == original["speed"] == 300
        and mount["training_level"] == original["training_level"] == int(trained)
        and mount["combat_mount"] == trained
        and mount["refused_directions"] == refused
        and mount["max_spook_chance"]
        == foe.get("mount_spook_chance", 0)
        == (5.9 if stage == "near" else 0),
        f"{stage} threat range, visibility and combat training",
    )


def continue_mount_fear(play, initial, folder):
    """Compare refused and successful steps with their native checkpoints."""
    stopped = play("stopped", ["--load", "limit"], "l")
    expected = initial["refused"]
    check(
        stopped["movement"]["mount_refusal"]
        and stopped["elapsed_moves"] == 7
        and stopped["player"] == expected["player"]
        and stopped["movement"]["mount"] == expected["movement"]["mount"],
        "the horse must spend 20 moves at speed 300 and refuse to approach",
    )
    x, y = stopped["player"]
    for stage, key, dx in (
        ("stopped", "h", -1),
        ("far", "l", 1),
        ("hidden", "l", 1),
        ("trained", "l", 1),
    ):
        moved = play(f"from-{stage}", ["--load", stage], key)
        check(
            moved["elapsed_moves"] == (19 if stage == "stopped" else 12)
            and moved["player"] == moved["monsters"][0]["position"] == [x + dx, y]
            and moved["monsters"][0]["ridden"]
            and not moved["movement"]["mount_refusal"],
            f"{stage} permitted mounted step",
        )
        if stage == "trained":
            check(
                moved["movement"]["mount"] == initial["approached"]["movement"]["mount"]
                and moved["bn_import"]["current_position"]
                == initial["approached"]["bn_import"]["current_position"],
                "trained horse did not reach the BN destination",
            )
    uninterrupted = play("continuous", ["--load", "limit"], "lh")
    check(
        (folder / "continuous").read_bytes() == (folder / "from-stopped").read_bytes()
        and uninterrupted["player"] == [x - 1, y],
        "saving after a refused step changed the retreat",
    )

    # The zombie closes in across open grass. Seed 317 falls on the next
    # calendar turn, after the checkpoint, with several free landing tiles.
    before = play("before-fall", ["--load", "visible"], "." * 85)
    fallen = play("after-fall", ["--load", "before-fall"], ".")
    straight = play("whole-fall", ["--load", "visible"], "." * 86)
    fall = fallen["movement"]["mount_fall"]
    check(
        before["movement"]["mount"]["max_spook_chance"] > 0
        and fall["from"] == before["player"] == fallen["monsters"][0]["position"]
        and fall["to"] == fallen["player"] != before["player"]
        and fall["moves"] == 250
        and not fallen["monsters"][0]["ridden"]
        and "mount" not in fallen["movement"]
        and fallen == straight
        and (folder / "after-fall").read_bytes()
        == (folder / "whole-fall").read_bytes(),
        "mount, rider or fear rolls changed across a split replay",
    )


def native_pet_horse(stage, report, source):
    """BN writes the learned combat mount flag as an integer in monster_flags."""
    (original,) = source["active_monsters"]
    (horse,) = report["monsters"]
    info = report["mobility"]["training_preview"]
    trained = stage == "trained"
    check(
        horse["id"] == original["typeid"] == "mon_horse"
        and horse["name"] == original["unique_name"] == "Willow"
        and horse["hp"] == original["hp"] == 90
        and info["max_hp"] == (108 if trained else 90)
        and info["level"] == original["training_level"] == int(trained)
        and info["combat_mount"] == bool(original["monster_flags"]) == trained
        and info["can_train"] != trained
        and horse["animal_care"]["well_fed_seconds"]
        == pet_duration(original, "well_fed")
        and horse["pet_bond"]["bond_level"] == original["pet_bond_level"]
        and horse["pet_bond"]["bonding_seconds"]
        == pet_duration(original, "pet_bonding"),
        f"{stage} saved horse training, food, combat flag and bond",
    )


def continue_pet_horse(play, initial, folder):
    """Compare the first lesson with a horse trained by BN and reopen its save."""
    trained = play("lesson", ["--load", "ready"], "._6+")
    expected = initial["trained"]
    (horse,) = trained["monsters"]
    check_lesson(trained, expected, 360000)
    check(
        horse["pet_bond"] == expected["monsters"][0]["pet_bond"]
        and horse["training_level"] == 1
        and horse["hp"] == 90
        and horse["max_hp"] == 108
        and play("again", ["--load", "lesson"], "") == trained
        and (folder / "again").read_bytes() == (folder / "lesson").read_bytes(),
        "training did not preserve the horse's combat flag and health on reload",
    )


def native_pet_training(stage, report, source):
    """Check the dog's actual level, the handler and the interrupted BN lesson."""
    player = source["player"]
    (original,) = source["active_monsters"]
    (dog,) = stair_dogs(report)
    skill = player["skills"]["survival"]["level"]
    level = original["training_level"]
    fed = pet_duration(original, "well_fed")
    owner = original["bonded_character_id"]
    info = report["mobility"]["training_preview"]
    check(
        report["mobility"]["train"]
        and dog["name"] == original["unique_name"] == "Cedar"
        and dog["hp"] == original["hp"] == 30
        and dog.get("training_level", 0) == info["level"] == level
        and info["max_level"] == 3
        and dog.get("max_hp", 30) == info["max_hp"] == (30, 36, 43, 51)[level]
        and info["skill"] == "survival"
        and info["min_skill"] == 3
        and info["skill_level"] == skill
        and info["can_train"] == (level < 3 and skill >= 3 and fed > 0)
        and info["well_fed"] == (fed > 0)
        and dog["animal_care"]["well_fed_seconds"] == fed
        and info["bonded"] == (owner == player["id"])
        and dog["pet_bond"]
        == {
            "bond_level": original["pet_bond_level"],
            "bonding_seconds": pet_duration(original, "pet_bonding"),
            "bonded_character_id": owner if owner > 0 else None,
        },
        f"{stage} training level, health, food, skill and bond",
    )
    paused = bool(player["backlog"])
    job = player["backlog"][0] if paused else player["activity"]
    left = job.get("moves_left") if job["type"] == "ACT_TRAIN_PET" else None
    check(
        info["paused"] == paused == (stage == "paused")
        and info["remaining_moves"] == left
        and info["moves"] == info["elapsed_moves"] == (left or 360000)
        and info["waiting_seconds"] == pet_duration(original, "ai_waiting"),
        f"{stage} active or suspended training and wait",
    )
    if left is not None:
        refs = job["monsters"]
        check(
            job["moves_total"] == 360000
            and len(refs) == (2 if stage in ("resumed", "last") else 1)
            and all(r == refs[0] for r in refs),
            f"{stage} retained training partner",
        )


def check_lesson(actual, expected, work):
    """The BN fixture advances the lesson alone. CRT also simulates cold exposure."""
    speed = actual["load"]["speed"]

    # At DEX 8 the current speed is also the amount of work per second.
    # On this cold night the trainer slows from 100 as the lesson progresses.
    def elapsed(moves):
        return (moves + speed - 1) // speed * 100

    reference = expected["mobility"]["training_preview"]
    check(
        work <= actual["elapsed_moves"] <= elapsed(work)
        and actual["elapsed_moves"] % 100 == 0
        and actual["mobility"]["training_preview"]
        == dict(reference, elapsed_moves=elapsed(reference["moves"])),
        "training work, elapsed time and next lesson estimate",
    )


def continue_pet_training(play, initial, folder):
    """Match both a resumed lesson and the bonded handler's final level to BN."""

    def preview(state):
        return state["mobility"]["training_preview"]

    def match(actual, stage, moves):
        expected = initial[stage]
        (dog,) = stair_dogs(actual)
        (other,) = stair_dogs(expected)
        check_lesson(actual, expected, moves)
        check(
            dog["hp"] == other["hp"]
            and dog.get("max_hp") == other.get("max_hp")
            and dog.get("training_level") == other.get("training_level")
            and dog["pet_bond"] == other["pet_bond"]
            and dog["animal_care"]["well_fed_seconds"]
            == other["animal_care"]["well_fed_seconds"],
            f"{stage} lesson, time, health and bonding",
        )

    partial = play("partial", ["--load", "ready"], "x_6+")
    match(partial, "paused", 1000)
    resumed = play("second-pause", ["--load", "paused"], "x_6+")
    check(
        resumed["elapsed_moves"] == 1000
        and preview(resumed)["waiting_seconds"]
        == preview(initial["resumed"])["waiting_seconds"] - 10
        and preview(resumed)["remaining_moves"] == 358000
        and preview(resumed)["paused"]
        and preview(resumed)["level"] == 0,
        "a resumed lesson adds an hour of waiting without resetting its progress",
    )
    for stage in ("training", "later", "paused", "resumed", "last"):
        end = play(stage + "-end", ["--load", stage], "._6+")
        match(end, "done", preview(initial[stage])["remaining_moves"])
    split = play("split", ["--load", "partial"], "._6+")
    match(split, "done", 360000)
    check(
        play("nonstop", ["--load", "ready"], "x_6+._6+") == split
        and (folder / "nonstop").read_bytes() == (folder / "split").read_bytes(),
        "reloading a partial lesson changed the final checkpoint",
    )
    match(play("capped", ["--load", "bonded"], "._6+"), "maximum", 360000)


def native_play(stage, report, source):
    """Compare the active or suspended job, the real partner and both clocks."""
    player = source["player"]
    (original,) = source["active_monsters"]
    (dog,) = stair_dogs(report)
    active = player["activity"]
    paused = stage == "paused"
    job = player["backlog"][0] if paused else active
    left = job.get("moves_left") if job["type"] == "ACT_PLAY_WITH_PET" else None
    preview = report["mobility"]["play_preview"]
    morale = [
        p["bonus"] for p in player["morale"] if p["type"] == "morale_play_with_pet"
    ]
    check(
        dog["name"] == original["unique_name"] == "Cedar"
        and dog["pet_bond"]["bond_level"] == original["pet_bond_level"]
        and dog["pet_bond"]["bonding_seconds"] == pet_duration(original, "pet_bonding")
        and report["mobility"]["play"]
        and preview["remaining_moves"] == left
        and preview["paused"] == paused
        and preview["waiting_seconds"] == pet_duration(original, "ai_waiting")
        and report["training"]["pet_play_morale"]
        == preview["morale_bonus"]
        == sum(morale)
        and len(morale) == int(stage == "done"),
        f"{stage} imported activity, partner, wait, bond and morale",
    )
    check(
        (left is None) == (stage in ("before", "done")),
        f"{stage} native play activity state",
    )
    if left is not None:
        refs = job["monsters"]
        check(
            len(refs) == (2 if stage == "resumed" else 1)
            and all(r == refs[0] for r in refs)
            and preview["min_moves"] == preview["max_moves"] == left
            and preview["min_elapsed_moves"] == preview["max_elapsed_moves"] == left,
            f"{stage} retained play work and repeated references",
        )


def continue_play(play, initial, folder):
    """Resume after deleting the sources and compare split and direct histories."""

    def preview(state):
        return state["mobility"]["play_preview"]

    def finish(state, moves):
        check(
            state["elapsed_moves"] == moves
            and preview(state)["remaining_moves"] is None
            and preview(state)["waiting_seconds"] == 0
            and not preview(state)["paused"]
            and 3 <= state["training"]["pet_play_morale"] <= 10,
            "complete only the remaining play activity and clear its wait",
        )

    cancelled = play("cancel", ["--load", "before"], "n")
    check(
        cancelled["elapsed_moves"] == 0
        and cancelled["monsters"] == initial["before"]["monsters"]
        and cancelled["training"]["pet_play_morale"] == 0,
        "declining play must not start bonding or award morale",
    )
    # Pick up the exact ten missing turns from the real initial job.
    partial = play("partial", ["--load", "playing"], "x_6y")
    check(
        partial["elapsed_moves"] == 1000
        and preview(partial) == preview(initial["paused"])
        and partial["monsters"][0]["pet_bond"]
        == initial["paused"]["monsters"][0]["pet_bond"],
        "play for ten seconds, then pause the same job",
    )
    remaining = preview(initial["later"])["remaining_moves"]
    for stage in ("later", "paused", "resumed"):
        end = play(stage + "-end", ["--load", stage], "._6y")
        finish(end, remaining)
    # Resumption adds the new wait to the old one while progress stays fixed.
    resumed = play("second-pause", ["--load", "paused"], "x_6y")
    check(
        preview(resumed)["waiting_seconds"]
        == preview(initial["resumed"])["waiting_seconds"] - 10
        and preview(resumed)["remaining_moves"] == remaining - 1000
        and resumed["training"]["pet_play_morale"] == 0,
        "second pause preserves accumulated waiting time without early morale",
    )
    split = play("split", ["--load", "second-pause"], "._6y")
    finish(split, remaining)
    check(
        play("nonstop", ["--load", "paused"], "x_6y._6y") == split
        and (folder / "nonstop").read_bytes() == (folder / "split").read_bytes(),
        "resuming play changed the checkpoint or random award",
    )


def native_food(stage, report, source):
    """Compare physical portions, taming, both clocks and the saved bond target."""
    (original,) = source["active_monsters"]
    (dog,) = stair_dogs(report)
    care = dog["animal_care"]
    tame = "pet" in original["effects"]
    owner = original["bonded_character_id"]
    bond = {
        "bond_level": original["pet_bond_level"],
        "bonding_seconds": pet_duration(original, "pet_bonding"),
        "bonded_character_id": owner if owner > 0 else None,
    }
    check(
        dog["name"] == original["unique_name"] == "Cedar"
        and care["tame"] == tame == (original["friendly"] == -1)
        and care["well_fed_seconds"] == pet_duration(original, "well_fed")
        and dog.get("pet_bond") == (bond if tame else None)
        and owner == (source["player"]["id"] if stage in ("bonded", "last") else -1),
        f"{stage} dog, food and bonding timers",
    )
    portions = {it["typeid"]: it.get("charges", 1) for it in source["player"]["inv"]}
    check_supplies(report, portions, carried=True)
    check(
        report["inventory"].get("dogfood", 0) == portions.get("dogfood", 0),
        f"{stage} remaining rations",
    )


def continue_food(play, initial, folder):
    """Resume the second-serving question and compare both ends of the bond scale."""

    def compare_meal(stage, actual, moves):
        (dog,) = stair_dogs(actual)
        (original,) = stair_dogs(initial[stage])
        check(
            actual["elapsed_moves"] == moves
            and actual["inventory"] == initial[stage]["inventory"]
            and dog["animal_care"]["tame"] == original["animal_care"]["tame"]
            and dog["animal_care"]["well_fed_seconds"]
            == original["animal_care"]["well_fed_seconds"],
            f"{stage} portions, time and taming",
        )
        if stage == "refreshed":
            # The engines roll independently during the eight-hour bonding window.
            bond = dog["pet_bond"]
            check(
                (bond["bond_level"], bond["bonding_seconds"])
                in ((1, 28797), (2, 57597))
                and bond["bonded_character_id"] is None,
                "refeeding bond roll",
            )
        else:
            check(
                dog.get("pet_bond") == original.get("pet_bond"),
                f"{stage} bond and owner",
            )

    wrong = "_6w."
    feed = "_6w]."
    refused = play("wrong", ["--load", "before"], wrong)
    compare_meal("refused", refused, 100)
    tamed = play("fed", ["--load", "wrong"], feed)
    compare_meal("tamed", tamed, 200)
    pending = play("question", ["--load", "fed"], feed)
    check(
        pending["mobility"]["feed"]["confirm"]
        and pending["elapsed_moves"] == 200
        and pending["inventory"] == tamed["inventory"],
        "a second helping waits for confirmation",
    )
    declined = play("no", ["--load", "question"], "n")
    compare_meal("declined", declined, 300)
    again = play("again", ["--load", "no"], feed + ".")
    compare_meal("refreshed", again, 400)
    check(
        play("nonstop", ["--load", "before"], wrong + feed + feed + "n" + feed + ".")
        == again
        and (folder / "nonstop").read_bytes() == (folder / "again").read_bytes(),
        "resumed meals and bonding roll",
    )
    bonded = play("owner", ["--load", "trusted"], feed)
    compare_meal("bonded", bonded, 100)
    last = play("final", ["--load", "owner"], feed + ".")
    compare_meal("last", last, 200)


LEATHER_BARDING = "leather_armor_small_quadruped"
ACID_BARDING = "acidchitin_armor_small_quadruped"


def pet_armor(report):
    (dog,) = stair_dogs(report)
    return dog["pet_armor"]


def native_armor(stage, report, source, cells):
    """Check the worn slot, pack and resistance values measured by the native test."""
    if stage == "dead":
        native_bag(stage, report, source, cells)
        check_supplies(report, {ACID_BARDING: 1}, carried=True)
        return
    (dog,) = source["active_monsters"]
    gear = dog.get("armor_item")
    kind = gear["typeid"] if gear else None
    weight, protection = {
        None: (0, {}),
        LEATHER_BARDING: (3000000, {"bash": 8, "cut": 8, "stab": 6, "bullet": 8}),
        ACID_BARDING: (
            5362000,
            {"bash": 15, "cut": 15, "stab": 12, "bullet": 15, "acid": 7, "heat": 2},
        ),
    }[kind]
    native_bag(stage, report, source, cells, weight)
    armor = pet_armor(report)
    check(
        armor["kind"] == kind
        and armor["equipped"]
        == armor["native_armor"]
        == ("monster_armor" in dog["effects"])
        == (gear is not None)
        and (not gear or gear["item_vars"]["pet_armor"] == "true")
        and armor["armor"] is None
        and armor["protection"] == protection
        and armor["weight_mg"] == pet_bag(report)["weight_mg"] == 772000 + weight
        and armor["capacity_mg"] == 9000000
        and pet_bag(report)["volume_ml"] == 250,
        f"{stage} separate armor, cargo and protection",
    )


def continue_armor(play, initial, folder):
    """Equip from inventory or the floor. Removing armor leaves it with the dog."""
    choice = "_6i."
    armor = pet_armor(initial["equipped"])
    for stage in ("crowded", "before", "removed"):
        ((_, serial),) = check_supplies(
            initial[stage], {LEATHER_BARDING: 1}, carried=stage == "before"
        )
        fitted = play("fitted", ["--load", stage], choice)
        check(
            fitted["elapsed_moves"] == 200
            and pet_armor(fitted) == {**armor, "native_armor": False, "armor": serial}
            and pet_bag(fitted) == pet_bag(initial["equipped"])
            and leash_state(fitted) == leash_state(initial["equipped"])
            and not bag_ground(fitted),
            f"{stage} fit the selected suit",
        )
        removed = play("unfitted", ["--load", "fitted"], choice)
        check(
            removed["elapsed_moves"] == 400
            and pet_armor(removed) == pet_armor(initial["removed"])
            and pet_bag(removed) == pet_bag(initial["removed"])
            and bag_ground(removed) == bag_ground(initial["removed"])
            and check_supplies(removed, {LEATHER_BARDING: 1}, carried=False)
            == {(LEATHER_BARDING, serial)},
            f"{stage} drop the same suit at the pet's feet",
        )
    check(
        play("nonstop", ["--load", "removed"], choice * 2) == removed
        and (folder / "nonstop").read_bytes() == (folder / "unfitted").read_bytes(),
        "resumed armor change",
    )
    dropped = play("drop-native", ["--load", "equipped"], choice)
    check(
        dropped["elapsed_moves"] == 200
        and bag_ground(dropped) == bag_ground(initial["removed"])
        and pet_armor(dropped) == pet_armor(initial["removed"])
        and pet_bag(dropped) == pet_bag(initial["removed"]),
        "detach the native suit while keeping the loaded bag",
    )


def native_bag(stage, report, source, cells, armor_weight=0):
    """Read the bag, loose inventory, leash and ground from separate BN records."""
    x, y, z = source["player"]["abs_pos"]
    ground = []
    for cell in cells:
        sx, sy, sz = cell["coordinates"]
        pile = cell.get("items", [])
        for i in range(0, len(pile), 3):
            dx, dy, items = pile[i : i + 3]
            ground.extend(
                (it["typeid"], sx * 12 + dx - x, sy * 12 + dy - y)
                for it in items
                if sz == z
            )
    if stage == "crowded":
        # CRT places excess inventory at the owner's feet when only the jacket fits.
        (overflow,) = source["player"]["inv"]
        ground.append((overflow["typeid"], 0, 0))
    check(bag_ground(report) == sorted(ground), f"{stage} pet equipment and floor")
    if stage == "dead":
        check(
            not source["active_monsters"]
            and not stair_dogs(report)
            and len(ground) == 5,
            "pet death dropped gear, contents and corpse",
        )
        return
    (dog,) = source["active_monsters"]
    gear = dog.get("storage_item")
    bag = pet_bag(report)
    contents = [it["typeid"] for it in dog["inv"]]
    weight = {"rock": 500000, "rope_6": 216000}
    volume = {"rock": 250, "rope_6": 360}
    supplies = [it["typeid"] for it in source["player"]["inv"]]
    check(
        all(
            report["inventory"].get(kind, 0) == supplies.count(kind) for kind in weight
        ),
        f"{stage} player supplies",
    )
    check(
        bag["equipped"]
        == ("has_bag" in dog["effects"])
        == bag["native_bag"]
        == (gear is not None)
        and bag["bag"] is None
        and bag["kind"] == (gear["typeid"] if gear else None)
        and [it["kind"] for it in bag["contents"]] == contents
        and bag["capacity_ml"] == (3000 if gear else 0)
        and bag["capacity_mg"] == 9000000
        and bag["weight_mg"]
        == armor_weight + (272000 if gear else 0) + sum(weight[it] for it in contents)
        and bag["volume_ml"] == sum(volume[it] for it in contents)
        and leash_state(report)["native_rope"]
        and leash_state(report)["tied"]
        and dog["tied_item"]["typeid"] == "rope_6_plastic",
        f"{stage} independent bag and leash slots",
    )


def continue_stash(play, initial, folder):
    """Store two items, retrieve one, put it back and unload at the owner's feet."""
    kinds = {"rock": 1, "rope_6": 1}
    ids = dict(check_supplies(initial["before"], kinds, carried=True))
    previous = "before"
    keys = ""
    for stage, action, moves in (
        ("stone", "s", 112),
        ("both", "s", 230),
        ("selected", "t]", 230),
        ("restored", "s", 348),
        ("empty", "d", 548),
    ):
        slot = "played-" + stage
        step = "_6a" + action + "."
        after = play(slot, ["--load", previous], step)
        previous = slot
        keys += step
        expected = pet_bag(initial[stage])
        contents = [
            {**it, "slot": {"stored": ids[it["kind"]]}} for it in expected["contents"]
        ]
        check(
            after["elapsed_moves"] == moves
            and pet_bag(after) == {**expected, "contents": contents}
            and leash_state(after) == leash_state(initial[stage])
            and bag_ground(after) == bag_ground(initial[stage])
            and all(
                after["inventory"].get(k, 0) == initial[stage]["inventory"].get(k, 0)
                for k in kinds
            ),
            f"{stage} physical inventory, time and leash",
        )
    check(
        dict(check_supplies(after, kinds, carried=False)) == ids
        and play("nonstop", ["--load", "before"], keys) == after
        and (folder / previous).read_bytes() == (folder / "nonstop").read_bytes(),
        "resumed stash and original item identities",
    )
    second = play("retrieve", ["--load", "both"], "_6at].")
    check(
        second["elapsed_moves"] == 0
        and check_supplies(second, {"rope_6": 1}, carried=True)
        and pet_bag(second) == pet_bag(initial["selected"]),
        "retrieve a specific original slot for free",
    )
    empty = play("dump", ["--load", "both"], "_6ad.")
    check(
        empty["elapsed_moves"] == 200
        and bag_ground(empty) == bag_ground(initial["empty"])
        and pet_bag(empty) == pet_bag(initial["empty"]),
        "empty the original pack without removing it",
    )


def continue_bag(play, initial, folder):
    """Fit a carried bag, detach it, then empty the original loaded bag."""
    ((_, serial),) = check_supplies(initial["before"], {"fanny": 1}, carried=True)
    menu = play("choose-bag", ["--load", "before"], "_6")
    options = menu["mobility"]["bag_actions"]
    select = "a" + "]" * options.index({"attach": serial}) + "."
    fitted = play("fitted", ["--load", "choose-bag"], select)
    check(
        fitted["elapsed_moves"] == 200
        and pet_bag(fitted)
        == {**pet_bag(initial["attached"]), "native_bag": False, "bag": serial}
        and leash_state(fitted) == leash_state(initial["attached"]),
        "worn pet bag",
    )
    removed = play("off", ["--load", "fitted"], "_6a.")
    (item,) = [i for i in removed["item_instances"] if i["id"] == "fanny"]
    check(
        removed["elapsed_moves"] == 400
        and item["instance"] == serial
        and bag_ground(removed) == bag_ground(initial["removed"])
        and pet_bag(removed) == pet_bag(initial["removed"])
        and play("nonstop", ["--load", "before"], "_6" + select + "_6a.") == removed
        and (folder / "off").read_bytes() == (folder / "nonstop").read_bytes(),
        "empty bag round trip",
    )
    for name, target, cost in (
        ("attached", "removed", 200),
        ("loaded", "unpacked", 400),
    ):
        after = play("detached", ["--load", name], "_6a.")
        check(
            after["elapsed_moves"] == cost
            and bag_ground(after) == bag_ground(initial[target])
            and pet_bag(after) == pet_bag(initial[target])
            and leash_state(after) == leash_state(initial[target]),
            f"{name} remove original bag",
        )


def nearby_companions(report):
    """Match companions by position relative to the player, independent of load order."""
    x, y = report["player"]
    return sorted(
        (
            m["position"][0] - x,
            m["position"][1] - y,
            m["id"],
            m.get("name", ""),
            m["hp"],
            m.get("docile", False),
        )
        for m in report["monsters"]
    )


def native_push(stage, report, source):
    """Read the positions and unpaid moves from the actual BN save."""
    x, y, z = source["player"]["abs_pos"]
    active = source["active_monsters"]
    expected = sorted(
        (
            m["pos_abs"][0] - x,
            m["pos_abs"][1] - y,
            m["typeid"],
            m["unique_name"],
            m["hp"],
            "docile" in m["effects"],
        )
        for m in active
    )
    check(
        len(active) == 6
        and all(m["pos_abs"][2] == z and m["friendly"] == -1 for m in active)
        and nearby_companions(report) == expected,
        f"{stage} pushed animals and bystanders",
    )
    balances = {m["unique_name"]: max(0, -m.get("moves", 0)) * 100 for m in active}
    check(
        balances
        == {m["name"]: m.get("move_debt_hundredths", 0) for m in report["monsters"]},
        f"{stage} native move balances",
    )


def continue_push(play, initial, folder):
    """Use the selected pet after a reload and compare the two movement clocks."""
    selected = play("selected", ["--load", "before"], "_4>_8>_2>_6")
    check(
        selected["elapsed_moves"] == 90
        and selected["mobility"]["can_push"]
        and nearby_companions(selected) == nearby_companions(initial["blocked"]),
        "the wall, occupied tile and pit must block all three attempts",
    )
    moved = play("forward", ["--load", "selected"], ">")
    dog = next(m for m in moved["monsters"] if m.get("name") == "Cedar")
    # The native stage is captured immediately after the command. CRT
    # has already returned 30 hundredths of a second at the dog's speed.
    check(
        moved["elapsed_moves"] == 120
        and nearby_companions(moved) == nearby_companions(initial["moved"])
        and dog["move_debt_hundredths"] == 10000 - 30 * dog["base_speed"],
        "a clear push charges one step and returns elapsed movement credit",
    )
    both = play("both", ["--load", "forward"], "_3>")
    check(
        both["elapsed_moves"] == 150
        and nearby_companions(both) == nearby_companions(initial["diagonal"])
        and both == play("direct", ["--load", "before"], "_4>_8>_2>_6>_3>")
        and (folder / "both").read_bytes() == (folder / "direct").read_bytes(),
        "the diagonal drone push changed after a reload",
    )
    # BN replaced the pit with ordinary floor carrying one electrical field.
    # The same dog must still refuse the step, even after removing the BN files.
    sparks = play("avoided", ["--load", "sparks"], "_2>")
    elm = next(m for m in sparks["monsters"] if m.get("name") == "Elm")
    check(
        sparks["elapsed_moves"] == 30
        and nearby_companions(sparks) == nearby_companions(initial["sparks"])
        and not elm.get("move_debt_hundredths"),
        "a forced step into sparks must cost the survivor but leave Elm in place",
    )


def native_orders(stage, report, source):
    x, y, z = source["player"]["abs_pos"]
    native = source["active_monsters"]
    check(
        len(native) == 4
        and all(m["friendly"] == -1 and m["pos_abs"][2] == z for m in native),
        f"{stage} four friendly creatures",
    )
    expected = sorted(
        (
            m["pos_abs"][0] - x,
            m["pos_abs"][1] - y,
            m["typeid"],
            m["unique_name"],
            m["hp"],
            "docile" in m["effects"],
        )
        for m in native
    )
    check(
        nearby_companions(report) == expected,
        f"{stage} saved names and individual drone orders",
    )


def continue_orders(play, initial, folder):
    """Keep names and the selected drone's order across checkpoint boundaries."""
    last = "before"
    keys = ""
    for stage, step in (
        ("named", "_6n달빛."),
        ("friendly", "_8nWillow."),
        ("quiet", "_4o"),
        ("alert", "_4o"),
        ("wide", "_6n가나다라마바사아자차."),
        ("limit", "_6n01234567890123456789."),
    ):
        slot = "played-" + stage
        after = play(slot, ["--load", last], step)
        check(
            after["elapsed_moves"] == 0
            and nearby_companions(after) == nearby_companions(initial[stage]),
            f"{stage} split names and orders",
        )
        last = slot
        keys += step
    check(
        play("nonstop", ["--load", "before"], keys) == after
        and (folder / last).read_bytes() == (folder / "nonstop").read_bytes(),
        "renames and drone orders changed on resume",
    )
    alert = play("rejoined", ["--load", "later"], "_4o")
    check(
        nearby_companions(alert) == nearby_companions(initial["alert"])
        and alert["elapsed_moves"] == 0,
        "resume original drone order",
    )


LEASH_ROPES = ("rope_6", "rope_6_plastic", "rope_30")


def leash_pack(report):
    return {kind: report["inventory"].get(kind, 0) for kind in LEASH_ROPES}


def leash_state(report):
    (dog,) = stair_dogs(report)
    return dog["leash"]


def native_leash(stage, report, source, cells, slot):
    """Compare the dog, the selected rope and the player's remaining real items."""
    pack = [it["typeid"] for it in source["player"]["inv"]]
    check(
        leash_pack(report) == {kind: pack.count(kind) for kind in LEASH_ROPES},
        f"{stage} remaining ropes",
    )
    if stage == "dead":
        (pile,) = [cell["items"] for cell in cells if cell.get("items")]
        x, y, items = pile
        (rope,) = [it for it in items if it["typeid"] == "rope_6"]
        (body,) = [it for it in items if it.get("corpse") == "mon_dog"]
        (drop,) = [it for it in report["item_instances"] if it["id"] == rope["typeid"]]
        (corpse,) = [
            it for it in report["item_instances"] if it["id"] == body["typeid"]
        ]
        px, py = report["player"]
        check(
            not source["active_monsters"]
            and not stair_dogs(report)
            and [x, y] == [7, 6]
            and body["name"] == "Cedar"
            and drop["position"] == corpse["position"] == [px + 1, py]
            and drop["count"] == 1,
            "dead dog's original rope",
        )
        return
    (original,) = source["active_monsters"]
    (dog,) = stair_dogs(report)
    x, y = report["player"]
    effects = original["effects"]
    rope = original.get("tied_item")
    check(
        dog["name"] == original["unique_name"] == "Cedar"
        and dog["position"] == [x + 1, y]
        and dog["hp"] == original["hp"]
        and "pet" in effects
        and dog["leash"]
        == {
            "leashed": "leashed" in effects,
            "tied": "tied" in effects,
            "leading": "led_by_leash" in effects,
            "native_rope": rope is not None,
            "rope": None,
        },
        f"{stage} pet menu and orders",
    )
    imported = json.loads(slot.read_bytes())["game"]["compatibility"]["imported"]
    (row,) = [
        m for m in imported["nearby"]["actors"]["states"] if m["kind"] == "mon_dog"
    ]
    index = row.get("tied_index")
    check(
        (row["items"][index]["id"] if index is not None else None)
        == (rope["typeid"] if rope else None),
        f"{stage} original rope slot",
    )


def continue_leash(play, initial, folder):
    """Resume each command. Compare equipment from BN with the same rope fitted in CRT."""
    ropes = dict.fromkeys(LEASH_ROPES, 1)
    ids = dict(check_supplies(initial["before"], ropes, carried=True))
    previous = "before"
    commands = ""
    for stage, action in (
        ("leashed", "]j"),
        ("tied", "k"),
        ("untied", "k"),
        ("retied", "k"),
        ("leading", "e"),
        ("held", "k"),
        ("freed", "k"),
        ("stopped", "e"),
        ("returned", "j"),
    ):
        target = {"retied": "tied", "freed": "leading"}.get(stage, stage)
        slot = "played-" + stage
        keys = "_6" + action
        commands += keys
        after = play(slot, ["--load", previous], keys)
        previous = slot
        state = leash_state(initial[target])
        check(
            after["elapsed_moves"] == 0
            and leash_pack(after) == leash_pack(initial[target])
            and leash_state(after)
            == {
                **state,
                "native_rope": False,
                "rope": ids["rope_6_plastic"] if state["native_rope"] else None,
            },
            f"{stage} resumed pet interaction",
        )
    check(
        dict(check_supplies(after, ropes, carried=True)) == ids
        and play("nonstop", ["--load", "before"], commands) == after
        and (folder / previous).read_bytes() == (folder / "nonstop").read_bytes(),
        "leash identity and uninterrupted play",
    )
    for stage in ("first", "leashed"):
        detached = play("detached", ["--load", stage], "_6j")
        check(
            detached["elapsed_moves"] == 0
            and leash_state(detached) == leash_state(initial["returned"])
            and len(check_supplies(detached, ropes, carried=True)) == 3,
            f"{stage} return selected native rope",
        )


def stair_dogs(report):
    """Use the pet's proper name to distinguish it from the unnamed mission dog."""
    return [m for m in report["monsters"] if m["id"] == "mon_dog"]


def native_stair_dogs(stage, source, report, imported):
    """Cross-check both animals by absolute position even outside the active floor."""
    player = source["player"]["abs_pos"]
    live = [m for m in source["active_monsters"] if m["typeid"] == "mon_dog"]
    residents = [
        (area["origin"], actor)
        for area in [imported["nearby"], *imported["floors"]]
        for actor in area["actors"].get("states", [])
        if actor["kind"] == "mon_dog"
    ]
    check(
        len(live) == len(residents) == 2, f"{stage} dog population across both floors"
    )
    for original in live:
        name = original["unique_name"]
        (entry,) = [row for row in residents if row[1].get("name", "") == name]
        (x, y, z), dog = entry
        p = dog["position"]
        check(
            dog["mood"]["friendly"]
            and dog["evolution"].get("effect_pet", False)
            == ("pet" in original["effects"])
            == (name == "Cedar")
            and dog.get("docile", False)
            == ("docile" in original["effects"])
            == (stage in {"quiet", "waited", "far"})
            and [x + p["x"], y + p["y"], z] == original["pos_abs"],
            f"{stage} saved position and effects of {name or 'rescue dog'}",
        )
    check(
        sorted(m.get("name", "") for m in stair_dogs(report))
        == sorted(m["unique_name"] for m in live if m["pos_abs"][2] == player[2]),
        f"{stage} active floor dogs",
    )


def native_led_stairs(stage, report, source, slot):
    """Check the original lead and absolute position on either floor."""
    (dog,) = source["active_monsters"]
    imported = json.loads(slot.read_bytes())["game"]["compatibility"]["imported"]
    ((origin, pet),) = [
        (area["origin"], m)
        for area in [imported["nearby"], *imported["floors"]]
        for m in area["actors"].get("states", [])
        if m["kind"] == "mon_dog"
    ]
    x, y, z = origin
    pos = pet["position"]
    leading = "led_by_leash" in dog["effects"]
    check(
        [x + pos["x"], y + pos["y"], z] == dog["pos_abs"]
        and pet["name"] == dog["unique_name"] == "Cedar"
        and pet["mood"]["friendly"]
        and pet["evolution"]["effect_pet"]
        and pet["leashed"]
        and pet.get("led_by_leash", False)
        == leading
        == (stage not in ("loose", "below"))
        and pet["items"][pet["tied_index"]]["id"]
        == dog["tied_item"]["typeid"]
        == "rope_6",
        f"{stage} imported dog and original rope",
    )
    residents = stair_dogs(report)
    check(
        len(residents) == int(z == source["player"]["abs_pos"][2]),
        f"{stage} active dog count",
    )
    if residents:
        (m,) = residents
        check(
            m["name"] == pet["name"]
            and m["position"] == [pos["x"], pos["y"]]
            and m["visible"] == (stage != "blocked"),
            f"{stage} pet position and sight",
        )
        check(
            (m["leash"]["leading"] == leading and m["leash"]["native_rope"])
            if m["visible"]
            else "leash" not in m,
            f"{stage} visible lead",
        )


def continue_led_stairs(play, initial, folder):
    """Compare both directions with BN, including waits, a loose lead and walls."""

    def check_walk(start, steps):
        previous = start
        keys = ""
        for stage, action in steps:
            keys += action
            slot = "walk-" + stage
            actual = play(slot, ["--load", previous], action)
            expected = initial[stage]
            check(
                actual["elapsed_moves"] == 100 * len(keys)
                and actual["bn_import"]["current_position"]
                == expected["bn_import"]["current_position"]
                and [(m["name"], m["position"], m["leash"]) for m in stair_dogs(actual)]
                == [
                    (m["name"], m["position"], m["leash"]) for m in stair_dogs(expected)
                ],
                f"{stage} landing, dog and lead",
            )
            previous = slot
        if len(steps) > 1:
            check(
                play("nonstop", ["--load", start], keys) == actual
                and (folder / slot).read_bytes() == (folder / "nonstop").read_bytes(),
                f"{start} uninterrupted and resumed stair walks",
            )

    check_walk(
        "start",
        (
            ("up", "]"),
            ("waited", "...."),
            ("one", "h"),
            ("paused", "...."),
            ("two", "h"),
            ("beside", "h"),
        ),
    )
    check_walk("summit", (("down", "["), ("reverse_one", "h"), ("reverse_two", "h")))
    check_walk("loose", (("below", "]hh...."),))
    check_walk("blocked", (("behind", "[hh...."),))


def continue_stairs(play, initial, folder):
    """Climb, signal dogs on the other floor, walk away, then reload and descend."""
    tools = {"dog_whistle": 1}
    original = check_supplies(initial["stairs"], tools, carried=True)
    ((_, serial),) = original
    signal = f";{serial}a"

    def landing(stage, report, cost):
        expected = initial[stage]
        check(
            report["bn_import"]["current_position"]
            == expected["bn_import"]["current_position"]
            and report["elapsed_moves"] == cost
            and check_supplies(report, tools, carried=True) == original
            and journey_keeper(report)["quest"]["status"] == "active"
            and sorted(
                (m.get("name", ""), m["hp"], m["attitude"]) for m in stair_dogs(report)
            )
            == sorted(
                (m.get("name", ""), m["hp"], m["attitude"])
                for m in stair_dogs(expected)
            ),
            f"{stage} player, dogs and whistle after the stairs",
        )

    excursion = signal + "." * 4 + "l" * 5
    upstairs = play("climbed", ["--load", "stairs"], "]")
    landing("up", upstairs, 100)
    away = play("away", ["--load", "climbed"], excursion)
    landing("far", away, 1000)
    quiet = play("heard", ["--load", "away"], "h" * 5 + "[")
    landing("down", quiet, 1600)
    check(
        all(m.get("docile", False) for m in stair_dogs(quiet)),
        "dogs did not hear the whistle upstairs",
    )
    back = "h" * 5 + signal + "["
    returned = play("returned", ["--load", "away"], back)
    landing("down", returned, 1600)
    check(
        not any(m.get("docile", False) for m in stair_dogs(returned))
        and play("nonstop", ["--load", "stairs"], "]" + excursion + back) == returned
        and (folder / "returned").read_bytes() == (folder / "nonstop").read_bytes(),
        "second whistle and complete stair replay",
    )
    landing("sealed_up", play("walled", ["--load", "sealed"], "]"), 100)
    moved = play("moved", ["--load", "occupied"], "]")
    landing("displaced", moved, 100)
    (pet,) = stair_dogs(moved)
    (expected,) = stair_dogs(initial["displaced"])
    check(
        pet["position"] == expected["position"]
        and pet["name"] == "Cedar"
        and play("again", ["--load", "moved"], "") == moved,
        "dog moved to the only free square",
    )


def continue_city(case, play, initial):
    """Accept an offer in a saved city and report from a separate native checkpoint."""
    if case == "dog_whistle":
        whistle_twice(play, initial)
        return
    if case in ("dog_loss", "dog_alone"):
        return
    mother = case == "mother"
    accepted = play("city-start", ["--load", "offer"], '"a.')
    quest = journey_keeper(accepted)["quest"]
    check(
        quest["status"] == "active"
        and quest["id"] == journey_keeper(initial["assigned"])["quest"]["id"]
        and quest["native_uid"]
        == journey_keeper(initial["assigned"])["quest"]["native_uid"]
        and accepted["elapsed_moves"] == 100,
        f"{case} city acceptance",
    )
    items = {"dog_whistle": int(not mother)}
    check_supplies(accepted, items, carried=False)
    check(
        play("city-resumed", ["--load", "city-start"], "") == accepted,
        f"{case} acceptance reload",
    )
    if case == "dog_return":
        escort_home(play, initial)
    check_city_report(case, play, initial)


def whistle_twice(play, initial):
    """Use the same physical whistle twice across a reload."""
    items = {"dog_whistle": 1}
    original = check_supplies(initial["three"], items, carried=True)
    ((_, serial),) = original
    start = "three"
    for stage in ("docile", "alert"):
        slot = f"blow-{stage}"
        result = play(slot, ["--load", start], f";{serial}a")
        (dog,) = [m for m in result["monsters"] if m["id"] == "mon_dog"]
        (expected,) = [m for m in initial[stage]["monsters"] if m["id"] == "mon_dog"]
        check(
            dog.get("docile", False) == expected.get("docile", False)
            and dog["hp"] == expected["hp"]
            and dog["attitude"] == "friend"
            and check_supplies(result, items, carried=True) == original
            and journey_keeper(result)["quest"]["status"] == "active",
            f"whistle {stage} after reload",
        )
        start = slot
    check(play("blow-again", ["--load", start], "") == result, "whistle reload")


def escort_home(play, initial):
    """Walk to the new dog and resume midway through the same trip home."""
    # BN exposes this floor through the open submap above it. Approach
    # along the original road, then wait for the dog across the building.
    outward = "l" * 384 + "." * 8
    half = "h" * 192
    finish = half + '"u.'
    midway = play("halfway", ["--load", "city-start"], outward + half)
    (follower,) = [m for m in midway["monsters"] if m["id"] == "mon_dog"]
    check(
        follower["hp"] == 30
        and follower["attitude"] == "friend"
        and midway["bn_import"]["current_position"]
        == initial["west_192"]["bn_import"]["current_position"]
        and journey_keeper(midway)["quest"]["status"] == "active",
        "dog escort halfway home",
    )
    resumed = play("from-halfway", ["--load", "halfway"], finish)
    direct = play("nonstop", ["--load", "offer"], '"a.' + outward + half + finish)
    (dog,) = [m for m in resumed["monsters"] if m["id"] == "mon_dog"]
    check(
        resumed == direct
        and resumed["bn_import"]["current_position"] == [2400, 2400, 0]
        and journey_keeper(resumed)["quest"]["status"] == "completed"
        and resumed["community_report"]["completed"] == "MISSION_RESCUE_DOG"
        and resumed["reputation"] == initial["reported"]["reputation"]
        and dog["hp"] == 30
        and dog["attitude"] == "friend",
        "dog escort after save and reload",
    )
    check_supplies(resumed, {"dog_whistle": 1}, carried=False)


def check_city_report(case, play, initial):
    mother = case == "mother"
    quest = journey_keeper(initial["assigned"])["quest"]
    items = {"dog_whistle": int(not mother)}
    ready = "slain" if mother else "home" if case == "dog_return" else "decoy"
    end = play("city-done", ["--load", ready], '"u.')
    actor = journey_keeper(end)
    native = initial["reported"]
    check(
        actor["quest"]["status"] == "completed"
        and actor["quest"]["id"] == end["community_report"]["completed"] == quest["id"]
        and end["elapsed_moves"] == 100
        and actor["credit"] == 0
        and end["reputation"] == native["reputation"]
        and end["mission_variables"] == native["mission_variables"],
        f"{case} original city report",
    )
    who = str(actor["id"])
    base = end["mission_opinions"][who]
    volunteer = end["volunteer_opinions"][who]
    expected = journey_keeper(native)["native_contact"]
    check(
        volunteer["waived_credit"] == (120000 if mother else 100000)
        and volunteer["trust"] in ((8,) if mother else (7, 8))
        and all(
            base.get(key, 0) + volunteer.get(key, 0) == expected[key]
            for key in ("value", "anger", "fear")
        ),
        f"{case} voluntary report opinion",
    )
    check_supplies(end, items, carried=False)
    check(
        play("city-restored", ["--load", "city-done"], "") == end,
        f"{case} city report reload",
    )


def spellbook(actor):
    return {s["id"]: s["xp"] for s in actor["magic"]["spellbook"]}


def spell_progress(report):
    magic = report["powers"]["magic"]
    # BN serializes the class grants as ordinary zero-level spells. An
    # unavailable effect can still be retained by CRT as an inactive grant.
    progress = {name: value["xp"] for name, value in magic["progress"].items()}
    inactive = magic.get("inactive_class_spells", {})
    check(
        magic["known"] == dict.fromkeys(progress, 0)
        and inactive.keys() <= {"crystallize_mana", "create_rune_magus"}
        and not (inactive.keys() & progress.keys())
        and all(rank == 0 for rank in inactive.values()),
        "spell levels or duplicate class grants",
    )
    return progress | dict.fromkeys(inactive, 0)


def spell_import(stage, report, player, npc):
    """Check both sides of the SQLite teacher and .sav student link."""
    (actor,) = report["npcs"]
    (job,) = player["active_missions"]
    check(
        actor["template"] == f"bn_resident_{npc['id']}"
        and actor["name"] == npc["name"] == "CRT Instructor"
        and actor["credit"] == npc["op_of_u"]["owed"]
        and actor["quest"]["native_uid"] == job == npc["chatbin"]["mission_selected"]
        and actor["quest"]["status"] == "active"
        and spellbook(npc)["magic_missile"] == 13723,
        f"{stage} instructor, credit or assignment",
    )
    supplies = {"vacutainer": 1, "usb_drive": 1}
    for kind in supplies:
        check(sum(i["typeid"] == kind for i in player["inv"]) == 1, f"BN {kind}")
    check_supplies(report, supplies, carried=True)
    magic = report["powers"]["magic"]
    check(
        spell_progress(report) == spellbook(player)
        and magic["mana"] == player["magic"]["mana"]
        and ("MAGUS" in magic.get("classes", [])) == ("MAGUS" in player["mutations"]),
        f"{stage} student spellbook or class",
    )
    raw = report["bn_import"].get("lesson")
    if stage == "spell_before" or stage.endswith("_done"):
        check(
            player["activity"]["type"] == "ACT_NULL"
            and not player["backlog"]
            and raw is None
            and not report.get("mission_lessons"),
            f"{stage} unexpected lesson",
        )
        return
    paused = stage.endswith("_paused")
    activity = player["backlog"][0] if paused else player["activity"]
    (expert,) = activity["values"]
    lesson = report["mission_lessons"][str(actor["id"])]
    left = activity["moves_left"]
    check(
        activity["type"] == "ACT_TRAIN"
        and raw["teacher"] == activity["index"] == npc["id"]
        and raw["subject"] == activity["name"] == lesson["spell"] == "magic_missile"
        and raw["total"] == activity["moves_total"] == lesson["required"]
        and raw["remaining"] == left == lesson["required"] - lesson["worked"]
        and report["community"]["remaining_moves"] == left
        and raw["paused"] == lesson.get("paused", False) == paused
        and raw["expert"] == expert == (5 if stage.startswith("known_") else 1)
        and lesson["teacher"] == 5
        and lesson["student"] == (0 if stage.startswith("known_") else None),
        f"{stage} spell, teacher, multiplier or remaining time",
    )


def continue_spells(play, initial):
    """Resume a paused class and run the final turn without the BN files."""
    for prefix in ("new_", "known_"):
        for phase in ("paused", "last"):
            stage = prefix + phase
            before = initial[stage]
            after = play("study", ["--load", stage], ".")
            (teacher,) = before["npcs"]
            (current,) = after["npcs"]
            key = str(teacher["id"])
            lesson = after["mission_lessons"][key]
            elapsed = min(30_000, before["community"]["remaining_moves"])
            supplies = {"vacutainer": 1, "usb_drive": 1}
            check(
                after["elapsed_moves"] == elapsed
                and lesson["worked"]
                == before["mission_lessons"][key]["worked"] + elapsed
                and not lesson.get("paused", False)
                and current["credit"] == teacher["credit"]
                and current["quest"] == teacher["quest"]
                and check_supplies(before, supplies, True)
                == check_supplies(after, supplies, True),
                f"{stage} free study or supplies",
            )
            if phase == "paused":
                check(
                    spell_progress(after) == spell_progress(before),
                    f"{stage} premature XP",
                )
                continue
            expected = spell_progress(initial[prefix + "done"])
            actual = spell_progress(after)
            if prefix == "known_":
                # The two engines roll the fractional 0.05 XP independently.
                check(expected.pop("magic_missile") in (5, 6), "BN practice XP")
                check(actual.pop("magic_missile") in (5, 6), "CRT practice XP")
            check(
                actual == expected
                and "MAGUS" in after["powers"]["magic"]["classes"]
                and lesson["finished_at"] is not None,
                f"{stage} completion",
            )
            check(play("reopened", ["--load", "study"], "") == after, f"{stage} reload")


def vehicle(stage, report, player, people, cells):
    (bike,) = [car for cell in cells for car in cell.get("vehicles", [])]
    (live,) = report["vehicles"]
    board = report["bn_import"]["world"]["boarding"]
    seats = {
        part["passenger_id"]: i
        for i, part in enumerate(bike["parts"])
        if part.get("flags", 0) & 1
    }
    check(
        player["in_vehicle"] and player["controlling_vehicle"] and board["controlling"],
        "driver authority",
    )
    check(
        report["boarded_vehicle"] == live["id"] == board["vehicle"]
        and board["avatar"] == player["id"]
        and board["seat"] == seats.pop(player["id"]),
        "driver seat",
    )
    tandem = stage.startswith("tandem")
    check(
        live["prototype"]
        == bike["type"]
        == ("tandem" if tandem else "bicycle_electric"),
        "vehicle type",
    )
    check(live["engine_on"] == bike["engine_on"] and live["engine_on"], "engine")
    check(
        len(people) == len(seats) == int(tandem)
        and board["passengers"] == {str(n["id"]): seats[n["id"]] for n in people},
        "seat links",
    )
    check(report["passengers"] == [n["id"] for n in report["npcs"]], "live passengers")
    if tandem:
        (ally,) = people
        (follower,) = report["npcs"]
        check(
            ally["in_vehicle"]
            and not ally["controlling_vehicle"]
            and follower["name"] == ally["name"]
            and follower["template"] == f"bn_resident_{ally['id']}",
            "rear passenger",
        )
    # BN's vehicles::cmps_per_tile is 178.816. These samples stay below the CRT limit.
    speed = round(bike["velocity"] / 178.816)
    check(
        speed == live["speed"] == board["speed"] == (3 if "moving" in stage else 0),
        "starting velocity",
    )


def compare_chain(play, expected, initial, carried):
    """Follow one CRT mission chain and compare it to three independent BN saves."""
    previous = "before"
    credit = initial["npcs"][0]["credit"]
    first, _ = expected["before"]
    uid = first["MISSION_GET_SOFTWARE"]["uid"]
    issued = None
    for stage, keys in (("offered", '"c.'), ("active", '"na.'), ("completed", '"nc.')):
        report = play(f"chain-{stage}", ["--load", previous], keys)
        previous = f"chain-{stage}"
        (actor,) = report["npcs"]
        (follow,) = actor["other_quests"]
        missions, supplies = expected[stage]
        mission = missions["MISSION_GET_ZOMBIE_BLOOD_ANAL"]
        check(
            follow["native_uid"] == mission["uid"]
            and follow["id"] == mission["type_id"]
            and follow["followup_of"] == uid
            and follow["status"] == STATUS[mission["status"]],
            f"{stage} follow-up",
        )
        earned = sum(m["value"] for m in missions.values() if m["status"] == "success")
        check(actor["credit"] == credit + earned, f"{stage} reward")
        physical = check_supplies(report, supplies, carried)
        if stage == "active":
            issued = physical
        elif stage == "completed":
            check(
                issued == physical and not report.get("native_mission_files"),
                "hand-in must consume only the software, once",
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


def worn_mask(report):
    (mask,) = (
        item
        for item in report["item_instances"]
        if item["id"] == "mask_gas" and item["equipped"]
    )
    return mask


def filter_state(report):
    mask = worn_mask(report)
    return mask["tool_charges"], mask["gas_mask"], report["environmental_protection"]


def native_filter(stage, report, player):
    """Derive the charge and the two protections from the BN outfit and mutations."""
    worn = {item["typeid"]: item for item in player["worn"]}
    mask = worn["mask_gas"]
    variables = mask.get("item_vars", {})
    active = mask.get("active", False)
    absorbed = int(variables.get("gas_absorbed", 0))
    mouth = int(variables.get("overwrite_env_resist", 1))
    eyes = mouth
    if "hood_fsurvivor" in worn:
        eyes += 10
    if "SEESLEEP" in player["mutations"]:
        eyes += 8
    check(
        filter_state(report)
        == (
            mask["charges"],
            {"active": active, "absorbed": absorbed},
            {"mouth": mouth, "eyes": eyes},
        ),
        f"{stage} filter or protection",
    )


def continue_filter(play, initial):
    """Prepare the hooded mask, then split both clouds just before a charge is spent."""
    instance = worn_mask(initial["hood"])["instance"]
    ready = play("equipped", ["--load", "hood"], f";{instance}a")
    check(
        ready["elapsed_moves"] == 0
        and filter_state(ready) == filter_state(initial["ready"]),
        "native filter preparation",
    )
    for source, target, seconds in (("ready", "gas", 6), ("gas", "haze", 1)):
        before = play("partial", ["--load", source], "." * seconds)
        check(
            worn_mask(before)["gas_mask"]["absorbed"] == 90,
            f"{source} partial charge",
        )
        split = play("split", ["--load", "partial"], "." * (12 - seconds))
        direct = play("direct", ["--load", source], "." * 12)
        check(
            split == direct
            and split["elapsed_moves"] == 1200
            and filter_state(split) == filter_state(initial[target]),
            f"{target} native gas absorption across a reload",
        )


def worn_filters(report):
    return [
        it for it in report["item_instances"] if it["equipped"] and "gas_mask" in it
    ]


def cowl_state(report):
    # Preserve both gas masks in native wear order, even if they share a type.
    return [
        (it["id"], it["tool_charges"], it["gas_mask"]) for it in worn_filters(report)
    ], report["environmental_protection"]


def native_cowl(stage, report, player):
    """An empty cowl keeps its base resistance once the override expires."""
    filters = []
    mouth = eyes = 0
    for item in player["worn"]:
        kind = item["typeid"]
        if kind not in ("helmet_scavenger", "mask_filter", "mask_gas"):
            continue
        variables = item.get("item_vars", {})
        active = item.get("active", False)
        absorbed = int(variables.get("gas_absorbed", 0))
        filters.append(
            (kind, item.get("charges", 0), dict(active=active, absorbed=absorbed))
        )
        resistance = int(variables.get("overwrite_env_resist", 0)) or 1
        mouth += resistance
        if kind != "mask_filter":
            eyes += resistance
    check(
        cowl_state(report) == (filters, dict(mouth=mouth, eyes=eyes)),
        f"{stage} cowl protection or individual filter state",
    )


def continue_cowl(play, initial):
    """Spend the activation charge, then cross each filter's threshold after a reload."""
    for source, target in (("last", "primed"), ("layered", "ready")):
        (cowl,) = (
            it for it in worn_filters(initial[source]) if it["id"] == "helmet_scavenger"
        )
        ready = play("activated", ["--load", source], f";{cowl['instance']}a")
        check(
            ready["elapsed_moves"] == 0
            and cowl_state(ready) == cowl_state(initial[target]),
            f"{source} activation charge",
        )
    expired = play("expired", ["--load", "primed"], ".")
    check(
        expired["elapsed_moves"] == 100
        and cowl_state(expired) == cowl_state(initial["empty"]),
        "cowl expiry in clean air",
    )
    partial = play("partial", ["--load", "ready"], "." * 6)
    check(
        [it["gas_mask"]["absorbed"] for it in worn_filters(partial)] == [90] * 4,
        "each worn filter must absorb the full haze",
    )
    split = play("split", ["--load", "partial"], ".")
    direct = play("direct", ["--load", "ready"], "." * 7)
    check(
        split == direct
        and split["elapsed_moves"] == 700
        and cowl_state(split) == cowl_state(initial["spent"]),
        "layered filter charges across a reload",
    )


def native_cables(stage, report, cells):
    """Derive both ends of each cable from BN mounts, then sum each connected set."""
    fleet = {}
    for cell in cells:
        x, y, z = cell["coordinates"]
        for car in cell.get("vehicles", []):
            if car["name"].startswith("Cable "):
                origin = (x * 12 + car["posx"], y * 12 + car["posy"], z)
                fleet[origin] = car
    check(len(fleet) == len(report["vehicles"]) == 4, f"{stage} fleet")
    ox, oy, z = report["bn_import"]["world"]["origin"]
    by_id = {v["id"]: v for v in report["vehicles"]}
    origins = {
        n: (ox + v["origin"]["x"], oy + v["origin"]["y"], z) for n, v in by_id.items()
    }
    ends = set()
    local = {}
    for origin, car in fleet.items():
        (battery,) = (p["base"] for p in car["parts"] if p["id"] == "storage_battery")
        local[origin] = 1000 * sum(
            i["charges"]
            for i in battery.get("contents", {}).get("items", [])
            if i["typeid"] == "battery"
        )
        for part in car["parts"]:
            if not part["id"].startswith("jumper_cable"):
                continue
            remote = tuple(part["target_second_" + a] for a in "xyz")
            target = tuple(
                part["target_first_" + a] - remote[i] for i, a in enumerate("xy")
            )
            mount = (part["mount_dx"], part["mount_dy"])
            ends.add((origin, mount, remote, target, part["id"]))
    actual = set()
    for link in report["vehicle_cables"]:
        for a, b in [("a", "b"), ("b", "a")]:
            actual.add(
                (
                    origins[link[a]],
                    tuple(link["mount_" + a]),
                    origins[link[b]],
                    tuple(link["mount_" + b]),
                    link["cable"],
                )
            )
    check(
        actual == ends and len(ends) == 2 * len(report["vehicle_cables"]),
        f"{stage} mounts",
    )
    for n, car in by_id.items():
        start = origins[n]
        region = {start}
        todo = [start]
        while todo:
            at = todo.pop()
            for here, _, other, _, _ in ends:
                if here == at and other not in region:
                    region.add(other)
                    todo.append(other)
        check(
            car["identity"]["name"] == fleet[start]["name"]
            and car["battery_j"] == local[start]
            and car["network_charge_j"] == sum(local[p] for p in region),
            f"{stage} battery {n}",
        )


def water_state(report):
    (vehicle,) = report["vehicles"]
    (tank,) = (p for p in vehicle["parts"] if p["part"] == "tank_small")
    check(tank["fuel"] == "water", "unexpected tank fuel")
    bottles = [
        i["contents"] for i in report["item_instances"] if i["id"] == "jug_plastic"
    ]
    check(len(bottles) == 2, "lost a jug")
    return (tank["charges"], tank["liquid"]["poison"]), sorted(
        (i["charges"], i["poison"]) for i in bottles if i and i["id"] == "water"
    )


def native_tank(stage, report, player, cells):
    """Inspect the physical water charges in both SQLite and the character file."""
    (water,) = (
        i
        for cell in cells
        for v in cell.get("vehicles", [])
        if v["name"] == "Tank Water"
        for part in v["parts"]
        if part["id"] == "tank_small"
        for i in part["base"]["contents"]["items"]
    )
    jugs = [i for i in player["inv"] if i["typeid"] == "jug_plastic"]
    amounts = sorted(
        (i["charges"], i["poison"])
        for j in jugs
        for i in j.get("contents", {}).get("items", [])
        if i["typeid"] == "water"
    )
    check(
        len(jugs) == 2
        and water["typeid"] == "water"
        and water_state(report) == ((water["charges"], water["poison"]), amounts),
        f"{stage} contaminated water",
    )


def continue_tank(play, initial):
    filled = play("filled", ["--load", "start"], "$-2*8.")
    check(water_state(filled) == water_state(initial["mixed"]), "native tank top-up")
    drained = play("drained", ["--load", "filled"], "$-2*3.")
    check(
        water_state(drained) == water_state(initial["siphon_2"]),
        "native siphon volume and poison",
    )
    check(play("again", ["--load", "drained"], "") == drained, "tank reload")


def native_tile_vars(stage, report, cells, slot):
    """Match every text on every square, and expect no text anywhere else."""
    imported = json.loads(slot.read_bytes())["game"]["compatibility"]["imported"]
    area = imported["nearby"]
    ox, oy, _ = area["origin"]
    counts = {}
    for layer in ("furniture", "terrain"):
        native = {}
        for cell in cells:
            x, y, _ = cell["coordinates"]
            rows = cell[f"{layer}_vars"]
            for (dx, dy), texts in zip(rows[::2], rows[1::2]):
                native[x * 12 + dx, y * 12 + dy] = texts
        kept = area["extras"][f"{layer}_vars"]
        check(
            {(ox + p["x"], oy + p["y"]): texts for p, texts in kept} == native,
            f"{stage} {layer} variables",
        )
        counts[layer] = len(native)
    furniture, terrain = (7, 5) if stage == "tile_vars" else (5, 4)
    check(
        counts == {"furniture": furniture, "terrain": terrain}
        and report["bn_import"]["world"]["tile_vars"] == counts,
        f"{stage} number of squares with variables",
    )


def continue_tile_vars(play, initial, folder):
    """The texts stay as BN wrote them while the game goes on."""

    def extras(slot):
        game = json.loads((folder / slot).read_bytes())["game"]
        return game["compatibility"]["imported"]["nearby"]["extras"]

    for stage in initial:
        waited = play("waited", ["--load", stage], "..")
        check(
            waited["elapsed_moves"] > 0
            and extras("waited") == extras(stage)
            and play("again", ["--load", "waited"], "") == waited,
            f"{stage} variables after waiting and a reload",
        )


def compare(case, args, folder, say):
    def play(slot, start, keys):
        command = [args.crt, "--data-dir", ROOT / "data/json", *start]
        report = run([*command, "--replay", keys, "--save", slot], folder)
        return count_bodies(json.loads(report))

    initial = {}
    expected = {}
    with TemporaryDirectory(dir=folder) as tmp:
        root = Path(tmp)
        say(f"Generating BN {case} saves")
        raw = generate(args.bn_tests, root, case)
        for stage in STAGES[case]:
            # A stage can have the name of its case, which is a folder in root.
            source, copied = raw / stage, root / "copies" / stage
            before = hashes(source)
            people, cells = copy_world(source, copied, case)
            (avatar,) = copied.glob("*.sav")
            if case == "spell_rules" and stage in SPELLS:
                teach(avatar, SPELLS[stage][0])
            source_save = unpack(avatar.read_bytes())
            player = source_save["player"]
            closed = hashes(copied)
            # The full-health mission cat evades the first roll and is caught on retry.
            # Seed 2 recovers the same damaged chassis as BN's EMP capture.
            # Seed 42 loses both coin flips that seed 317 wins.
            # Seed 317 starts in a storm, and rain washes open fields away.
            seeds = {"cat_carrier": "21", "robot_pulses": "2", "field_kinds": "42"}
            seed = seeds.get(case, "317")
            seed = {"fuel_alive": "42", "fizzle_alive": "42"}.get(stage, seed)
            start = ["--import-bn-world", avatar, "--seed", seed]
            keys = ""
            if case == "claims":
                keys = '"c' if stage == "complete" else '"!'
            if case in MAGIC:
                start.append("--magical-nights")
            if case == "spells":
                if player["activity"]["type"] == "ACT_TRAIN" or player["backlog"]:
                    keys = '"z'
            if case in ("pet_training", "pet_horse"):
                keys = "_6+"
            if case == "pet_play":
                keys = "_6y"
            if case in ROBOT_CASES:
                # Select the robot's square so the report holds BN's previews.
                # Only the grocery bot moves between the stages.
                key = bn_neighbor_key(source_save) if case == "pay_bot" else "6"
                keys = "_" + (key or "")
            report = play(stage, start, keys)
            check(
                before == hashes(source) and closed == hashes(copied),
                f"{stage} input modified",
            )
            check(
                report["bn_import"]["current_position"] == player["abs_pos"]
                and report["elapsed_moves"] == 0,
                f"{stage} start",
            )
            if case == "spells":
                (resident,) = people
                spell_import(stage, report, player, resident)
            elif case in ("horde", "horde_linked"):
                native_horde(stage, report, source_save, copied, folder / stage, play)
            elif case == "tracker":
                master = unpack((copied / "master.gsav").read_bytes())
                native_tracker(stage, report, player, people, master)
            elif case == "claims":
                (resident,) = people
                master = unpack((copied / "master.gsav").read_bytes())
                native_claim(stage, report, source_save, resident, master)
            elif case in ("pet_activity", "pet_tail"):
                native_pet_activity(stage, report, source_save, cells)
            elif case == "pet_multi":
                native_pet_multi(stage, report, source_save)
            elif case == "mount_stairs":
                native_mount_stairs(stage, report, source_save)
            elif case == "mount_push":
                native_mount_push(stage, report, source_save)
            elif case == "mount_melee":
                native_mount_melee(stage, report, source_save)
            elif case == "husbandry":
                native_husbandry(stage, report, source_save)
            elif case == "mechs":
                native_mechs(stage, report, source_save)
            elif case == "robot_card":
                expected[stage] = native_robot_card(stage, report, source_save)
            elif case == "pay_bot":
                expected[stage] = native_pay_bot(stage, report, source_save, cells)
            elif case == "robot_off":
                expected[stage] = native_robot_off(stage, report, source_save, cells)
            elif case == "robot_off_full":
                expected[stage] = native_robot_off_full(
                    stage, report, source_save, cells
                )
            elif case in ("robot_deploy", "robot_reload"):
                expected[stage] = native_robot_loadout(stage, report, source_save, cells)
            elif case == "turret_fire":
                native_turret(stage, report, source_save)
            elif case == "robot_pulses":
                native_pulses(stage, report, source_save, cells)
            elif case in BURSTS or case == "burning":
                native_burst(stage, report, source_save, cells, folder / stage)
            elif case == "bile_release":
                native_bile(stage, report, source_save, cells, folder / stage)
            elif case == "field_kinds":
                native_field_kinds(stage, report, source_save, cells, folder / stage)
            elif case == "spell_rules":
                expected[stage] = native_spell_rules(
                    stage, report, source_save, cells, folder / stage
                )
            elif case == "death_fields":
                native_death_fields(stage, report, source_save, cells, folder / stage)
            elif case == "corpses":
                native_corpses(stage, report, source_save, cells, folder / stage)
            elif case == "death_spawns":
                native_death_spawns(stage, report, source_save, cells)
            elif case == "live_explosive":
                native_explosive(stage, report, source_save, cells)
            elif case == "robot_salvage":
                native_salvage(stage, report, source_save, cells)
            elif case == "mount_fear":
                native_mount_fear(stage, report, source_save)
            elif case == "pet_horse":
                native_pet_horse(stage, report, source_save)
            elif case == "pet_training":
                native_pet_training(stage, report, source_save)
            elif case == "pet_play":
                native_play(stage, report, source_save)
            elif case == "pet_food":
                native_food(stage, report, source_save)
            elif case == "pet_armor":
                native_armor(stage, report, source_save, cells)
            elif case in ("pet_bag", "pet_stash"):
                native_bag(stage, report, source_save, cells)
            elif case == "pet_push":
                native_push(stage, report, source_save)
            elif case == "pet_orders":
                native_orders(stage, report, source_save)
            elif case == "led_stairs":
                native_led_stairs(stage, report, source_save, folder / stage)
            elif case == "dog_leash":
                native_leash(stage, report, source_save, cells, folder / stage)
            elif case in CITY_JOBS:
                native_city(
                    case, stage, report, source_save, people, copied, folder / stage
                )
            elif case == "cat_carrier":
                if stage == "nearby":
                    native_animals(
                        "cats",
                        stage,
                        report,
                        source_save,
                        people,
                        copied,
                        folder / stage,
                    )
                    expected[stage] = carrier_reference(raw, report)
            elif case in JOURNEYS:
                expected[stage] = native_journey(
                    case, stage, report, source_save, people, copied, folder / stage
                )
            elif case in ANIMAL_JOBS:
                expected[stage] = native_animals(
                    case, stage, report, source_save, people, copied, folder / stage
                )
            elif case == "fungus":
                native_fungus(stage, report, player)
            elif case == "filter":
                native_filter(stage, report, player)
            elif case == "cowl":
                native_cowl(stage, report, player)
            elif case == "cables":
                native_cables(stage, report, cells)
            elif case == "tanks":
                native_tank(stage, report, player, cells)
            elif case == "tile_vars":
                native_tile_vars(stage, report, cells, folder / stage)
            elif case == "doctor" or people:
                (resident,) = people
                (actor,) = report["npcs"]
                equipment(folder / stage, actor, resident)
            if case == "doctor":
                master = unpack((copied / "master.gsav").read_bytes())
                expected[stage] = doctor(stage, report, player, resident, master)
            elif case == "vehicles":
                vehicle(stage, report, player, people, cells)
            initial[stage] = report
            say(f"Verified {stage} against BN")

    # All source files have now been removed, including the original WAL copies.
    # A stage can be called "resumed" and a subsequent command may
    # write "reopened". Keep round trips outside both sets of names.
    with TemporaryDirectory(dir=folder) as restored:
        for stage, report in initial.items():
            target = Path(restored) / stage
            replay = play(target, ["--load", stage], "")
            check(
                replay == report
                and (folder / stage).read_bytes() == target.read_bytes(),
                f"{stage} resume changed the checkpoint",
            )
    if case == "vehicles":
        for stage, report in initial.items():
            moved = play("driven", ["--load", stage], "5" if "moving" in stage else "w")
            x, y, z = report["bn_import"]["current_position"]
            check(
                moved["bn_import"]["current_position"] == [x + 1, y, z]
                and moved["vehicles"][0]["speed"] == 1
                and moved["passengers"] == report["passengers"],
                f"{stage} first drive",
            )
            if stage.startswith("tandem"):
                px, py = moved["player"]
                check(
                    moved["npcs"][0]["position"] == {"x": px - 1, "y": py},
                    "rear saddle moved",
                )
    if case == "pet_tail":
        continue_pet_tail(play, initial)
    if case == "pet_activity":
        continue_pet_activity(play, initial, folder)
    if case == "pet_multi":
        continue_pet_multi(play, initial, folder)
    if case == "mount_stairs":
        continue_mount_stairs(play, initial, folder)
    if case == "mount_push":
        continue_mount_push(play, initial, folder)
    if case == "mount_melee":
        continue_mount_melee(play, initial, folder)
    if case == "husbandry":
        continue_husbandry(play, initial, folder)
    if case == "mechs":
        continue_mechs(play, initial, folder)
    if case == "robot_card":
        continue_robot_card(play, initial, expected)
    if case == "pay_bot":
        continue_pay_bot(play, initial, expected, folder, say)
    if case == "robot_off":
        continue_robot_off(play, initial, expected)
    if case == "robot_off_full":
        continue_robot_off_full(play, initial, expected, say)
    if case in ("robot_deploy", "robot_reload"):
        continue_robot_items(case, play, initial, expected, say)
    if case == "turret_fire":
        continue_turret(play, initial, say)
    if case == "robot_pulses":
        continue_pulses(play, initial, folder, say)
    if case in BURSTS:
        stages = [name for name in STAGES[case] if not name.endswith("_alive")]
        continue_bursts(stages, play, initial, folder, say)
    if case == "burning":
        continue_bursts(["ember"], play, initial, folder, say)
        continue_burning(play, initial, folder, say)
    if case == "bile_release":
        continue_bile(play, initial, folder, say)
    if case == "field_kinds":
        continue_field_kinds(play, initial, folder, say)
    if case == "spell_rules":
        continue_casts(play, initial, expected, folder, say)
        continue_spell_rules(play, initial, say)
    if case == "death_fields":
        continue_death_fields(play, initial, folder, say)
    if case == "corpses":
        continue_corpses(play, initial)
    if case == "death_spawns":
        continue_death_spawns(play, initial, say)
    if case == "live_explosive":
        continue_explosives(play, initial, say)
    if case == "robot_salvage":
        continue_salvage(play, initial, say)
    if case == "mount_fear":
        continue_mount_fear(play, initial, folder)
    if case == "pet_horse":
        continue_pet_horse(play, initial, folder)
    if case == "pet_training":
        continue_pet_training(play, initial, folder)
    if case == "pet_play":
        continue_play(play, initial, folder)
    if case == "pet_food":
        continue_food(play, initial, folder)
    elif case == "pet_armor":
        continue_armor(play, initial, folder)
    elif case == "pet_stash":
        continue_stash(play, initial, folder)
    elif case == "pet_bag":
        continue_bag(play, initial, folder)
    elif case == "pet_push":
        continue_push(play, initial, folder)
    elif case == "pet_orders":
        continue_orders(play, initial, folder)
    elif case == "dog_leash":
        continue_leash(play, initial, folder)
    elif case == "led_stairs":
        continue_led_stairs(play, initial, folder)
    elif case == "dog_stairs":
        continue_stairs(play, initial, folder)
    elif case in CITY_JOBS and case not in EVOLUTION:
        continue_city(case, play, initial)
        if case == "dog_return":
            check(
                (folder / "nonstop").read_bytes()
                == (folder / "from-halfway").read_bytes(),
                "resumed escort save differs from uninterrupted walk",
            )
    if case == "cat_carrier":
        continue_carrier(play, initial, expected["nearby"], folder)
    if case in JOURNEYS:
        continue_journey(case, play, initial, expected)
    if case in ANIMAL_JOBS:
        continue_animals(case, play, initial, expected)
    if case in ("horde", "horde_linked"):
        continue_horde(case, play, folder)
    if case == "tracker":
        continue_tracker(play, initial)
    if case == "claims":
        continue_claims(play, initial)
    if case == "spells":
        continue_spells(play, initial)
    if case == "fungus":
        continue_fungus(play, initial)
    if case == "filter":
        continue_filter(play, initial)
    if case == "cowl":
        continue_cowl(play, initial)
    if case == "tanks":
        continue_tank(play, initial)
    if case == "tile_vars":
        continue_tile_vars(play, initial, folder)
    if case == "doctor":
        # Before native_provision the reward was placed on the ground.
        version = json.loads((folder / "before").read_bytes())["game"]["version"]
        carried = tuple(map(int, version.split(".")[:2])) >= (0, 138)
        compare_chain(play, expected, initial["before"], carried)
    say(f"Verified {case} resumes after deleting all BN inputs")


def default_jobs():
    """Use up to 16 CPUs, with about 3 GB of available memory per BN generator."""
    jobs = min(os.cpu_count() or 1, 16)
    try:
        with open("/proc/meminfo", encoding="ascii") as meminfo:
            for line in meminfo:
                if line.startswith("MemAvailable:"):
                    return max(1, min(jobs, int(line.split()[1]) // (3 * 1024**2)))
    except (OSError, ValueError):
        pass
    return jobs


def positive(text):
    jobs = int(text)
    if jobs < 1:
        raise argparse.ArgumentTypeError("must be at least 1")
    return jobs


def compare_all(cases, args, jobs):
    """Run cases concurrently, each in its own folder, and print them in case order.

    After a failure, cases that have not started are skipped; running cases finish
    and every failure is reported.
    """
    stop = threading.Event()

    def job(case):
        if stop.is_set():
            return None
        lines = []
        try:
            with TemporaryDirectory(prefix="crt-native-") as tmp:
                compare(case, args, Path(tmp).resolve(), lines.append)
        except Exception:
            stop.set()
            return lines, traceback.format_exc()
        return lines, None

    failed = []
    skipped = []
    with ThreadPoolExecutor(max_workers=jobs) as pool:
        futures = [pool.submit(job, case) for case in cases]
        try:
            for case, future in zip(cases, futures):
                outcome = future.result()
                if outcome is None:
                    skipped.append(case)
                    continue
                lines, error = outcome
                for line in lines:
                    print(line, flush=True)
                if error:
                    failed.append(case)
                    print(f"{case} failed:\n{error}", file=sys.stderr, flush=True)
        except BaseException:
            stop.set()
            raise
    if failed:
        message = (
            f"Failed {len(failed)} of {len(cases)} BN scenarios: {', '.join(failed)}"
        )
        if skipped:
            message += (
                f"\nSkipped {len(skipped)} after the failure: {', '.join(skipped)}"
            )
        sys.exit(message)


def check_captures():
    """Every native capture needs a scenario here, or nobody imports its saves."""
    captures = {
        name
        for path in (ROOT / "tests/rusty_twilight").glob("*.cpp")
        for name in re.findall(r"\[crt_native_(\w+)\]", path.read_text("utf-8"))
    }
    check(
        captures == set(STAGES),
        f"captures and scenarios differ: {sorted(captures ^ set(STAGES))}",
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bn-tests", type=Path, required=True)
    parser.add_argument("--crt", type=Path, default=ROOT / "target/release/crt")
    parser.add_argument("--case", action="append", choices=STAGES)
    parser.add_argument("-j", "--jobs", type=positive, default=default_jobs())
    args = parser.parse_args()
    check_captures()
    args.bn_tests = args.bn_tests.resolve(strict=True)
    args.crt = args.crt.resolve(strict=True)
    cases = args.case or list(STAGES)
    jobs = min(args.jobs, len(cases))
    if jobs == 1:
        for case in cases:
            with TemporaryDirectory(prefix="crt-native-") as tmp:
                compare(case, args, Path(tmp).resolve(), say)
    else:
        compare_all(cases, args, jobs)
    stages = sum(len(STAGES[case]) for case in cases)
    print(f"Verified {len(cases)} BN scenarios and {stages} save stages.")


if __name__ == "__main__":
    main()
