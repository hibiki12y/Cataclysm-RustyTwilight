"""Monsters that explode when they die, and the fields that they leave."""

import json

from native_shared.common import bn_effect, check
from native_shared.items import bn_ground, crt_ground, ground_ids

# The case, the keys that land the killing blow and the pressure beside it.
# The first cut glances off the tank. The chain adds a second blast of 15.
BLASTS = {
    "cleaner": ("death_blasts", "d", 30),
    "raptor": ("death_blasts", "d", 10),
    "tank": ("death_blasts", "dd", 50),
    "light": ("death_blasts", "d", 20),
    "plates": ("death_armor", "d", 30),
    "siege": ("death_armor", "dd", 50),
    "chain": ("death_chain", "d", 45),
    "beam": ("death_beam", "d", 20),
}
# The case, the reported fire and the number of bodies that it leaves.
FLAMES = {
    "fuel": ("death_fire", "fizzled", 0),
    "spark": ("death_fire", "ignited", 0),
    "fuel_lit": ("death_fire", "exploded", 0),
    "burner": ("death_fire", None, 1),
    "fizzle": ("death_fire", None, 1),
    "flash": ("death_fire", "exploded", 0),
    "ember": ("burning", "exploded", 0),
}


def saved_fields(slot, report):
    """Index the simulated cells by BN's absolute tile coordinates."""
    layout = report["bn_import"]["world"]
    ox, oy, _ = layout["origin"]
    width, _ = layout["size"]
    world = json.loads(slot.read_bytes())["game"]["state"]["world"]
    return {
        (ox + int(index) % width, oy + int(index) // width, kind): (
            cloud["intensity"],
            cloud["age"],
        )
        for index, fields in world["environment"]["here"].items()
        for kind, cloud in fields.items()
    }


def bn_fields(cells, floor):
    """Index the fields of BN submaps like `saved_fields`."""
    fields = {}
    for cell in cells:
        sx, sy, z = cell["coordinates"]
        rows = cell.get("fields", []) if z == floor else []
        for offset in range(0, len(rows), 3):
            x, y, entries = rows[offset : offset + 3]
            for kind, density, age in zip(*[iter(entries)] * 3):
                fields[sx * 12 + x, sy * 12 + y, kind] = (density, age)
    return fields


