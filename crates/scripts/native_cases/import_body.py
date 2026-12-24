"""The charge timers, the shield and the switched on mutations of a survivor."""

import json

from native_shared.common import check

STAGES = ("body_on", "body_3", "body_12", "body_110")

# Devices whose timer counts more than one turn.
LONG_TIMERS = ("bio_scent_mask",)
TOGGLES = ("BIOLUM1", "WEB_WEAVER")


# BN installed these without a slot limit. CRT always has one, so the copy that
# it reads keeps the storage and these devices.
KEPT = (
    "bio_power_storage_mkII",
    "bio_scent_mask",
    "bio_night_vision",
    "bio_ground_sonar",
    "bio_uncanny_dodge",
    "bio_ads",
    "bio_shotgun",
)


def prepare(stage, avatar):
    header, body = avatar.read_text("utf-8").split("\n", 1)
    save = json.loads(body)
    player = save["player"]
    player["my_bionics"] = [m for m in player["my_bionics"] if m["id"] in KEPT]
    avatar.write_text(f"{header}\n{json.dumps(save)}", "utf-8")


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
    # The web of the survivor slows the first three waits.
    report = run.play("continued", ["--load", "body_on"], "." * 11)
    check(report["elapsed_moves"] // 100 == 12, "twelve turns")
