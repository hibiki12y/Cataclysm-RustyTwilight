"""General animal carriers imported from hand, bag, and ground."""

import json

from native_shared.common import check

STAGES = ("carried", "released")
GFX = True


def _walk_items(node, found):
    if isinstance(node, dict):
        if "typeid" in node and "contained_json" in node.get("item_vars", {}):
            found[node["typeid"]] = json.loads(node["item_vars"]["contained_json"])
        contents = node.get("contents")
        if isinstance(contents, dict):
            contents = contents.get("items", [])
        if isinstance(contents, list):
            for child in contents:
                _walk_items(child, found)
    elif isinstance(node, list):
        for child in node:
            _walk_items(child, found)


def _carriers_in_source(source, cells):
    player = source["player"]
    found = {}
    _walk_items(player.get("weapon"), found)
    _walk_items(player.get("worn"), found)
    _walk_items(player.get("inv"), found)
    for sm in cells:
        row = sm.get("items", [])
        for i in range(0, len(row), 3):
            _walk_items(row[i + 2], found)
    return found


def verify(stage):
    report = stage.report
    game = json.loads(stage.slot.read_bytes())["game"]
    imported = game["compatibility"]["imported"]
    if stage.name == "carried":
        expected = _carriers_in_source(stage.source, stage.cells)
        check(
            set(expected) == {"petpack", "chicken_cage", "pet_carrier"},
            f"expected 3 occupied BN carriers, got {sorted(expected)}",
        )
        carried_saved = imported.get("carried_animals", [])
        check(
            len(carried_saved) == 3,
            f"expected 3 carried_animals in normalized save, got {len(carried_saved)}",
        )
        saved_names = sorted(
            entry["animal"]["state"]["name"] for entry in carried_saved
        )
        expected_names = sorted(m["unique_name"] for m in expected.values())
        check(
            saved_names == expected_names,
            f"saved carrier names mismatch: {saved_names} != {expected_names}",
        )
        # Outer carriers report `contains` directly in item_instances.
        by_type = {
            row["id"]: row
            for row in report["item_instances"]
            if row["id"] in ("petpack", "pet_carrier")
        }
        for item_id in ("petpack", "pet_carrier"):
            mon = expected[item_id]
            check(
                by_type[item_id]["contains"]["id"] == mon["typeid"]
                and by_type[item_id]["contains"]["hp"] == mon["hp"],
                f"{item_id} contains mismatch: {by_type[item_id].get('contains')}",
            )
        # All 3 live occupants (including nested chicken_cage) are in zones[].contained.
        state_carriers = [
            entry
            for zone in game["state"]["world"]["zones"]
            for entry in zone.get("contained", [])
        ]
        check(
            len(state_carriers) == 3,
            f"expected 3 live carriers in checkpoint, got {len(state_carriers)}",
        )
        actual_kind_hp = sorted(
            (entry["actor"]["kind"]["id"], entry["actor"]["hp"])
            for entry in state_carriers
        )
        expected_kind_hp = sorted(
            (m["typeid"], m["hp"]) for m in expected.values()
        )
        check(
            actual_kind_hp == expected_kind_hp,
            f"carrier occupant state mismatch: {actual_kind_hp} != {expected_kind_hp}",
        )
        check(
            not report["monsters"],
            f"no monsters should be loose in carried stage, got {len(report['monsters'])}",
        )
    else:
        check(
            not imported.get("carried_animals"),
            "released save must omit carried_animals",
        )
        check(
            not any(
                zone.get("contained") for zone in game["state"]["world"]["zones"]
            ),
            "released save must have no occupied carriers",
        )
        by_name = {m["name"]: m for m in report["monsters"] if m.get("name")}
        bn_by_name = {
            m["unique_name"]: m
            for m in stage.source["active_monsters"]
            if m.get("unique_name")
        }
        check(
            set(by_name) == set(bn_by_name) == {"Nugget", "Whiskers", "Clover"},
            f"released monsters mismatch: {sorted(by_name)} vs {sorted(bn_by_name)}",
        )
        for name, bn in bn_by_name.items():
            crt = by_name[name]
            check(
                crt["id"] == bn["typeid"] and crt["hp"] == bn["hp"],
                f"{name} mismatch: {crt} vs {bn}",
            )
