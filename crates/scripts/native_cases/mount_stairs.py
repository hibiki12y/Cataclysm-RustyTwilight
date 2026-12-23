"""Riders on stairs and ladders, with a horse, a dog and a bee."""

from native_shared.common import check

STAGES = (
    "horse",
    "horse_ladder",
    "dog",
    "climbed",
    "blocked",
    "returned",
    "dog_ladder",
    "bee",
    "flew",
    "landed",
)


def native_mount_stairs(stage, report, source):
    """Compare the mounted pair and distinguish a poor climber from a missing landing."""
    rider = source["player"]
    (pet,) = source["active_monsters"]
    (animal,) = report["monsters"]
    mount = report["movement"]["mount"]
    stairs = report["stairs"]
    reason = {"horse": "stairs", "horse_ladder": "ladder", "dog_ladder": "ladder"}.get(
        stage
    )
    allowed = reason is None and stage != "blocked"
    upper = stage in ("climbed", "blocked", "flew")
    check(
        rider["abs_pos"] == pet["pos_abs"] == report["bn_import"]["current_position"]
        and rider["moves"] == 100
        and rider["mounted_creature"] == 0
        and rider["id"] == pet["mounted_player_id"]
        and animal["position"] == report["player"]
        and animal["ridden"]
        and report["movement"]["mode"] == "ride"
        and animal["id"] == mount["id"] == pet["typeid"]
        and animal["name"] == pet["unique_name"]
        and animal["hp"] == mount["hp"] == pet["hp"]
        and mount["speed"] == pet["speed"],
        f"{stage} rider, mount and landing",
    )
    check(
        stairs["up"] == (allowed and not upper)
        and stairs["down"] == (allowed and upper)
        and stairs.get("mount_block", {}) == ({"up": reason} if reason else {})
        and stairs.get("mounted_moves") == (0 if allowed else None),
        f"{stage} accessible stairs and mount restrictions",
    )


def continue_mount_stairs(play, initial, folder):
    """Resume on the upper floor and compare the return journey with a single replay."""

    def landing(report, stage):
        reference = initial[stage]
        (pet,) = report["monsters"]
        check(
            report["elapsed_moves"] == 0
            and report["bn_import"]["current_position"]
            == reference["bn_import"]["current_position"]
            and report["movement"]["mount"] == reference["movement"]["mount"]
            and report["stairs"] == reference["stairs"]
            and pet["position"] == report["player"]
            and pet["name"] == reference["monsters"][0]["name"]
            and pet["ridden"],
            f"{stage} mounted passage changed position, identity or time",
        )

    for start, up, down in (("dog", "climbed", "returned"), ("bee", "flew", "landed")):
        summit = play("summit", ["--load", start], "]")
        landing(summit, up)
        back = play("back", ["--load", "summit"], "[")
        landing(back, down)
        check(
            play("both", ["--load", start], "][") == back
            and (folder / "back").read_bytes() == (folder / "both").read_bytes(),
            f"{start} mounted round trip diverged across a save",
        )
    # Replays stop at invalid moves. Check the reason and ensure that no
    # rejected move writes or replaces a save.
    for stage, step, reason in (
        ("horse", "]", "dismount before using these stairs"),
        ("horse_ladder", "]", "dismount before using this ladder"),
        ("dog_ladder", "]", "dismount before using this ladder"),
        ("blocked", "[", "no accessible stairs in that direction"),
    ):
        before = (folder / stage).read_bytes()
        try:
            play("denied", ["--load", stage], step)
        except RuntimeError as error:
            if reason not in str(error):
                raise
        else:
            raise RuntimeError(f"{stage} permitted a blocked mounted step")
        check(
            before == (folder / stage).read_bytes()
            and not (folder / "denied").exists(),
            f"{stage} rejected stair move changed a save",
        )


def verify(stage):
    native_mount_stairs(stage.name, stage.report, stage.source)


def resume(run):
    continue_mount_stairs(run.play, run.initial, run.folder)
