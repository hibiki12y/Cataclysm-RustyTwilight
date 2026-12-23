"""A resident teaches a new spell and one that the survivor knows."""

from native_shared.common import check
from native_shared.items import check_supplies
from native_shared.spells import spellbook

STAGES = ("spell_before",) + tuple(
    f"{lesson}_{phase}"
    for lesson in ("new", "known")
    for phase in ("start", "paused", "resumed", "last", "done")
)
MAGICAL_NIGHTS = True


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


def keys(stage, source):
    player = source["player"]
    learning = player["activity"]["type"] == "ACT_TRAIN" or player["backlog"]
    return '"z' if learning else ""


def verify(stage):
    (resident,) = stage.people
    spell_import(stage.name, stage.report, stage.player, resident)


def resume(run):
    continue_spells(run.play, run.initial)
