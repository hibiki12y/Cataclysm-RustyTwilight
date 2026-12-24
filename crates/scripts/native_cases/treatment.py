"""Splints, dressings and a cauterized wound of BN's avatar."""

import json
import sqlite3
import zlib
from contextlib import closing

from native_shared.common import check

STAGES = (
    "splint_before",
    "splint_later",
    "disinfect_before",
    "disinfect_after",
    "cauterize_before",
    "cauterize_after",
)
# The CRT parts in their order, with the body part tokens of a BN save.
PARTS = (
    ("torso", "0"),
    ("head", "1"),
    ("arm_l", "4"),
    ("arm_r", "5"),
    ("leg_l", "8"),
    ("leg_r", "9"),
)


def prepare(stage, avatar):
    """Take the used bottle from the ground of the copy.

    The test lets it fall after disinfect_after, and BN marks it as dirty.
    CRT refuses to import dirty medicine, which is no rule of this scenario.
    """
    if not stage.startswith("cauterize"):
        return
    with closing(sqlite3.connect(avatar.parent / "map.sqlite3")) as db:
        rows = db.execute("SELECT path,compression,data FROM files").fetchall()
        for path, codec, data in rows:
            raw = zlib.decompress(data) if codec == "zlib" else data
            if b'"disinfectant"' not in raw:
                continue
            head, body = raw.split(b"\n", 1) if raw.startswith(b"#") else (b"", raw)
            submaps = json.loads(body)
            for submap in submaps:
                # x, y and the pile of each tile. BN saves no empty pile.
                flat, kept = submap["items"], []
                for x, y, pile in zip(flat[::3], flat[1::3], flat[2::3], strict=True):
                    pile = [i for i in pile if i["typeid"] != "disinfectant"]
                    if pile:
                        kept += [x, y, pile]
                submap["items"] = kept
            raw = head + b"\n" * bool(head) + json.dumps(submaps).encode()
            db.execute(
                "UPDATE files SET data=? WHERE path=?",
                (zlib.compress(raw) if codec == "zlib" else raw, path),
            )
        db.commit()


def bn_parts(player):
    """HP, dressing times, counters and broken limbs of a BN save."""
    effects = player["effects"]

    def seconds(effect, token):
        return effects.get(effect, {}).get(token, {}).get("duration", 0)

    return [
        (
            name,
            player["body"][name]["hp_cur"],
            seconds("bandaged", token),
            seconds("disinfected", token),
            player["body"][name]["damage_bandaged"],
            player["body"][name]["damage_disinfected"],
            token in effects.get("disabled", {}),
            token in effects.get("bleed", {}),
            token in effects.get("bite", {}),
        )
        for name, token in PARTS
    ]


def crt_parts(slot):
    injuries = json.loads(slot.read_bytes())["game"]["state"]["world"]["injuries"]
    return [
        (
            name,
            part["hp"],
            part["bandage_seconds"],
            part.get("disinfected_seconds", 0),
            part.get("damage_bandaged", 0),
            part.get("damage_disinfected", 0),
            part["fractured"],
            part["bleeding"] > 0,
            part["bitten"],
        )
        for (name, _), part in zip(PARTS, injuries["parts"], strict=True)
    ], injuries["pain"]


def splints(report):
    return [
        row["id"]
        for row in report["item_instances"]
        if row["equipped"] and row["id"] == "arm_splint"
    ]


def verify(stage):
    actual, pain = crt_parts(stage.slot)
    expected = bn_parts(stage.player)
    check(actual == expected, f"{stage.name} wounds: {actual}, BN {expected}")
    check(pain == stage.player["pain"], f"{stage.name} pain {pain}")
    worn = [w["typeid"] for w in stage.player["worn"] if w["typeid"] == "arm_splint"]
    check(splints(stage.report) == worn, f"{stage.name} splint {worn}")


def resume(run):
    """Play the ten minutes between the two splint saves in CRT.

    The healing is by chance, so a part can be one HP ahead of BN's.
    """
    report = run.play("waited", ["--load", "splint_before"], "~2~2")
    actual, _ = crt_parts(run.folder / "waited")
    expected, _ = crt_parts(run.folder / "splint_later")
    check(
        report["elapsed_moves"] == 60_000
        and all(
            a[0] == b[0] and 0 <= a[1] - b[1] <= 1 and a[2:4] == b[2:4] and a[6:] == b[6:]
            for a, b in zip(actual, expected, strict=True)
        ),
        f"splint_before after ten minutes: {actual}, BN {expected}",
    )
    run.say("Verified ten minutes of dressings against BN")
