"""Monsters that evolve while the survivor is away."""

import json
import re
from functools import cache

from native_shared.common import ROOT, check

# The days that pass for the animals of each scenario before the survivor returns.
EVOLUTION = {"age_fresh": 0, "age_aged": 91, "age_year": 365, "age_paused": 365}
WAITING = ("offer", "assigned", "waiting", "nearby", "reloaded")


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
