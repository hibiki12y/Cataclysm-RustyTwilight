"""A mount sees an enemy and refuses, falls or approaches."""

from native_shared.common import check
from native_shared.pets import pet_duration

STAGES = (
    "far",
    "limit",
    "refused",
    "hidden",
    "visible",
    "near",
    "fallen",
    "trained",
    "approached",
)


def native_mount_fear(stage, report, source):
    """Match the rider, horse and visible threat to BN before replaying any input."""
    rider = source["player"]
    original, enemy = source["active_monsters"]
    horse, foe = report["monsters"]
    movement = report["movement"]
    trained = stage in ("trained", "approached")
    riding = stage != "fallen"
    ox, oy, z = report["bn_import"]["world"]["origin"]

    def absolute(actor):
        x, y = actor["position"]
        return [ox + x, oy + y, z]

    check(
        horse["id"] == original["typeid"] == "mon_horse"
        and horse["name"] == original["unique_name"] == "Willow"
        and absolute(horse) == original["pos_abs"]
        and horse["hp"] == original["hp"]
        and horse["combat_mount"] == bool(original["monster_flags"]) == trained
        and horse["ridden"] == (rider.get("mounted_creature") == 0) == riding
        and (original["mounted_player_id"] == rider["id"]) == riding
        and foe["id"] == enemy["typeid"] == "mon_zombie"
        and absolute(foe) == enemy["pos_abs"]
        and foe["attitude"] == "attack"
        and foe["visible"] == (stage != "hidden"),
        f"{stage} mounted player and threat",
    )
    check(
        report["injuries"]["parts"]["leg_l"]["hp"] == rider["body"]["leg_l"]["hp_cur"]
        and report["injuries"]["pain"] == rider["pain"]
        and report["tactics"]["conditions"].get("downed", 0)
        == 100 * pet_duration(rider, "downed")
        and not movement["mount_refusal"]
        and "mount_fall" not in movement,
        f"{stage} imported fall injuries and effects",
    )
    if not riding:
        check(
            movement["mode"] == "walk"
            and "mount" not in movement
            and movement["posture"] == rider["move_mode"] == "prone"
            and pet_duration(original, "ai_waiting") == 5
            and rider["moves"] == -150
            and rider["pain"] == 6,
            "fallen rider still mounted or missing the fall penalty",
        )
        return
    refused = []
    if stage in ("limit", "refused", "visible"):
        refused = ["north_east", "east", "south_east"]
    elif stage == "near":
        # Walls leave only one possible step or landing.
        refused = ["east"]
    mount = movement["mount"]
    check(
        movement["mode"] == "ride"
        and horse["position"] == report["player"]
        and mount["speed"] == original["speed"] == 300
        and mount["training_level"] == original["training_level"] == int(trained)
        and mount["combat_mount"] == trained
        and mount["refused_directions"] == refused
        and mount["max_spook_chance"]
        == foe.get("mount_spook_chance", 0)
        == (5.9 if stage == "near" else 0),
        f"{stage} threat range, visibility and combat training",
    )


def continue_mount_fear(play, initial, folder):
    """Compare refused and successful steps with their native checkpoints."""
    stopped = play("stopped", ["--load", "limit"], "l")
    expected = initial["refused"]
    check(
        stopped["movement"]["mount_refusal"]
        and stopped["elapsed_moves"] == 7
        and stopped["player"] == expected["player"]
        and stopped["movement"]["mount"] == expected["movement"]["mount"],
        "the horse must spend 20 moves at speed 300 and refuse to approach",
    )
    x, y = stopped["player"]
    for stage, key, dx in (
        ("stopped", "h", -1),
        ("far", "l", 1),
        ("hidden", "l", 1),
        ("trained", "l", 1),
    ):
        moved = play(f"from-{stage}", ["--load", stage], key)
        check(
            moved["elapsed_moves"] == (19 if stage == "stopped" else 12)
            and moved["player"] == moved["monsters"][0]["position"] == [x + dx, y]
            and moved["monsters"][0]["ridden"]
            and not moved["movement"]["mount_refusal"],
            f"{stage} permitted mounted step",
        )
        if stage == "trained":
            check(
                moved["movement"]["mount"] == initial["approached"]["movement"]["mount"]
                and moved["bn_import"]["current_position"]
                == initial["approached"]["bn_import"]["current_position"],
                "trained horse did not reach the BN destination",
            )
    uninterrupted = play("continuous", ["--load", "limit"], "lh")
    check(
        (folder / "continuous").read_bytes() == (folder / "from-stopped").read_bytes()
        and uninterrupted["player"] == [x - 1, y],
        "saving after a refused step changed the retreat",
    )

    # The zombie closes in across open grass and stumbles on its way. Wait in
    # single steps for the fall, so that a checkpoint lies just before it.
    turns = 85
    before = play("before-fall", ["--load", "visible"], "." * turns)
    fallen = play("after-fall", ["--load", "before-fall"], ".")
    while "mount" in fallen["movement"] and turns < 120:
        turns += 1
        before = play("before-fall", ["--load", "before-fall"], ".")
        fallen = play("after-fall", ["--load", "before-fall"], ".")
    straight = play("whole-fall", ["--load", "visible"], "." * (turns + 1))
    fall = fallen["movement"]["mount_fall"]
    check(
        before["movement"]["mount"]["max_spook_chance"] > 0
        and fall["from"] == before["player"] == fallen["monsters"][0]["position"]
        and fall["to"] == fallen["player"] != before["player"]
        and fall["moves"] == 250
        and not fallen["monsters"][0]["ridden"]
        and "mount" not in fallen["movement"]
        and fallen == straight
        and (folder / "after-fall").read_bytes()
        == (folder / "whole-fall").read_bytes(),
        "mount, rider or fear rolls changed across a split replay",
    )


def verify(stage):
    native_mount_fear(stage.name, stage.report, stage.source)


def resume(run):
    continue_mount_fear(run.play, run.initial, run.folder)
