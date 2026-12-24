"""Venom from rattlesnake and triffid blows, and uncanny dodge of a shot."""

from native_shared.common import check

STAGES = ("venom_start", "maw_before", "maw_after")
GFX = True


def modifiers(report):
    return {
        row["id"]: (row["part"], row["intensity"], row["remaining_moves"] // 100)
        for row in report.get("tactics", {}).get("native_modifiers", [])
    }


def bn_effects(player):
    out = {}
    for eid in ("poison", "badpoison", "paralyzepoison"):
        parts = player.get("effects", {}).get(eid)
        if not parts:
            continue
        for row in parts.values():
            out[eid] = (row["intensity"], row["duration"])
    return out


def verify(stage):
    """Verify imported venom timers on the survivor and signal maw position/hp."""
    if stage.name == "venom_start":
        bn = bn_effects(stage.player)
        crt = modifiers(stage.report)
        check("badpoison" in bn and "paralyzepoison" in bn, f"BN venom: {bn}")
        for eid, (intensity, duration) in bn.items():
            check(eid in crt, f"missing {eid} in CRT: {crt}")
            _, got_intensity, got_seconds = crt[eid]
            check(
                got_intensity == intensity and got_seconds == duration,
                f"{eid}: CRT {crt[eid]} != BN {(intensity, duration)}",
            )
    else:
        found = [(m["id"], m["hp"]) for m in stage.report["monsters"]]
        check(found and found[0][0] == "mon_signal_maw", f"{stage.name}: {found}")
        native = [m for m in stage.source["active_monsters"] if m["typeid"] == "mon_signal_maw"]
        check(len(native) == 1 and native[0]["hp"] == found[0][1], f"{stage.name}: {found}")
        if stage.name == "maw_after":
            # BN charged the 50-move uncanny dodge cost; CRT starts imported hostiles at 0.
            check(native[0]["moves"] == -50, f"expected -50 moves, got {native[0]['moves']}")
    return None
