"""Item variables and the recipes on digital readers."""

import json

from native_shared.common import check

STAGES = ("plain", "devices", "legacy")
GFX = True


def rows(value):
    """Every object that the checkpoint keeps, with its state."""
    if isinstance(value, dict):
        if "kind" in value and "id" in value:
            yield value
        for child in value.values():
            yield from rows(child)
    elif isinstance(value, list):
        for child in value:
            yield from rows(child)


def carried(player):
    """The items of the survivor that carry variables of their own."""
    items = player.get("inv", []) + player.get("worn", [])
    if "weapon" in player:
        items.append(player["weapon"])
    return [item for item in items if item.get("item_vars")]


def listed(device):
    """What the files of a BN device offer."""
    found = {}
    for file in device.get("contents", {}).get("items", []):
        text = file.get("item_vars", {}).get("DIGITAL_RECIPES")
        for entry in json.loads(text or "[]"):
            level = entry["skill_level"]
            found[entry["id"]] = min(found.get(entry["id"], level), level)
    return found


def native_item_vars(stage, slot, source):
    """Match every text of the named, noted and probed items, and each list."""
    world = json.loads(slot.read_bytes())["game"]["state"]["world"]
    states = {}
    for row in rows(world["inventory"]):
        if "native" in row:
            states.setdefault(row["kind"], []).append(row["native"])
    seen = 0
    for item in carried(source["player"]):
        kind, raw = item["typeid"], item["item_vars"]
        kept = states.get(kind, [])
        # Only the variables that CRT has no rule for must be in the record.
        texts = {
            name: value
            for name, value in raw.items()
            if name.startswith(("item_label", "item_note", "crt_probe", "EIPC_RECIPES"))
        }
        if texts:
            seen += 1
            check(
                any(texts.items() <= state.get("vars", {}).items() for state in kept),
                f"{stage} {kind} variables",
            )
        if offered := listed(item):
            seen += 1
            check(
                any(state.get("recipes") == offered for state in kept),
                f"{stage} {kind} recipes",
            )
    expected = {"plain": 0, "devices": 5, "legacy": 6}[stage]
    check(seen == expected, f"{stage} number of compared records: {seen}")


def verify(stage):
    native_item_vars(stage.name, stage.slot, stage.source)


def resume(run):
    """Waiting and reloading change no record."""

    def inventory(name):
        game = json.loads((run.folder / name).read_bytes())["game"]
        return [row.get("native") for row in rows(game["state"]["world"]["inventory"])]

    for stage in run.initial:
        waited = run.play("waited", ["--load", stage], "..")
        check(
            waited["elapsed_moves"] > 0
            and inventory("waited") == inventory(stage)
            and run.play("again", ["--load", "waited"], "") == waited,
            f"{stage} item records after waiting and a reload",
        )
