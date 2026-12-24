"""The charge timers, the shield and the switched on mutations of a survivor."""

import json

from native_shared.common import check

STAGES = ("body_on", "body_3", "body_12", "body_110")

# Devices whose timer counts more than one turn.
LONG_TIMERS = ("bio_scent_mask",)
TOGGLES = ("BIOLUM1", "WEB_WEAVER")


def world_of(path):
    return json.loads(path.read_bytes())["game"]["state"]["world"]


def omitted(warnings):
    prefix, suffix = "The bionic module ", " is not supported and was omitted."
    return {
        text.removeprefix(prefix).removesuffix(suffix)
        for text in warnings
        if text.startswith(prefix) and text.endswith(suffix)
    }


def verify(stage):
    world = world_of(stage.slot)
    bionics, mutations = world["bionics"], world["mutations"]
    modules = {m["id"]: m for m in stage.player["my_bionics"]}
    left_out = omitted(stage.report["bn_import"]["warnings"])
    check(
        set(bionics["installed"]) == set(modules) - left_out,
        f"{stage.name} modules: {sorted(set(modules) - set(bionics['installed']))}"
        f" left out: {sorted(left_out)}",
    )
    bn_on = {i for i, m in modules.items() if m["powered"] and i not in left_out}
    check(
        set(bionics["active"]) == bn_on,
        f"{stage.name} switches: BN only {sorted(bn_on - set(bionics['active']))},"
        f" CRT only {sorted(set(bionics['active']) - bn_on)}",
    )
    timers = bionics["devices"].get("timers", {})
    for name, left in timers.items():
        expected = modules[name]["charge"] if modules[name]["powered"] else 0
        check(left == expected, f"{stage.name} {name}: timer {left}, BN {expected}")
    for name in LONG_TIMERS:
        check(name in timers, f"{stage.name} lost the timer of {name}")
    traits = stage.player["mutations"]
    resumed = mutations.get("resumed", {})
    for name in TOGGLES:
        check(traits[name]["powered"], f"{stage.name} {name} is off in BN")
        check(name in mutations["powered"], f"{stage.name} {name} is off in CRT")
        check(
            resumed[name] == traits[name]["charge"] + 1,
            f"{stage.name} {name}: pays at {resumed[name]},"
            f" BN charge {traits[name]['charge']}",
        )
    return modules["bio_scent_mask"]["charge"]


def resume(run):
    # The scent mask of body_on reaches the timer that BN saved 12 turns later.
    report = run.play("continued", ["--load", "body_on"], "." * 12)
    check(report["elapsed_moves"] == 1200, "twelve turns")
