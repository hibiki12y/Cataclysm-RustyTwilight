"""A cowl whose filters are used up."""

from native_shared.common import check

STAGES = ("last", "primed", "empty", "layered", "ready", "spent")


def worn_filters(report):
    return [
        it for it in report["item_instances"] if it["equipped"] and "gas_mask" in it
    ]


def cowl_state(report):
    # Preserve both gas masks in native wear order, even if they share a type.
    return [
        (it["id"], it["tool_charges"], it["gas_mask"]) for it in worn_filters(report)
    ], report["environmental_protection"]


def native_cowl(stage, report, player):
    """An empty cowl keeps its base resistance once the override expires."""
    filters = []
    mouth = eyes = 0
    for item in player["worn"]:
        kind = item["typeid"]
        if kind not in ("helmet_scavenger", "mask_filter", "mask_gas"):
            continue
        variables = item.get("item_vars", {})
        active = item.get("active", False)
        absorbed = int(variables.get("gas_absorbed", 0))
        filters.append(
            (kind, item.get("charges", 0), dict(active=active, absorbed=absorbed))
        )
        resistance = int(variables.get("overwrite_env_resist", 0)) or 1
        mouth += resistance
        if kind != "mask_filter":
            eyes += resistance
    check(
        cowl_state(report) == (filters, dict(mouth=mouth, eyes=eyes)),
        f"{stage} cowl protection or individual filter state",
    )


def continue_cowl(play, initial):
    """Spend the activation charge, then cross each filter's threshold after a reload."""
    for source, target in (("last", "primed"), ("layered", "ready")):
        (cowl,) = (
            it for it in worn_filters(initial[source]) if it["id"] == "helmet_scavenger"
        )
        ready = play("activated", ["--load", source], f";{cowl['instance']}a")
        check(
            ready["elapsed_moves"] == 0
            and cowl_state(ready) == cowl_state(initial[target]),
            f"{source} activation charge",
        )
    expired = play("expired", ["--load", "primed"], ".")
    check(
        expired["elapsed_moves"] == 100
        and cowl_state(expired) == cowl_state(initial["empty"]),
        "cowl expiry in clean air",
    )
    partial = play("partial", ["--load", "ready"], "." * 6)
    check(
        [it["gas_mask"]["absorbed"] for it in worn_filters(partial)] == [90] * 4,
        "each worn filter must absorb the full haze",
    )
    split = play("split", ["--load", "partial"], ".")
    direct = play("direct", ["--load", "ready"], "." * 7)
    check(
        split == direct
        and split["elapsed_moves"] == 700
        and cowl_state(split) == cowl_state(initial["spent"]),
        "layered filter charges across a reload",
    )


def verify(stage):
    native_cowl(stage.name, stage.report, stage.player)


def resume(run):
    continue_cowl(run.play, run.initial)
