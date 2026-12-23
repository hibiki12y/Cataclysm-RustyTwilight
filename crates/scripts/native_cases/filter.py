"""Gas masks and other covers against gas and haze."""

from native_shared.common import check

STAGES = ("idle", "eyelids", "hood", "both", "ready", "gas", "haze")


def worn_mask(report):
    (mask,) = (
        item
        for item in report["item_instances"]
        if item["id"] == "mask_gas" and item["equipped"]
    )
    return mask


def filter_state(report):
    mask = worn_mask(report)
    return mask["tool_charges"], mask["gas_mask"], report["environmental_protection"]


def native_filter(stage, report, player):
    """Derive the charge and the two protections from the BN outfit and mutations."""
    worn = {item["typeid"]: item for item in player["worn"]}
    mask = worn["mask_gas"]
    variables = mask.get("item_vars", {})
    active = mask.get("active", False)
    absorbed = int(variables.get("gas_absorbed", 0))
    mouth = int(variables.get("overwrite_env_resist", 1))
    eyes = mouth
    if "hood_fsurvivor" in worn:
        eyes += 10
    if "SEESLEEP" in player["mutations"]:
        eyes += 8
    check(
        filter_state(report)
        == (
            mask["charges"],
            {"active": active, "absorbed": absorbed},
            {"mouth": mouth, "eyes": eyes},
        ),
        f"{stage} filter or protection",
    )


def continue_filter(play, initial):
    """Prepare the hooded mask, then split both clouds just before a charge is spent."""
    instance = worn_mask(initial["hood"])["instance"]
    ready = play("equipped", ["--load", "hood"], f";{instance}a")
    check(
        ready["elapsed_moves"] == 0
        and filter_state(ready) == filter_state(initial["ready"]),
        "native filter preparation",
    )
    for source, target, seconds in (("ready", "gas", 6), ("gas", "haze", 1)):
        before = play("partial", ["--load", source], "." * seconds)
        check(
            worn_mask(before)["gas_mask"]["absorbed"] == 90,
            f"{source} partial charge",
        )
        split = play("split", ["--load", "partial"], "." * (12 - seconds))
        direct = play("direct", ["--load", source], "." * 12)
        check(
            split == direct
            and split["elapsed_moves"] == 1200
            and filter_state(split) == filter_state(initial[target]),
            f"{target} native gas absorption across a reload",
        )


def verify(stage):
    native_filter(stage.name, stage.report, stage.player)


def resume(run):
    continue_filter(run.play, run.initial)
