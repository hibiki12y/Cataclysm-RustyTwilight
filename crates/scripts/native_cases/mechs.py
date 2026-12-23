"""A mech from the empty frame to a collision."""

from native_shared.common import check
from native_shared.items import single_item
from native_shared.pets import pet_duration

STAGES = (
    "empty",
    "installed",
    "pilot",
    "walked",
    "crouched",
    "ran",
    "exited",
    "removed",
    "automatic",
    "burst",
    "contact",
    "strike",
    "protected",
    "lifter",
    "exposed",
    "charge_before",
    "charge_tick",
    "charge_full",
    "charge_idle",
    "wall_ready",
    "wall_impact",
    "collision_ready",
    "collision_impact",
    "intercepted",
)
GFX = True


def machine(report):
    (frame,) = [m for m in report["monsters"] if "mech" in m]
    return frame


def native_mechs(stage, report, source):
    frame = machine(report)
    status = frame["mech"]
    (mech,) = [m for m in source["active_monsters"] if m["typeid"] == frame["id"]]
    rider = source["player"]
    piloting = "riding" in rider["effects"]
    cell = mech.get("battery_item")
    charge = cell["contents"]["items"][0]["charges"] if cell else None
    loose = [it for it in report["item_instances"] if it["id"] == status["battery"]]
    check(
        frame["hp"] == mech["hp"]
        and status["charges"] == charge
        and status["capacity"] == 100000
        and frame["ridden"] == piloting
        and bool(report["movement"].get("mech")) == piloting
        and len(loose) == int(not cell)
        and not any(it["id"] == status["weapon"] for it in report["item_instances"]),
        f"{stage} mech HP, ownership or power",
    )
    if loose:
        check(
            loose[0]["battery"]["charges"] == (90001 if stage == "empty" else 89995)
            and loose[0]["position"]
            == (None if stage == "empty" else report["player"]),
            f"{stage} loose battery position or charge",
        )
    if piloting:
        check(
            frame["position"] == report["player"]
            and report["movement"]["rider_hit_denominator"]
            == (None if status["defensive"] else 2),
            f"{stage} rider position or cockpit defense",
        )
        if status["weapon"]:
            gun = report["equipment"]["ranged"]
            check(
                gun["weapon"] == rider["weapon"]["typeid"] == status["weapon"]
                and gun["integrated"]
                and gun["battery_charges"] == charge
                and gun["rounds"] == charge // status["shot_cost"]
                and gun["mode"]
                == ("AUTO" if stage in ("automatic", "burst") else "DEFAULT"),
                f"{stage} native weapon, mode or shots",
            )
    parts = report["injuries"]["parts"]
    check(
        all(p["hp"] == rider["body"][name]["hp_cur"] for name, p in parts.items()),
        f"{stage} pilot injuries",
    )
    if stage.startswith("charge_"):
        expected = {
            "charge_before": {"gain": 200, "in_moves": 100},
            "charge_tick": {"gain": 99, "in_moves": 72000},
        }.get(stage)
        check(status.get("next_charge") == expected, f"{stage} charge boundary")
    if stage.startswith(("wall_", "collision_")) or stage == "intercepted":
        x, y = report["player"]
        hulks = sorted(
            (m for m in report["monsters"] if m["id"] == "mon_zombie_hulk"),
            key=lambda m: m["position"],
        )
        original = sorted(
            (m for m in source["active_monsters"] if m["typeid"] == "mon_zombie_hulk"),
            key=lambda m: m["pos_abs"],
        )
        check(
            len(hulks) == len(original) == (2 if stage.startswith("collision_") else 1)
            and all(
                live["position"] == [x + i, y]
                and live["hp"] == saved["hp"]
                and live.get("sap_moves", 0) == 100 * pet_duration(saved, "sap")
                for i, (live, saved) in enumerate(zip(hulks, original), 1)
            ),
            f"{stage} actual impact target, landing, sap or health",
        )
        if stage == "intercepted":
            check(
                frame["hp"] + hulks[0]["hp"] == 320 + 480 - 16
                and 0 < hulks[0]["sap_moves"] < 1600,
                "a glob missed both bodies or hit the rider through a closed cockpit",
            )
    if stage in ("protected", "exposed"):
        loss = sum(p["max_hp"] - p["hp"] for p in parts.values())
        check(
            (loss == 0 and frame["hp"] == 320 - 32)
            if stage == "protected"
            else (0 < loss < 16 and loss + 400 - frame["hp"] == 16),
            f"{stage} diverted melee or projectile",
        )


