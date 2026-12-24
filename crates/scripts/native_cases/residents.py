"""Residents with damaged body parts, effects, bionics, rules and orders.

The expected values come from the BN records and data/json/effects.json.
"""

import json

from native_shared.common import ROOT, check

# The second save is one hour later without a turn of the residents.
STAGES = ("now", "later")
GFX = True
PARTS = (
    "torso head eyes mouth arm_l arm_r hand_l hand_r leg_l leg_r foot_l foot_r num_bp"
).split()
MAIN = ("torso", "head", "arm_l", "arm_r", "leg_l", "leg_r")
ENGAGEMENT = ("none", "close", "weak", "hit", "all", "free_fire", "no_move")
AIM = ("when_convenient", "spray", "precise", "strictly_precise")
RULES = (
    "use_guns use_grenades use_silent avoid_friendly_fire allow_pick_up allow_bash "
    "allow_sleep allow_complain allow_pulp close_doors follow_close avoid_doors "
    "hold_the_line ignore_noise forbid_engage follow_distance_2 move_own_pace"
).split()
SECONDS = {"s": 1, "m": 60, "h": 3600, "d": 86400}


def kinds():
    rows = json.loads((ROOT / "data/json/effects.json").read_bytes())
    return {row["id"]: row for row in rows if row.get("type") == "effect_type"}


def period(kind):
    text = kind.get("int_dur_factor")
    if text is None:
        return 0
    amount, unit = text.split()
    return int(amount) * SECONDS[unit]


def shortened(duration, permanent, missed):
    """BN npc::batch_turns. Permanent effects only move in the coarse steps."""
    if not permanent:
        return duration - missed, missed > 0
    changed = False
    for step, least in ((1800, 1860), (300, 360)):
        while missed >= least:
            missed -= step
            if duration > 1:
                changed = True
                duration = 1 if duration < step else duration - step
    return duration, changed


