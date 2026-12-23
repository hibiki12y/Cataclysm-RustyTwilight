"""Implants that keep a survivor alive, and the faulty implants."""

import json

from native_shared.common import check

STORAGE = {
    "id": "bio_power_storage",
    "invlet": 32,
    "powered": False,
    "charge": 0,
    "ammo_loaded": "null",
    "ammo_count": 0,
    "bionic_tags": [],
}

STAGES = (
    "plain",
    "passive",
    "purifier_on",
    "radscrubber_on",
    "radscrubber_10min",
    "leukocyte_on",
    "leukocyte_2h",
    "filter_before",
    "filter_after",
    "filter_next_turn",
    "water_no_corpse",
    "water_corpse",
    "water_left_5",
    "fault_itchy",
    "fault_shakes",
    "fault_spasm",
    "fault_trip",
    "fault_glowy",
    "fault_dis_shock",
    "data_faults",
)
# The powers menu, its implant page, the first implant.
RUN_FIRST = "0b1."


def joules(player):
    number, unit = str(player["power_level"]).split()
    return int(number) * {"mJ": 0.001, "J": 1, "kJ": 1000, "MJ": 1000000}[unit]


def prepare(stage, avatar):
    """The BN test gives the survivor 200 kJ of capacity without a storage
    module, and CRT holds power only in modules. Add two of 100 kJ."""
    text = avatar.read_text("utf-8")
    header, body = text.split("\n", 1)
    save = json.loads(body)
    modules = save["player"].setdefault("my_bionics", [])
    modules.extend(dict(STORAGE) for _ in range(2))
    avatar.write_text(f"{header}\n{json.dumps(save)}", "utf-8")


def installed(report):
    return {m["id"]: m["active"] for m in report["powers"]["installed"]}


def verify(stage):
    powers = stage.report["powers"]
    bn = {m["id"]: m["powered"] for m in stage.player["my_bionics"]}
    check(installed(stage.report) == bn, f"{stage.name} implants and switches")
    check(powers["power_j"] == joules(stage.player), f"{stage.name} power")
    water = [
        body.get("water_left")
        for body in stage.report.get("tactics", {}).get("corpses", [])
        if body.get("water_left") is not None
    ]
    check(
        water == ([5] if stage.name == "water_left_5" else []),
        f"{stage.name} water left in a body: {water}",
    )


def resume(run):
    def after(source, keys):
        return run.play("continued", ["--load", source], keys)

    # BN measured 10 radiation and 5990 J in the 600 seconds after the switch.
    before = run.initial["radscrubber_on"]
    scrubbed = after("radscrubber_on", "." * 600)
    check(
        before["radiation"] - scrubbed["radiation"] == 10
        and before["powers"]["power_j"] - scrubbed["powers"]["power_j"] == 5990,
        "radiation scrubbing",
    )
    # And 35995 J in two hours of the leukocyte breeder.
    bred = after("leukocyte_on", "." * 7200)
    spent = run.initial["leukocyte_on"]["powers"]["power_j"] - bred["powers"]["power_j"]
    check(spent == 35995, f"leukocyte breeder power: {spent}")
    filtered = after("filter_before", RUN_FIRST)
    check(
        run.initial["filter_before"]["powers"]["power_j"] - filtered["powers"]["power_j"]
        == 600
        and filtered["elapsed_moves"] == 100,
        "blood filter cost",
    )
    for report, stage in ((filtered, "filter_after"),):
        left = effect_ids(report)
        check(left == effect_ids(run.initial[stage]), f"filtered effects: {left}")


def effect_ids(report):
    tactics = report.get("tactics", {})
    return sorted(e["id"] for e in tactics.get("native_modifiers", []))