def native_burst(stage, report, source, cells, slot):
    """Compare every victim, the fire on it, the survivor, the fields and the loot."""
    ox, oy, z = report["bn_import"]["world"]["origin"]
    expected = []
    for m in source["active_monsters"]:
        fire = bn_effect(m, "onfire")
        # BN removes the effect on the turn after its duration reached zero.
        moves = 100 * (fire["duration"] + 1) if fire else None
        expected.append((m["pos_abs"], m["typeid"], m["hp"], moves))
    actual = [
        (
            [ox + m["position"][0], oy + m["position"][1], z],
            m["id"],
            m["hp"],
            m.get("burning_moves"),
        )
        for m in report["monsters"]
    ]
    check(
        sorted(actual) == sorted(expected), f"{stage} victims {actual}, BN {expected}"
    )
    body = source["player"]["body"]
    x, y, _ = source["player"]["abs_pos"]
    # `cells` holds the 24x24 tiles around the survivor. Wrecks elsewhere in
    # the region can shed nails of their own.
    ground = [
        row
        for row in ground_ids(crt_ground(report))
        if ((x + row[1]) // 24, (y + row[2]) // 24) == (x // 24, y // 24)
    ]
    check(
        saved_fields(slot, report) == bn_fields(cells, z)
        and ground == ground_ids(bn_ground(source, cells))
        and all(
            part["hp"] == body[name]["hp_cur"]
            for name, part in report["injuries"]["parts"].items()
        )
        and report["kills"] == 0,
        f"{stage} changed a BN field, item or wound during import",
    )
    if stage == "beam_alive":
        # The searchlight keeps its aim in three processors, and one more is
        # on its square. They must be there to show that its death takes them.
        state = json.loads(slot.read_bytes())["game"]["compatibility"]["imported"]
        (light,) = state["nearby"]["actors"]["states"]
        check(
            [it["id"] for it in light["items"]]
            == [it["typeid"] for it in source["active_monsters"][0]["inv"]]
            == ["processor"] * 3
            and [row[0] for row in crt_ground(report)] == ["processor"],
            "the searchlight lost its processors during import",
        )
    if stage == "chain":
        check(
            source["kill_tracker"]["kills"] == {"mon_hazmatbot": 1},
            "BN credited the survivor with the second blast",
        )


def continue_bursts(stages, play, initial, folder, say):
    """Kill the original creature after deleting BN and compare what BN left."""

    def victims(report):
        return sorted((m["position"], m["id"], m["hp"]) for m in report["monsters"])

    def loot(report):
        """Rounds are counted, as BN spreads them over two squares. The debris
        of t_wall (wall_bash_results) uses each engine's own RNG stream."""
        wall_debris = (
            "2x4",
            "cable",
            "cu_pipe",
            "nail",
            "pipe",
            "rock",
            "splinter",
            "wood_panel",
        )
        rows = {}
        for name, _, _, charges in crt_ground(report):
            if name != "corpse" and name not in wall_debris:
                rows[name] = rows.get(name, 0) + (charges or 1)
        return rows

    for stage in stages:
        source = stage + "_alive"
        native = initial[stage]
        # Every victim stands one step east of the survivor.
        tx, ty = native["player"][0] + 1, native["player"][1]
        _, keys, damage = BLASTS.get(stage, (None, "d", 0))
        start = source
        for n, key in enumerate(keys, 1):
            slot = f"hit_{n}"
            result = play(slot, ["--load", start], key)
            check(
                result["kills"] == int(n == len(keys)),
                f"{stage} hit {n} did not go as planned",
            )
            start = slot
        bodies = sum(row[0] == "corpse" for row in crt_ground(native))
        check(
            victims(result) == victims(native)
            and loot(result) == loot(native)
            and len(result["tactics"]["corpses"]) == bodies,
            f"{stage} left {victims(result)} and {loot(result)}, "
            f"BN {victims(native)} and {loot(native)}",
        )
        ox, oy, _ = native["bn_import"]["world"]["origin"]
        released, expected = (
            {
                (x - ox - tx, y - oy - ty, kind): density
                for (x, y, kind), (density, _) in saved_fields(folder / at, r).items()
            }
            for at, r in ((start, result), (stage, native))
        )
        if stage in FLAMES:
            _, outcome, dead = FLAMES[stage]
            # The blood of BN's mdeath::normal falls under the body without a
            # draw, so it is compared square for square.
            blood, bled = (
                {at: n for at, n in cloud.items() if at[2] == "fd_blood"}
                for cloud in (released, expected)
            )
            check(
                [f["outcome"] for f in result.get("flame_deaths", [])]
                == ([outcome] if outcome else [])
                and bodies == dead
                and sorted(released.values()) == sorted(expected.values())
                and released.get((0, 0, "fd_fire")) == expected.get((0, 0, "fd_fire"))
                and blood == bled,
                f"{stage} fire {released}, BN {expected}",
            )
        else:
            # Both games leave random smoke on the outer half of a blast. The
            # light of the searchlight stays where its last beam fell.
            def core(cloud):
                return {p for p in cloud if max(abs(p[0]), abs(p[1])) <= 1}

            def lit(cloud):
                return {at: n for at, n in cloud.items() if at[2] == "fd_spotlight"}

            reach = {"chain": 5, "raptor": 2, "light": 2, "beam": 2}.get(stage, 3)
            check(
                core(released) == core(expected) != set()
                and lit(released) == lit(expected)
                and {(k, n) for (_, _, k), n in released.items()}
                == {("fd_smoke", 3)}
                | ({("fd_spotlight", 1)} if stage == "beam" else set())
                and all(-3 <= x <= reach and abs(y) <= 3 for x, y, _ in released),
                f"{stage} smoke {released}, BN {expected}",
            )
            for report in (result, native):
                for name, part in report["injuries"]["parts"].items():
                    limit = damage if name in ("torso", "head") else damage * 5 // 4
                    check(
                        0 < part["max_hp"] - part["hp"] <= limit,
                        f"{stage} pressure on {name}",
                    )
            world = json.loads((folder / start).read_bytes())["game"]["state"]["world"]
            width, _ = native["bn_import"]["world"]["size"]
            opened = {
                (int(i) % width - tx, int(i) // width - ty): edit["current"]["terrain"]
                for zone in world["settlement"]["zones"].values()
                for i, edit in zone["changes"].items()
            }
            check(
                opened
                == ({(0, -1): "t_rock_floor_no_roof"} if stage == "tank" else {}),
                f"{stage} opened {opened}",
            )
        check(
            play("again", ["--load", start], "") == result
            and (folder / "again").read_bytes() == (folder / start).read_bytes(),
            f"{stage} changed on reload",
        )
        say(f"Verified the death of {stage} against BN")


def omits(report, warning):
    return warning in report["bn_import"]["warnings"]


def burst_stages(case):
    """The stages of one scenario: each monster before and after the killing blow."""
    return tuple(
        name + suffix
        for name, (home, *_) in (BLASTS | FLAMES).items()
        if home == case
        for suffix in ("_alive", "")
    )


def resume_bursts(run, stages):
    dead = [name for name in stages if not name.endswith("_alive")]
    continue_bursts(dead, run.play, run.initial, run.folder, run.say)
