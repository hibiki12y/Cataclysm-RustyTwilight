"""An unfinished pot helmet: running, stopped, saved again, finished and carried."""

import json

from native_shared.common import check
from native_shared.items import floor_items

STAGES = (
    "crafting_running",
    "crafting_queued",
    "crafting_queued_again",
    "crafting_done",
    "crafting_carried",
)
GFX = True
RUNNING = ("crafting_running", "crafting_carried")


def bn_crafts(source, cells):
    player = source["player"]
    held = player.get("inv", []) + player.get("worn", [])
    held += [player["weapon"]] if player.get("weapon") else []
    lying = [item for item, _, _ in floor_items(source, cells)]
    return [item for item in held + lying if item["typeid"] == "craft"]


def works(slot):
    """Every unfinished item of the CRT world, from the checkpoint."""

    def walk(node):
        if isinstance(node, dict):
            if {"recipe", "batch", "counter", "needed", "parts"} <= node.keys():
                yield node
            else:
                for value in node.values():
                    yield from walk(value)
        elif isinstance(node, list):
            for value in node:
                yield from walk(value)

    return list(walk(json.loads(slot.read_bytes())["game"]["state"]["world"]))


def amounts(report):
    kinds = [item["id"] for item in report["item_instances"]]
    return [kinds.count(kind) for kind in ("craft", "pot_helmet", "rag", "pot")]


def native_crafting(stage, report, source, cells, slot):
    crafts = bn_crafts(source, cells)
    warnings = report["bn_import"]["warnings"]
    check(
        not any("crafting" in text or "ingredient" in text for text in warnings),
        f"{stage} warnings {warnings}",
    )
    job = report["current_craft"]
    if stage == "crafting_done":
        check(
            not crafts and job is None and not works(slot), f"{stage} work {job}"
        )
        check(amounts(report) == [0, 1, 0, 0], f"{stage} product {amounts(report)}")
        return
    (craft,) = crafts
    data, counter = craft["craft_data"], craft["item_counter"]
    if stage in RUNNING:
        # BN keeps whole moves in the activity and ten-millionths in the item.
        done = counter * 12000 // 1000
        check(
            job is not None
            and job["recipe"] == data["making"]
            and (job["total"], job["worked"]) == (12000, 0)
            and job["adjustment"] == done // 100
            and source["player"]["activity"]["targets"] == [craft["id"]],
            f"{stage} job {job}",
        )
        check(amounts(report) == [0, 0, 0, 0], f"{stage} items {amounts(report)}")
        return
    (work,) = works(slot)
    needed = {used["type"]: used["count"] for used in data["comps_used"]}
    parts = [(part["typeid"], part.get("charges")) for part in craft["components"]]
    check(
        job is None
        and (work["recipe"], work["batch"], work["counter"])
        == (data["making"], craft["charges"], counter)
        and work["needed"] == needed
        and [(part["id"], part.get("charges")) for part in work["parts"]] == parts
        and work.get("prepaid") is True
        and "failure" not in work
        and amounts(report) == [1, 0, 0, 0],
        f"{stage} work {work} {craft}",
    )


def finish_crafting(play, initial):
    """Go on without BN: one helmet and nothing left of the ingredients."""
    for stage in STAGES:
        if stage == "crafting_done":
            continue
        start, report = stage, initial[stage]
        if report["current_craft"] is None:
            (item,) = (i for i in report["item_instances"] if i["id"] == "craft")
            keys = f"{{unfinished-craft:{item['instance']}:.}}"
        else:
            keys = "&>"
        report = play(f"{stage}-done", ["--load", start], keys)
        check(
            report["current_craft"] is None and amounts(report) == [0, 1, 0, 0],
            f"{stage} finish {report['current_craft']} {amounts(report)}",
        )


def verify(stage):
    native_crafting(stage.name, stage.report, stage.source, stage.cells, stage.slot)


def resume(run):
    finish_crafting(run.play, run.initial)
