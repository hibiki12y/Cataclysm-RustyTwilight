"""A dog on a leash that is tied, held and led."""

import json

from native_shared.common import check
from native_shared.items import check_supplies
from native_shared.pets import leash_state, stair_dogs

LEASH_ROPES = ("rope_6", "rope_6_plastic", "rope_30")
STAGES = (
    "before",
    "leashed",
    "tied",
    "untied",
    "leading",
    "held",
    "stopped",
    "returned",
    "first",
    "dead",
)
GFX = True


def leash_pack(report):
    return {kind: report["inventory"].get(kind, 0) for kind in LEASH_ROPES}


def native_leash(stage, report, source, cells, slot):
    """Compare the dog, the selected rope and the player's remaining real items."""
    pack = [it["typeid"] for it in source["player"]["inv"]]
    check(
        leash_pack(report) == {kind: pack.count(kind) for kind in LEASH_ROPES},
        f"{stage} remaining ropes",
    )
    if stage == "dead":
        (pile,) = [cell["items"] for cell in cells if cell.get("items")]
        x, y, items = pile
        (rope,) = [it for it in items if it["typeid"] == "rope_6"]
        (body,) = [it for it in items if it.get("corpse") == "mon_dog"]
        (drop,) = [it for it in report["item_instances"] if it["id"] == rope["typeid"]]
        (corpse,) = [
            it for it in report["item_instances"] if it["id"] == body["typeid"]
        ]
        px, py = report["player"]
        check(
            not source["active_monsters"]
            and not stair_dogs(report)
            and [x, y] == [7, 6]
            and body["name"] == "Cedar"
            and drop["position"] == corpse["position"] == [px + 1, py]
            and drop["count"] == 1,
            "dead dog's original rope",
        )
        return
    (original,) = source["active_monsters"]
    (dog,) = stair_dogs(report)
    x, y = report["player"]
    effects = original["effects"]
    rope = original.get("tied_item")
    check(
        dog["name"] == original["unique_name"] == "Cedar"
        and dog["position"] == [x + 1, y]
        and dog["hp"] == original["hp"]
        and "pet" in effects
        and dog["leash"]
        == {
            "leashed": "leashed" in effects,
            "tied": "tied" in effects,
            "leading": "led_by_leash" in effects,
            "native_rope": rope is not None,
            "rope": None,
        },
        f"{stage} pet menu and orders",
    )
    imported = json.loads(slot.read_bytes())["game"]["compatibility"]["imported"]
    (row,) = [
        m for m in imported["nearby"]["actors"]["states"] if m["kind"] == "mon_dog"
    ]
    index = row.get("tied_index")
    check(
        (row["items"][index]["id"] if index is not None else None)
        == (rope["typeid"] if rope else None),
        f"{stage} original rope slot",
    )


def continue_leash(play, initial, folder):
    """Resume each command. Compare equipment from BN with the same rope fitted in CRT."""
    ropes = dict.fromkeys(LEASH_ROPES, 1)
    ids = dict(check_supplies(initial["before"], ropes, carried=True))
    previous = "before"
    commands = ""
    for stage, action in (
        ("leashed", "]j"),
        ("tied", "k"),
        ("untied", "k"),
        ("retied", "k"),
        ("leading", "e"),
        ("held", "k"),
        ("freed", "k"),
        ("stopped", "e"),
        ("returned", "j"),
    ):
        target = {"retied": "tied", "freed": "leading"}.get(stage, stage)
        slot = "played-" + stage
        keys = "_6" + action
        commands += keys
        after = play(slot, ["--load", previous], keys)
        previous = slot
        state = leash_state(initial[target])
        check(
            after["elapsed_moves"] == 0
            and leash_pack(after) == leash_pack(initial[target])
            and leash_state(after)
            == {
                **state,
                "native_rope": False,
                "rope": ids["rope_6_plastic"] if state["native_rope"] else None,
            },
            f"{stage} resumed pet interaction",
        )
    check(
        dict(check_supplies(after, ropes, carried=True)) == ids
        and play("nonstop", ["--load", "before"], commands) == after
        and (folder / previous).read_bytes() == (folder / "nonstop").read_bytes(),
        "leash identity and uninterrupted play",
    )
    for stage in ("first", "leashed"):
        detached = play("detached", ["--load", stage], "_6j")
        check(
            detached["elapsed_moves"] == 0
            and leash_state(detached) == leash_state(initial["returned"])
            and len(check_supplies(detached, ropes, carried=True)) == 3,
            f"{stage} return selected native rope",
        )


def verify(stage):
    native_leash(stage.name, stage.report, stage.source, stage.cells, stage.slot)


def resume(run):
    continue_leash(run.play, run.initial, run.folder)