def afflictions(record, missed):
    found = []
    table = kinds()
    for name, rows in record.get("effects", {}).items():
        if name in ("disabled", "webbed", "asked_to_train", "infection"):
            continue
        for key, row in rows.items():
            kind = table[name]
            permanent = row.get("permanent", False) or kind.get("permanent", False)
            left, changed = shortened(row["duration"], permanent, missed)
            if left <= 0:
                continue
            level = max(row["intensity"], 1)
            if changed and period(kind):
                level = min(kind.get("max_intensity", 1), left // period(kind) + 1)
            found.append(
                {
                    "id": name,
                    "part": PARTS[int(key)],
                    "start": 0,
                    "seconds": left,
                    "intensity": level,
                    **({"permanent": True} if permanent else {}),
                }
            )
    return sorted(found, key=lambda row: (row["id"], row["part"]))


def parts(record):
    disabled = {PARTS[int(key)] for key in record.get("effects", {}).get("disabled", {})}
    found = []
    for name in MAIN:
        body = record["body"][name]
        hp, top = body["hp_cur"], body["hp_max"]
        limb = name not in ("torso", "head")
        broken = limb and (hp == 0 or (name in disabled and hp < top))
        found.append({"hp": hp, "max": top, **({"broken": True} if broken else {})})
    return found


def joules(text):
    amount, unit = text.split()
    return int(amount) * {"kJ": 1000, "J": 1, "mJ": 1}[unit]


def bn_name(rule):
    """CRT writes this one rule of BN without the underscore."""
    return "follow_distance_2" if rule == "follow_distance2" else rule


def rules(record):
    saved = record["rules"]
    return {
        "engagement": ENGAGEMENT[saved["engagement"]],
        "aim": AIM[saved["aim"]],
        "reserve": saved["cbm_reserve"],
        "recharge": saved["cbm_recharge"],
        "on": [name for name in RULES if saved[f"rule_{name}"]],
        "forced": {
            name: saved[f"override_{name}"]
            for name in RULES
            if saved[f"override_enable_{name}"]
        },
    }


def dressing_effects(actor, now):
    """Under npc-survival, bandaged/disinfected on tracked parts live in survival.dressings."""
    table = kinds()
    dressings = (actor["features"].get("survival") or {}).get("dressings") or {}
    found = []
    for key, row in dressings.items():
        part = MAIN[int(key)]
        for name, field in (
            ("bandaged", "bandaged_until"),
            ("disinfected", "disinfected_until"),
        ):
            until = row.get(field, 0)
            if until <= now:
                continue
            left = (until - now) // 100
            kind = table[name]
            step = period(kind)
            level = (
                min(kind.get("max_intensity", 1), left // step + 1) if step else 1
            )
            found.append(
                {
                    "id": name,
                    "part": part,
                    "start": 0,
                    "seconds": left,
                    "intensity": level,
                }
            )
    return found


def verify(stage):
    turn = stage.source["turn"]
    now = stage.report["elapsed_moves"]
    records = {record["name"]: record for record in stage.people}
    actors = {actor["template"]: actor for actor in stage.report["npcs"]}
    result = {}
    for name in ("CRT Follower", "CRT Guard"):
        record = records[name]
        actor = actors[f"bn_resident_{record['id']}"]
        profile = actor["features"]["profile"]
        missed = max(0, turn - record.get("last_updated", turn))
        check(parts(record) == profile["parts"], f"{name} parts {profile['parts']}")
        expected = afflictions(record, missed)
        actual = sorted(
            profile.get("afflictions", []) + dressing_effects(actor, now),
            key=lambda row: (row["id"], row["part"]),
        )
        check(
            actual == expected,
            f"{name} effects {actual} != {expected}",
        )
        profile = {**profile, "afflictions": actual}
        implants = [row["id"] for row in record.get("my_bionics", [])]
        check(
            [row["id"] for row in profile.get("implants", [])] == implants,
            f"{name} bionics",
        )
        check(
            profile["power"]
            == {
                "joules": joules(record["power_level"]),
                "limit": joules(record["max_power_level"]),
            },
            f"{name} power {profile['power']}",
        )
        check(
            sorted(profile["mutations"]) == sorted(record["mutations"]),
            f"{name} mutations",
        )
        for trait, row in profile["mutations"].items():
            check(row.get("base", False) == (trait in record["traits"]), trait)
        own = profile.get("rules")
        if own is not None:
            own = {key: own.get(key, {}) for key in rules(record)}
            own["on"] = sorted((bn_name(rule) for rule in own["on"]), key=RULES.index)
            own["forced"] = {bn_name(key): value for key, value in own["forced"].items()}
            check(own == rules(record), f"{name} rules {own} != {rules(record)}")
        post = [record.get(key) for key in ("guardx", "guardy", "guardz")]
        post = None if None in post or -(2**31) in post else post
        check(profile.get("post") == post, f"{name} post {profile.get('post')}")
        wait = record.get("restock", 0) - turn
        check(
            profile.get("restock") == (wait * 100 if wait > 0 else None),
            f"{name} restock",
        )
        errand = profile.get("errand")
        if record.get("comp_mission_id"):
            check(
                errand
                == {
                    "mission": record["comp_mission_id"],
                    "role": record["comp_mission_role"],
                    "place": record["comp_mission_pt"],
                },
                f"{name} errand {errand}",
            )
        else:
            check(errand is None, f"{name} errand")
        result[name] = profile

    follower, guard = result["CRT Follower"], result["CRT Guard"]
    # The values that the BN test case set.
    check(
        [part["hp"] for part in follower["parts"]] == [43, 108, 0, 108, 12, 108],
        "follower health",
    )
    check(follower["power"] == {"joules": 500, "limit": 200000}, "follower power")
    check(follower["rules"]["engagement"] == "all", "follower engagement")
    check(follower["rules"]["forced"].get("allow_sleep") is False, "sleep override")
    check(guard["errand"]["mission"] == "_old_job", "guard errand")
    seconds = {row["id"]: row["seconds"] for row in follower["afflictions"]}
    if stage.name == "later":
        check(turn - records["CRT Follower"]["last_updated"] == 3600, "missed hour")
        check(seconds == {"bandaged": 82800, "infected": 300}, f"later {seconds}")
    else:
        check(
            seconds == {"bandaged": 86400, "infected": 3600, "shakes": 1800},
            f"now {seconds}",
        )
    warnings = stage.report["bn_import"]["warnings"]
    check(
        any(text.startswith("Effects, bionics and mutations") for text in warnings),
        "missing warning about state that does not act",
    )
    return result
