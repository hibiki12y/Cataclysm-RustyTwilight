"""A cat in a carrier, from the catch to its home."""

import json

from native_shared.animals import native_animals
from native_shared.common import check, unpack
from native_shared.items import check_supplies
from native_shared.journeys import journey_keeper

STAGES = ("nearby", "caught", "home")
# The cat with full health evades the first roll and is caught on the second one.
SEED = "21"


def carrier_reference(raw, initial):
    """Compare BN's cage payload before and after the trip, then the released animal."""
    evidence = {}
    for stage in (
        "nearby",
        "escaped",
        "caught",
        "home",
        "blocked",
        "released",
        "reported",
    ):
        (save,) = (raw / stage).glob("*.sav")
        data = unpack(save.read_bytes())
        player = data["player"]
        (cage,) = [i for i in player["inv"] if i["typeid"] == "chicken_cage"]
        variables = cage.get("item_vars", {})
        uid = journey_keeper(initial)["quest"]["native_uid"]
        live = [m for m in data["active_monsters"] if m["mission_id"] == uid]
        check(
            player["active_missions"] == ([] if stage == "reported" else [uid])
            and player["completed_missions"] == ([uid] if stage == "reported" else [])
            and not player["failed_missions"]
            and not data["kill_tracker"]["kills"],
            f"{stage} native carrier journal",
        )
        check(
            player["moves"] == (0 if stage == "escaped" else 100),
            f"{stage} native cage cost",
        )
        if stage in ("nearby", "escaped"):
            check(
                not variables and len(live) == 6, f"{stage} empty cage and full litter"
            )
            evidence[stage] = {
                "at": player["abs_pos"],
                "count": len(live),
                "cats": live,
            }
            continue
        if stage in ("caught", "home", "blocked"):
            cat = json.loads(variables["contained_json"])
            check(
                cat["typeid"] == "mon_cat"
                and cat["mission_id"] == uid
                and cat["hp"] > 0
                and cat["pos_abs"] not in [m["pos_abs"] for m in live]
                and len(live) == (5 if stage == "caught" else 0),
                f"{stage} native cat is inside the cage",
            )
        else:
            (cat,) = live
            check(
                not {"contained_json", "contained_name", "weight"} & variables.keys()
                and all(
                    cat[k] == evidence["home"]["cat"][k]
                    for k in ("typeid", "hp", "mission_id", "friendly")
                )
                and sum(
                    i["typeid"] == "isherwood_herbal_remedies" for i in player["inv"]
                )
                == int(stage == "reported"),
                f"{stage} native cat release and reward",
            )
        evidence[stage] = {
            "cat": cat,
            "at": player["abs_pos"],
            "count": len(live),
            "weight": int(variables.get("weight", 250_000)),
        }
    check(
        evidence["nearby"]["cats"] == evidence["escaped"]["cats"]
        and evidence["nearby"]["at"]
        == evidence["escaped"]["at"]
        == evidence["caught"]["at"]
        and evidence["caught"]["cat"] in evidence["escaped"]["cats"]
        and evidence["caught"]["cat"]
        == evidence["home"]["cat"]
        == evidence["blocked"]["cat"],
        "caged cat changed in transit",
    )
    return evidence


