"""Monsters that release others when they die."""

from native_shared.common import check
from native_shared.items import bn_ground, crt_ground, ground_ids

DEATH_SPAWNS = ("worm", "rats", "sealed", "split", "ally", "truce", "glob", "nymphs")
STAGES = tuple(name + suffix for name in DEATH_SPAWNS for suffix in ("_alive", ""))
GFX = True


def native_death_spawns(stage, report, source, cells):
    """Import both generations, including the original split's individual HP."""
    ox, oy, z = report["bn_import"]["world"]["origin"]
    expected = sorted(
        (
            m["pos_abs"],
            m["typeid"],
            m["hp"],
            m["speed"],
            m["friendly"] < 0,
            max(m["friendly"], 0) * 100,
        )
        for m in source["active_monsters"]
    )
    actual = sorted(
        (
            [ox + m["position"][0], oy + m["position"][1], z],
            m["id"],
            m["hp"],
            m["base_speed"],
            m["robot"]["friendly"],
            m.get("temporary_friendship_moves", 0),
        )
        for m in report["monsters"]
    )
    # BN stacks the three portions of a dissolved blob. CRT numbers them
    # separately. A native corpse is still an ordinary imported floor item.
    ground = sorted(
        (item, x, y)
        for item, x, y, charges in bn_ground(source, cells)
        for _ in range(charges or 1)
    )
    check(
        (bool(expected) or stage == "glob")
        and actual == expected
        and ground_ids(crt_ground(report)) == ground
        and report["kills"] == 0,
        f"{stage} changed a BN creature, allegiance or drop during import",
    )


def continue_death_spawns(play, initial, say):
    """Kill each original parent after deleting BN. Check both random streams."""
    for stage in DEATH_SPAWNS:
        before = stage + "_alive"
        (parent,) = initial[before]["monsters"]
        x, y = parent["position"]
        result = play("slain", ["--load", before], "d")
        native = initial[stage]
        brood = result["monsters"]
        sites = {tuple(m["position"]) for m in brood}
        bodies = result["tactics"]["corpses"]
        reach = 2 if stage == "rats" else 1
        check(
            parent["hp"] == result["kills"] == 1
            and len(sites) == len(brood) == len(native["monsters"])
            # Rats may stumble one step in the time that the blow took.
            and ((x, y) in sites or stage in ("glob", "rats"))
            and all(max(abs(px - x), abs(py - y)) <= reach for px, py in sites)
            and all(m["offspring"] and m["hp"] == m["max_hp"] for m in brood)
            and len(bodies) == int(stage == "nymphs")
            and all(b["monster"] == parent["id"] for b in bodies)
            and ground_ids(crt_ground(result))
            == [it for it in ground_ids(crt_ground(native)) if it[0] != "corpse"],
            f"{stage} changed the population, placement, body or slime yield",
        )
        if stage in ("split", "truce", "ally"):
            for children in (native["monsters"], brood):
                masses = {m["base_speed"] for m in children}
                (mass,) = masses
                kind = "mon_blob_small" if mass < 50 else "mon_blob"
                check(
                    30 <= parent["base_speed"] - mass <= 50
                    and all(m["hp"] == mass and m["id"] == kind for m in children)
                    and all(m["attitude"] == parent["attitude"] for m in children),
                    f"{stage} split lost its mass or changed sides",
                )
        else:

            def stats(actors):
                return sorted((m["id"], m["hp"], m["base_speed"]) for m in actors)

            check(stats(brood) == stats(native["monsters"]), f"{stage} child stats")
        check(play("again", ["--load", "slain"], "") == result, f"{stage} reload")
        if stage == "truce":
            left = parent["temporary_friendship_moves"] - result["elapsed_moves"]
            check(
                left > 0
                and all(m["temporary_friendship_moves"] == left for m in brood),
                "the split restarted its inherited clock",
            )
            ending = play("ending", ["--load", "slain"], "." * ((left - 1) // 100))
            after = play("expired", ["--load", "ending"], ".")
            check(
                len(ending["monsters"]) == len(after["monsters"]) == 2
                and all(
                    m["temporary_friendship_moves"] == 93 for m in ending["monsters"]
                )
                and all(
                    m["attitude"] == "attack" and "temporary_friendship_moves" not in m
                    for m in after["monsters"]
                )
                and play("again", ["--load", "expired"], "") == after,
                "the fragments disagreed on truce expiry",
            )
    say("Verified eight death spawns before and after the killing blow")


def verify(stage):
    native_death_spawns(stage.name, stage.report, stage.source, stage.cells)


def resume(run):
    continue_death_spawns(run.play, run.initial, run.say)
