"""Flashbangs and gas bombs that were lit in BN and go off in CRT."""

import json

from native_shared.blasts import bn_fields, saved_fields
from native_shared.common import check, unpack

SCENES = (
    "flash_near",
    "flash_wall",
    "flash_far",
    "flash_goggles",
    "flash_plugs",
    "flash_plugs_goggles",
    "gas_tear",
    "gas_toxic",
    "gas_smoke",
)
STAGES = tuple(name + suffix for name in SCENES for suffix in ("_before", ""))
GFX = True
STATES = {"stunned": None, "blind": "blind", "deaf": "deaf"}


def prepare(stage, avatar):
    """BN set off each bomb without a turn of the monsters. Hold them still."""
    data = avatar.read_bytes()
    head = data.split(b"\n", 1)[0] + b"\n" if data.startswith(b"#") else b""
    save = unpack(data)
    for monster in save["active_monsters"]:
        monster["speed"] = 1
        monster["moves"] = 0
    avatar.write_bytes(head + json.dumps(save).encode())


def verify(stage):
    report = stage.report
    if stage.name.endswith("_before"):
        bombs = report["active_explosives"]
        check(
            len(bombs) == 1 and bombs[0]["detonate_at"] == 200,
            f"{stage.name} fuse {bombs}",
        )
    return stage.player, stage.source["active_monsters"], stage.cells


def bn_seconds(effects, name):
    rows = effects.get(name)
    return next(iter(rows.values()))["duration"] if rows else 0


def crt_states(slot, report):
    """Seconds of stun, blindness and deafness of each monster by position."""
    ox, oy, z = report["bn_import"]["world"]["origin"]
    world = json.loads(slot.read_bytes())["game"]["state"]["world"]
    now = report["elapsed_moves"]
    states = {}
    zones = world.get("zones", [])
    check(zones, f"world keys {sorted(world)}")
    check(
        any(zone.get("monsters") for zone in zones) or not world.get("monsters"),
        f"zone keys {[sorted(zone) for zone in zones]}",
    )
    for m in [m for zone in zones for m in zone.get("monsters", [])]:
        timers = m.get("timers", {})
        rows = (timers.get("state", {}).get("conditions") or {}).get("rows", {})
        until = [
            timers.get("stunned_until", 0),
            rows.get("blind", {}).get("until", 0),
            rows.get("deaf", {}).get("until", 0),
        ]
        at = (ox + m["position"]["x"], oy + m["position"]["y"], z)
        states[at] = tuple(max(0, t - now) // 100 for t in until)
    return states


def resume(run):
    for name in SCENES:
        after = name
        slot = run.folder / "flashed"
        report = run.play("flashed", ["--load", name + "_before"], "..")
        player, monsters, cells = run.expected[after]
        check(not report["active_explosives"], f"{name} still lit")
        modifiers = report.get("tactics", {}).get("native_modifiers", [])
        blind = sum(m["remaining_moves"] // 100 for m in modifiers if m["id"] == "blind")
        bn_blind = bn_seconds(player.get("effects", {}), "blind")
        check(blind == bn_blind, f"{name} survivor blind {blind}, BN {bn_blind}")
        expected = {
            tuple(m["pos_abs"]): tuple(
                bn_seconds(m.get("effects", {}), effect) for effect in STATES
            )
            for m in monsters
        }
        actual = crt_states(slot, report)
        check(actual == expected, f"{name} monsters {actual}, BN {expected}")
        floor = report["bn_import"]["world"]["origin"][2]
        clouds = [
            {
                key: n
                for key, (n, _) in fields.items()
                if key[2] in ("fd_tear_gas", "fd_toxic_gas", "fd_smoke")
            }
            for fields in (saved_fields(slot, report), bn_fields(cells, floor))
        ]
        mine, theirs = clouds
        check(
            bool(mine) == bool(theirs),
            f"{name} cloud {len(mine)} squares, BN {len(theirs)}",
        )
        if theirs:
            spread = max(mine.values()), max(theirs.values())
            check(
                set(mine) == set(theirs) and spread[0] == spread[1],
                f"{name} cloud {sorted(mine.items())}, BN {sorted(theirs.items())}",
            )
        run.say(f"Verified {name} until its blast")
