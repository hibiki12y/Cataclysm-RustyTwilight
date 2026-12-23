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


def spent(before, after):
    return before["powers"]["power_j"] - after["powers"]["power_j"]


def seconds(report):
    return report["elapsed_moves"] // 100


def resume(run):
    def after(source, keys):
        return run.play("continued", ["--load", source], keys)

    # BN takes nothing in the first second, then 10 J each second, and 10
    # radiation on the full ten minutes. Sickness can make a wait longer.
    before = run.initial["radscrubber_on"]
    scrubbed = after("radscrubber_on", "." * 600)
    check(
        before["exposure"]["radiation"] - scrubbed["exposure"]["radiation"] == 10
        and spent(before, scrubbed) == 10 * (seconds(scrubbed) - 1),
        "radiation scrubbing",
    )
    # BN measured 35995 J in 7200 seconds of the leukocyte breeder.
    bred = after("leukocyte_on", "." * 7200)
    check(
        spent(run.initial["leukocyte_on"], bred) == 5 * (seconds(bred) - 1),
        "leukocyte breeder power",
    )
    filtered = after("filter_before", RUN_FIRST)
    check(
        spent(run.initial["filter_before"], filtered) == 600
        and filtered["elapsed_moves"] == 100,
        "blood filter cost",
    )
    # One turn passed, so BN's comedown from the adrenaline has started.
    left = effect_ids(filtered)
    check(
        left == effect_ids(run.initial["filter_next_turn"]),
        f"filtered effects: {left}",
    )


def effect_ids(report):
    tactics = report.get("tactics", {})
    return sorted(e["id"] for e in tactics.get("native_modifiers", []))