def continue_mechs(play, initial, folder):
    def charges(report):
        return machine(report)["mech"]["charges"]

    for begin, key, end in (
        ("empty", "_6-.", "installed"),
        ("installed", "_6m", "pilot"),
        ("pilot", "l", "walked"),
        ("walked", "_ch", "crouched"),
        ("crouched", "_u!l!", "ran"),
        ("ran", "_4d", "exited"),
        ("exited", "_6-.", "removed"),
        ("contact", "l", "strike"),
        ("automatic", "*6.", "burst"),
        ("charge_before", ".", "charge_tick"),
    ):
        after = play("action", ["--load", begin], key)
        target = initial[end]
        check(
            charges(after) == charges(target)
            and machine(after)["ridden"] == machine(target)["ridden"]
            and after["bn_import"]["current_position"]
            == target["bn_import"]["current_position"],
            f"{begin} action {key} did not match {end}",
        )
        check(
            after == play("again", ["--load", "action"], ""),
            f"{end} changed on restore",
        )
        if end == "strike":
            check(
                after["combat_report"]["attacks"][0]["attacker"]
                == {"monster": "mon_mech_recon"}
                and after["survivor"]["stamina"]
                >= initial[begin]["survivor"]["stamina"],
                "frame did not pay for the strike",
            )

    # BN flings the stationary bodies directly. The CRT pilot rolls the
    # hydraulic strike on swing four. Exclude the first three hits from
    # the comparison and allow the two engines to roll different forces.
    def hulks(report):
        return sorted(
            (m for m in report["monsters"] if m["id"] == "mon_zombie_hulk"),
            key=lambda m: m["position"],
        )

    for case, low, high in (("wall", 116, 248), ("collision", 188, 380)):
        ready, impact = f"{case}_ready", f"{case}_impact"
        before = play("aim", ["--load", ready], "lll")
        after = play("flung", ["--load", "aim"], "l")
        hits = after["combat_report"]["attacks"]
        x, y = after["player"]
        check(
            len(hits) == len(hulks(after)) == len(hulks(initial[impact]))
            and charges(before) - charges(after) == 5
            and hits[0].get("trajectory")
            == {
                "aim": None,
                "origin": {"x": x + 1, "y": y},
                "path": [{"x": x + 2, "y": y}],
                "landing": {"x": x + 1, "y": y},
            },
            f"{case} incorrect hydraulic trajectory or power cost",
        )
        for start, finish in ((initial[ready], initial[impact]), (before, after)):
            bodies = hulks(finish)
            losses = [
                a["hp"] - b["hp"] for a, b in zip(hulks(start), bodies, strict=True)
            ]
            check(
                len(set(losses)) == 1
                and low <= losses[0] <= high
                and [m["position"] for m in bodies]
                == [m["position"] for m in hulks(initial[impact])],
                f"{case} wrong landing or unequal impact force {losses}",
            )
        check(
            after == play("continuous", ["--load", ready], "llll")
            and (folder / "continuous").read_bytes() == (folder / "flung").read_bytes()
            and after == play("reopened", ["--load", "flung"], ""),
            f"{case} impact changed across a checkpoint",
        )
    original = single_item(initial["empty"], "huge_atomic_battery_cell")["instance"]
    ride = play("ride", ["--load", "empty"], "_6-._6ml")
    check(
        machine(ride)["mech"]["cell"] == original,
        "installation replaced the chosen battery",
    )
    exit_keys = "_ch_u!l!_4d_6-."
    exit_report = play("exit", ["--load", "ride"], exit_keys)
    loose = single_item(exit_report, "huge_atomic_battery_cell")
    check(
        loose["instance"] == original
        and loose["position"] == exit_report["player"]
        and loose["battery"]["charges"] == 89995
        and exit_report == play("full", ["--load", "empty"], "_6-._6ml" + exit_keys)
        and (folder / "full").read_bytes() == (folder / "exit").read_bytes(),
        "battery exchange changed after resuming in the cockpit",
    )


def verify(stage):
    native_mechs(stage.name, stage.report, stage.source)


def resume(run):
    continue_mechs(run.play, run.initial, run.folder)
