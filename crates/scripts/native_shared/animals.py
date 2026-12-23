"""Jobs to find or fight animals."""

import json
import sqlite3
import zlib
from contextlib import closing

from native_shared.common import STATUS, check, unpack
from native_shared.items import check_supplies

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
