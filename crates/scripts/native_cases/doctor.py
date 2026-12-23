"""The doctor of the refugee centre asks for a sample and pays for it."""

import json

from native_shared.common import STATUS, check
from native_shared.items import check_supplies, equipment

STAGES = ("before", "offered", "active", "completed")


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


def verify(stage):
    (resident,) = stage.people
    (actor,) = stage.report["npcs"]
    equipment(stage.slot, actor, resident)
    return doctor(stage.name, stage.report, stage.player, resident, stage.master())


def resume(run):
    # Before native_provision the reward was placed on the ground.
    version = json.loads((run.folder / "before").read_bytes())["game"]["version"]
    carried = tuple(map(int, version.split(".")[:2])) >= (0, 138)
    compare_chain(run.play, run.expected, run.initial["before"], carried)
