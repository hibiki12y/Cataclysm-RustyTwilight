"""Jobs in a generated city."""

import json

from native_shared.animals import animal_spawns, native_map_record
from native_shared.common import STATUS, check, unpack
from native_shared.evolution import EVOLUTION, check_evolution
from native_shared.items import check_supplies
from native_shared.journeys import journey_keeper
from native_shared.pets import stair_dogs

ESCORTS = ("dog_return", "dog_whistle", "dog_alone", "dog_stairs")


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
