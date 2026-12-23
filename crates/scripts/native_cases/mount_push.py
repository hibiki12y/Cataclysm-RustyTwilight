"""A rider pushes past an animal."""

from native_shared.common import check

STAGES = ("aligned", "past", "offset", "declined")


def native_mount_push(stage, report, source):
    """BN prompts at offset stairs but moves automatically on an aligned pair."""
    rider = source["player"]
    dog, enemy = source["active_monsters"]
    (mount,) = [m for m in report["monsters"] if m.get("ridden", False)]
    stairs = report["stairs"]
    check(
        rider["abs_pos"] == dog["pos_abs"] == report["bn_import"]["current_position"]
        and rider["moves"] == (80 if stage == "past" else 100)
        and rider["mounted_creature"] == 0
        and rider["id"] == dog["mounted_player_id"]
        and mount["position"] == report["player"]
        and mount["name"] == dog["unique_name"]
        and mount["id"] == dog["typeid"] == "mon_dog"
        and mount["hp"] == dog["hp"]
        and enemy["typeid"] == "mon_zombie"
        and "confirm" not in stairs,
        f"{stage} rider and occupied landing",
    )
    if stage == "past":
        (blocker,) = [m for m in report["monsters"] if not m.get("ridden", False)]
        check(
            blocker["id"] == enemy["typeid"]
            and blocker["hp"] == enemy["hp"]
            and blocker["position"] == [report["player"][0] - 1, report["player"][1]]
            and enemy["pos_abs"] == [2407, 2406, 1]
            and dog["pos_abs"] == [2408, 2406, 1],
            "aligned crossing moved the blocker",
        )
        return
    direct = stage == "aligned"
    x, y, z = enemy["pos_abs"]
    plan = dict(
        blocker=enemy["typeid"],
        landing=[x, y, z],
        to=[x + 1, y, z],
        moves=20,
        elapsed_moves=14,
    )
    plan["from"] = rider["abs_pos"]
    check(
        stairs["up"] == direct
        and not stairs["down"]
        and stairs.get("mounted_moves") == (20 if direct else None)
        and stairs.get("bypass", {}) == ({"up": plan} if direct else {})
        and stairs.get("push", {}) == ({} if direct else {"up": plan}),
        f"{stage} stair layout, landing or move cost",
    )


def continue_mount_push(play, initial, folder):
    """Only the offset prompt needs consent, and a reload must forget it."""
    prompt = play("prompt", ["--load", "offset"], "]")
    check(
        prompt["stairs"].get("confirm") == "up"
        and prompt["elapsed_moves"] == 0
        and play("forgotten", ["--load", "prompt"], "") == initial["offset"],
        "stair prompt changed the world or survived a reload",
    )
    refused = play("refused", ["--load", "offset"], "]n")
    check(
        refused == initial["offset"]
        and refused["stairs"] == initial["declined"]["stairs"]
        and (folder / "refused").read_bytes() == (folder / "offset").read_bytes(),
        "declining a stair push changed the save",
    )
    for start, key, field in (("aligned", "]", "bypass"), ("offset", "]y", "push")):
        after = play("crossed", ["--load", start], key)
        plan = initial[start]["stairs"][field]["up"]
        expected = initial["past"]
        (dog,) = [m for m in after["monsters"] if m.get("ridden", False)]
        (enemy,) = [m for m in after["monsters"] if not m.get("ridden", False)]
        check(
            after["bn_import"]["current_position"] == plan["to"]
            and after["elapsed_moves"] == plan["elapsed_moves"]
            and after["movement"]["mount"] == expected["movement"]["mount"]
            and dog["position"] == after["player"]
            and enemy["position"] == [dog["position"][0] - 1, dog["position"][1]]
            and enemy["id"] == plan["blocker"]
            and enemy["hp"] == 80
            and "confirm" not in after["stairs"]
            and play("crossed-again", ["--load", "crossed"], "") == after
            and (folder / "crossed-again").read_bytes()
            == (folder / "crossed").read_bytes(),
            f"{start} rider, enemy or move cost after pushing past",
        )


def verify(stage):
    native_mount_push(stage.name, stage.report, stage.source)


def resume(run):
    continue_mount_push(run.play, run.initial, run.folder)
