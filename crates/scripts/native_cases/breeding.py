"""Animals that lay eggs or wait for their young.

BN moved its clock and called try_reproduce for one animal at a time. CRT
starts from the fresh save and waits to the same midnights instead. The
survivor would die of thirst on the way, which BN's test never met, so the
needs in the CRT checkpoint are reset before each day.

The import carries BN's baby_timer. A date that has passed becomes due at the
import, and an animal without one is dated from its import, as in BN.
"""

import json
import re

from native_shared.common import check

STAGES = ("breeding_fresh", "breeding_born", "breeding_spawned", "breeding_absence")
GFX = True
# With this seed the three hens and the grouse lay at their first date.
SEED = "42"

DAY = 86_400
# BN's reproduction intervals in days with its 30 day season.
DAYS = {
    "mon_chicken": 5,
    "mon_grouse": 13,
    "mon_dog": 579,
    "mon_dog_pup": 579,
    "mon_cow": 735,
}
# What BN keeps as baby_timer. None is an animal without a date.
FRESH = [475_200] * 3 + [1_166_400] + [50_068_800] * 3 + [63_547_200]
BORN = [907_200] * 2 + [4_795_200, 2_289_600] + [100_094_400] * 3 + [127_051_200]
# The male call on the pet hen, then the three newborns.
SPAWNED = BORN[1:] + [4_795_200] + [54_388_801] * 2 + [None]
BN_DATES = dict(
    zip(STAGES, (FRESH, BORN, SPAWNED, SPAWNED + [554_644_801]), strict=True)
)
# The turns at which BN called the hens and the grouse: half a day after.
HENS, GROUSE = 518_400, 1_209_600


def world_of(slot):
    return json.loads(slot.read_bytes())["game"]["state"]["world"]


