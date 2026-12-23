"""Batteries that share a cable."""

from native_shared.common import check

STAGES = ("isolated", "cycle", "draw", "separated", "detached")


def native_cables(stage, report, cells):
    """Derive both ends of each cable from BN mounts, then sum each connected set."""
    fleet = {}
    for cell in cells:
        x, y, z = cell["coordinates"]
        for car in cell.get("vehicles", []):
            if car["name"].startswith("Cable "):
                origin = (x * 12 + car["posx"], y * 12 + car["posy"], z)
                fleet[origin] = car
    check(len(fleet) == len(report["vehicles"]) == 4, f"{stage} fleet")
    ox, oy, z = report["bn_import"]["world"]["origin"]
    by_id = {v["id"]: v for v in report["vehicles"]}
    origins = {
        n: (ox + v["origin"]["x"], oy + v["origin"]["y"], z) for n, v in by_id.items()
    }
    ends = set()
    local = {}
    for origin, car in fleet.items():
        (battery,) = (p["base"] for p in car["parts"] if p["id"] == "storage_battery")
        local[origin] = 1000 * sum(
            i["charges"]
            for i in battery.get("contents", {}).get("items", [])
            if i["typeid"] == "battery"
        )
        for part in car["parts"]:
            if not part["id"].startswith("jumper_cable"):
                continue
            remote = tuple(part["target_second_" + a] for a in "xyz")
            target = tuple(
                part["target_first_" + a] - remote[i] for i, a in enumerate("xy")
            )
            mount = (part["mount_dx"], part["mount_dy"])
            ends.add((origin, mount, remote, target, part["id"]))
    actual = set()
    for link in report["vehicle_cables"]:
        for a, b in [("a", "b"), ("b", "a")]:
            actual.add(
                (
                    origins[link[a]],
                    tuple(link["mount_" + a]),
                    origins[link[b]],
                    tuple(link["mount_" + b]),
                    link["cable"],
                )
            )
    check(
        actual == ends and len(ends) == 2 * len(report["vehicle_cables"]),
        f"{stage} mounts",
    )
    for n, car in by_id.items():
        start = origins[n]
        region = {start}
        todo = [start]
        while todo:
            at = todo.pop()
            for here, _, other, _, _ in ends:
                if here == at and other not in region:
                    region.add(other)
                    todo.append(other)
        check(
            car["identity"]["name"] == fleet[start]["name"]
            and car["battery_j"] == local[start]
            and car["network_charge_j"] == sum(local[p] for p in region),
            f"{stage} battery {n}",
        )


def more_maps(names):
    """The northern pair is across the y=2400 submap boundary."""
    return ["maps/3.3.0/100.99.0.map"]


def verify(stage):
    native_cables(stage.name, stage.report, stage.cells)
