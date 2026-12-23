"""The tracker joins the survivor and gets a badge."""

from native_shared.common import STATUS, check

STAGES = ("offer", "accepted", "joined", "reported", "badge")


def native_tracker(stage, report, player, people, master):
    """Join both resident journals to the assignment and the player's follower IDs."""
    index = STAGES.index(stage)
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


def verify(stage):
    native_tracker(stage.name, stage.report, stage.player, stage.people, stage.master())


def resume(run):
    continue_tracker(run.play, run.initial)
