"""A job whose reward depends on the mood of the resident."""

from native_shared.common import STATUS, check

STAGES = ("zero", "even", "certain", "calm", "angry", "complete")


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


def keys(stage, source):
    return '"c' if stage == "complete" else '"!'


def verify(stage):
    (resident,) = stage.people
    native_claim(stage.name, stage.report, stage.source, resident, stage.master())


def resume(run):
    continue_claims(run.play, run.initial)
