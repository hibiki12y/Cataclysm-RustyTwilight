"""Jobs that take several trips."""

import json

from native_shared.animals import (
    ANIMAL_JOBS,
    animal_spawns,
    animal_supplies,
    native_animals,
)
from native_shared.common import STATUS, check, unpack
from native_shared.items import check_supplies

JESSE_TWO = "MISSION_ISHERWOOD_JESSE_2"


def journey_keeper(report):
    (keeper,) = [n for n in report["npcs"] if n["name"] == "CRT Keeper"]
    return keeper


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