def check_carrier(stage, result, evidence, slot, original, *, imported=False):
    """Check one mission cat is either held or released, including after BN import."""
    ref = evidence[stage]
    cat = evidence["caught"]["cat"]
    uid = cat["mission_id"]
    held = stage in ("caught", "home", "blocked")
    game = json.loads(slot.read_bytes())["game"]
    (cage,) = [i for i in result["item_instances"] if i["id"] == "chicken_cage"]
    cats = [m for m in result["monsters"] if m["id"] == "mon_cat"]
    check(cage["weight_mg"] == ref.get("weight", 250_000), f"{stage} cage weight")
    trips = game["state"]["world"]["community"].get("cat_trips", {})
    if not imported and stage in ("escaped", "caught", "blocked", "released"):
        x, y = result["player"]
        ax, ay, _ = ref["at"]
        target = journey_keeper(result)["position"] if stage == "blocked" else None
        if target is None:
            tx, ty, _ = (ref["cat"] if stage == "released" else cat)["pos_abs"]
            target = {"x": x + tx - ax, "y": y + ty - ay}
        check(
            result["cat_report"]
            == {
                "outcome": "captured" if stage == "caught" else stage,
                "uid": uid,
                "cage": cage["instance"],
                "at": target,
                "one_in": 10 if stage in ("escaped", "caught") else None,
                "moves": 100 if stage == "escaped" else 0,
            },
            f"{stage} capture odds, action cost or selected target",
        )
    if stage == "escaped":
        check(
            str(uid) not in trips
            and not cage.get("caged_cat")
            and len(cats) == ref["count"]
            # The litter wanders on, so no cat may be left within reach.
            and result.get("field_target", {}).get("action", "capture") == "capture"
            and result["bn_import"]["current_position"] == ref["at"]
            and check_supplies(result, {"chicken_cage": 1}, carried=True) == original,
            "escape must leave the full litter and the original empty cage",
        )
        return
    trip = trips[str(uid)]
    marker = {"id": cat["typeid"], "native_uid": uid, "hp": cat["hp"]}
    check(
        trip["cage"] == cage["instance"]
        and trip["origin"] == cat["pos_abs"]
        and trip["hp"] == cat["hp"]
        and (trip["released"] is None) == held
        and cage.get("caged_cat") == (marker if held else None)
        and len(cats) == ref["count"]
        and result["bn_import"]["current_position"] == ref["at"]
        and check_supplies(result, {"chicken_cage": 1}, carried=True) == original,
        f"{stage} cat identity, cage or location",
    )
    if imported:
        journal = result["bn_import"]["missions"]
        (owner,) = game["compatibility"]["imported"]["caged_animals"]
        occupant = owner["cat"]
        check(
            occupant["hp"] == cat["hp"]
            and occupant["state"]["mission"] == [uid, cat["pos_abs"]]
            and occupant["state"]["kind"] == cat["typeid"]
            and journal["avatar"]["active_missions"] == [uid]
            and journey_keeper(result)["quest"]["native_uid"] == uid
            and journal["records"][str(uid)]["read_only"] is None,
            f"{stage} imported live cat and playable mission",
        )
    if stage in ("home", "blocked"):
        check(
            result["field_target"]["action"] == "release"
            and result["field_target"]["native_uid"] == uid
            and journey_keeper(result)["quest"]["status"] == "active",
            "return before opening the cage",
        )
    if not held:
        (released,) = cats
        px, py = result["player"]
        x, y, z = ref["at"]
        rx, ry = released["position"]
        tx, ty, tz = ref["cat"]["pos_abs"]
        # BN captures reported immediately after release with no world turn;
        # CRT advances 100 moves while talking, so the skittish cat may flee.
        on_square = [x + rx - px, y + ry - py, z] == [tx, ty, tz]
        fled_away = (
            stage == "reported"
            and z == tz
            and released["attitude"] == "flee"
            and abs(rx - px) + abs(ry - py) > abs(tx - x) + abs(ty - y)
        )
        check(
            released["hp"] == cat["hp"] and (on_square or fled_away),
            f"{stage} released cat HP and chosen square",
        )


def continue_carrier(play, initial, evidence, folder):
    """Continue from the cabin, a filled cage or a save at the keeper's door."""
    check(
        initial["nearby"]["field_target"]["action"] == "capture",
        "missing cat beside the empty cage",
    )
    x, y, _ = evidence["caught"]["at"]
    hx, hy, _ = evidence["home"]["at"]
    walk = "k" * (y - hy) + "h" * (x - hx)
    # Cancel the preview, try the occupied west square, then place the cat to the east.
    steps = {
        "escaped": '"e.',
        "caught": '"e.',
        "home": walk,
        "blocked": '"el""eh.',
        "released": '"el.',
        "reported": '"c.',
    }
    costs = {"escaped": 100, "home": 100 * len(walk), "reported": 100}
    for origin, report in initial.items():
        original = check_supplies(report, {"chicken_cage": 1}, carried=True)
        current = origin
        if origin != "nearby":
            check_carrier(
                origin, report, evidence, folder / origin, original, imported=True
            )
        offset = 0 if origin == "nearby" else list(steps).index(origin) + 1
        tail = list(steps.items())[offset:]
        if origin == "nearby":
            # The litter wanders on after the escape, so this journey ends
            # there. The save with the caught cat starts the next one.
            del tail[1:]
        for stage, keys in tail:
            destination = f"cat-{origin}-{stage}"
            result = play(destination, ["--load", current], keys)
            check(
                result["elapsed_moves"] - report["elapsed_moves"]
                == costs.get(stage, 0),
                f"{origin} to {stage} cage action time",
            )
            check_carrier(stage, result, evidence, folder / destination, original)
            report = result
            current = destination
        if tail[-1][0] == "reported":
            check_supplies(result, {"isherwood_herbal_remedies": 1}, carried=False)
            check(
                result["community_report"]["completed"] == "MISSION_ISHERWOOD_CLAIRE_3",
                f"{origin} did not end the job",
            )
        check(
            play("carrier-restored", ["--load", current], "") == result
            and play("nonstop", ["--load", origin], "".join(keys for _, keys in tail))
            == result
            and (folder / "nonstop").read_bytes() == (folder / current).read_bytes(),
            f"carrier journey and uninterrupted report differ from {origin}",
        )


def verify(stage):
    if stage.name != "nearby":
        return None
    native_animals(
        "cats",
        stage.name,
        stage.report,
        stage.source,
        stage.people,
        stage.world,
        stage.slot,
    )
    return carrier_reference(stage.raw, stage.report)


def resume(run):
    continue_carrier(run.play, run.initial, run.expected["nearby"], run.folder)
