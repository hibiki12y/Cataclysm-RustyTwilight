"""The jobs that end with a horde."""

import json
import shutil
import sqlite3
import zlib
from contextlib import closing

from native_shared.common import STATUS, check, unpack
from native_shared.evolution import check_spawn_evolution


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