def dates(world, start):
    """CRT's next dates as BN turns. CRT counts moves from the import."""
    rows = world["features"]["breeding"]["next"]["valley"]
    return sorted(start + moves // 100 for moves in rows.values())


def laid(report):
    return sorted(
        (i["id"], *i["position"], i["pack_charges"], i["food"]["age_seconds"])
        for i in report["item_instances"]
        if i["id"].startswith("egg_")
    )


def native_eggs(stage):
    """BN's eggs as CRT reports them. The age of an imported egg is BN's rot."""
    ox, oy, _ = stage.report["bn_import"]["world"]["origin"]
    rows = []
    for cell in stage.cells:
        sx, sy, _ = cell["coordinates"]
        pile = cell.get("items", [])
        for dx, dy, items in zip(pile[::3], pile[1::3], pile[2::3]):
            rows += [
                (
                    (i["typeid"], sx * 12 + dx - ox, sy * 12 + dy - oy)
                    + (i["charges"], i["rot"]),
                    (
                        i["typeid"],
                        i["bday"],
                        "SPAWN_FRIENDLY" in i.get("item_tags", []),
                    ),
                )
                for i in items
                if i["typeid"].startswith("egg_")
            ]
    return sorted(row for row, _ in rows), sorted(kept for _, kept in rows)


def check_animals(stage):
    """Placed animals stand where BN has them. Young that BN still keeps as
    spawn points of the map appear within three squares of their point."""
    ox, oy, _ = stage.report["bn_import"]["world"]["origin"]
    left = [
        (m["id"], *m["position"], m["robot"]["friendly"])
        for m in stage.report["monsters"]
    ]
    for m in stage.source["active_monsters"]:
        x, y, _ = m["pos_abs"]
        row = (m["typeid"], x - ox, y - oy, m["friendly"] == -1)
        check(row in left, f"{stage.name} animal {row}")
        left.remove(row)
    for cell in stage.cells:
        sx, sy, _ = cell["coordinates"]
        for kind, count, dx, dy, _, _, friendly, _ in cell.get("spawns", []):
            x, y = sx * 12 + dx - ox, sy * 12 + dy - oy
            for _ in range(count):
                near = [
                    m
                    for m in left
                    if (m[0], m[3]) == (kind, friendly)
                    and max(abs(m[1] - x), abs(m[2] - y)) <= 3
                ]
                check(near, f"{stage.name} no young {kind} near {x},{y}")
                left.remove(near[0])
    check(not left, f"{stage.name} animals that BN does not have: {left}")


def verify(stage):
    source = stage.source
    bn = [m["baby_timer"] for m in source["active_monsters"]]
    check(
        sorted(bn, key=str) == sorted(BN_DATES[stage.name], key=str),
        f"{stage.name} BN dates {bn}",
    )
    check_animals(stage)
    eggs, kept = native_eggs(stage)
    expected = [
        ("egg_chicken", 475_200, False),
        ("egg_chicken", 475_200, True),
        ("egg_grouse", 1_166_400, False),
    ]
    check(
        kept == ([] if stage.name == "breeding_fresh" else expected),
        f"{stage.name} BN eggs {kept}",
    )
    check(laid(stage.report) == eggs, f"{stage.name} eggs {laid(stage.report)}")

    stage.play("dated", ["--load", stage.name], ".")
    start = source["turn"]
    wanted = sorted(
        start + DAYS[m["typeid"]] * DAY
        if m["baby_timer"] is None
        else max(start, m["baby_timer"])
        for m in source["active_monsters"]
        if m["typeid"] in DAYS
    )
    # Young that BN still keeps as spawn points come after the placed animals.
    young = stage.report["monsters"][len(source["active_monsters"]) :]
    wanted = sorted(
        wanted + [start + DAYS[m["id"]] * DAY for m in young if m["id"] in DAYS]
    )
    actual = dates(world_of(stage.slot.with_name("dated")), start)
    check(actual == wanted, f"{stage.name} CRT dates {actual}")
    if stage.name == "breeding_fresh":
        check(actual == sorted(bn), "the first dates differ from BN")
    return start


def rest(slot):
    """Reset the needs in a checkpoint and sign it again."""
    raw = re.sub(rb'("(?:\\.|[^"\\])*")|\s+', lambda m: m[1] or b"", slot.read_bytes())
    game = raw[len(b'{"game":') : raw.rindex(b',"checksum":')]
    start = game.index(b'"needs":{')
    end = game.index(b'"rolls":', start)
    needs = game[start:end]
    for name, value in (
        (b"stored_kcal", 17500),
        (b"stomach_kcal", 0),
        (b"hunger", 0),
        (b"thirst", 0),
        (b"fatigue", 0),
        (b"sleep_deprivation", 0),
    ):
        needs, found = re.subn(
            rb'"%s":-?\d+' % name, b'"%s":%d' % (name, value), needs, count=1
        )
        check(found == 1, f"no {name.decode()} in the checkpoint")
    game = game[:start] + needs + game[end:]
    digest = 0xCBF29CE484222325
    for byte in game:
        digest = ((digest ^ byte) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    slot.write_bytes(b'{"game":%s,"checksum":%d}' % (game, digest))


def wait_until(run, report, start, turn):
    """Wait to a midnight and act once there, so that CRT reads the dates."""
    end = (turn - start) * 100
    slot = run.folder / "waited"
    while report["elapsed_moves"] < end:
        rest(slot)
        before = report["elapsed_moves"]
        # One day, or else up to the next midnight.
        key = "~7" if end - before >= DAY * 100 else "~6"
        report = run.play("waited", ["--load", "waited"], key)
        check(
            report["elapsed_moves"] > before and report["hp"] == 100,
            "the wait stopped",
        )
    # A hungry animal can eat an egg in its next turn, so keep this moment too.
    arrived = run.play("arrived", ["--load", "waited"], "")
    run.play("waited", ["--load", "waited"], ".")
    return arrived


def resume(run):
    start = run.expected["breeding_fresh"]
    report = run.play("waited", ["--load", "breeding_fresh"], ".")
    later = [50_068_800] * 3 + [63_547_200]
    for turn, hens, grouse in (
        (HENS, 907_200, 1_166_400),
        (GROUSE, 1_339_200, 2_289_600),
    ):
        report = wait_until(run, report, start, turn)
        world = world_of(run.folder / "waited")
        actual = dates(world, start)
        check(actual == sorted([hens] * 3 + [grouse] + later), f"dates {actual}")
        if turn == GROUSE:
            # One or two eggs, as BN's rng(1, baby_count) gives.
            eggs = [row for row in laid(report) if row[0] == "egg_grouse"]
            age = GROUSE - 1_166_400
            check(
                eggs
                and sum(row[3] for row in eggs) <= 2
                and all(row[4] == age for row in eggs),
                f"grouse eggs {eggs}",
            )
            run.say("Verified the eggs of the grouse at BN's midnight")
            continue
        # BN laid at the same midnight, and each egg is as old as its date.
        eggs = [(row[0], row[3], row[4]) for row in laid(report)]
        check(eggs == [("egg_chicken", 1, HENS - 475_200)] * 3, f"eggs {eggs}")
        (pet,) = [
            m["position"]
            for m in report["monsters"]
            if m["id"] == "mon_chicken" and m["robot"]["friendly"]
        ]
        world = world_of(run.folder / "arrived")
        friendly = world["features"]["breeding"]["friendly_eggs"]
        check(
            [
                i["position"]
                for i in report["item_instances"]
                if i["instance"] in friendly
            ]
            == [pet],
            "the egg of the pet hen is not the one friendly egg",
        )
        run.say("Verified the eggs of the hens at BN's midnight")
    check(
        run.play("again", ["--load", "arrived"], "") == report,
        "the waited world changed on reload",
    )
