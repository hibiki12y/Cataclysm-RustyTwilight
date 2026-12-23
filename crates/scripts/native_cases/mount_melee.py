"""A rider attacks, defends and falls."""

from native_shared.common import check

STAGES = (
    "foot",
    "foot_attack",
    "fresh",
    "mounted",
    "attacked",
    "defended",
    "fallen",
    "refreshed",
    "shared",
    "projectiles",
)


def native_mount_melee(stage, report, source):
    """Compare both sides of a turn boundary, including the saved rider bonus."""
    rider = source["player"]
    animals = {m["id"]: m for m in report["monsters"]}
    check(
        len(report["monsters"]) == len(source["active_monsters"]) == 2,
        f"{stage} duplicated or missing actor",
    )
    horse = animals["mon_horse"]
    ridden = "riding" in rider["effects"]
    x, y, _ = rider["abs_pos"]
    px, py = report["player"]
    for original in source["active_monsters"]:
        actor = animals[original["typeid"]]
        ax, ay, _ = original["pos_abs"]
        check(
            actor["hp"] == original["hp"]
            and actor["position"] == [px + ax - x, py + ay - y],
            f"{stage} {original['typeid']} injury or position",
        )
    parts = report["injuries"]["parts"]
    check(
        horse["ridden"] == ridden
        and (horse["position"] == report["player"]) == ridden
        and horse["name"] == "Willow"
        and report["survivor"]["stamina"] == rider["stamina"]
        and set(parts) == {"head", "torso", "arm_l", "arm_r", "leg_l", "leg_r"}
        and all(
            part["hp"] == rider["body"][name]["hp_cur"] for name, part in parts.items()
        ),
        f"{stage} rider, stamina or injury",
    )
    movement = report["movement"]
    current = -rider["dodge_bonus"]
    following = 4 if ridden else 0
    transition = (
        None if current == following else {"current": current, "next_turn": following}
    )
    check(
        movement.get("mount_dodge_change") == transition
        and ("mount" in movement) == ridden
        and (not ridden or movement["mount"]["dodge_penalty"] == current),
        f"{stage} cached dodge or next stat refresh",
    )
    if stage in ("shared", "projectiles"):
        damage = sum(p["max_hp"] - p["hp"] for p in parts.values())
        check(
            0 < damage < 16 and damage + 90 - horse["hp"] == 16,
            "direct horse hits lost or duplicated damage",
        )


def continue_mount_melee(play, initial, folder):
    """Rider and horse share a tile, but only the rider trades these attacks."""
    zombie = {"monster": "mon_zombie"}
    for stage, key, reference in (
        ("foot", "h", "foot_attack"),
        ("mounted", "l", "attacked"),
    ):
        before = initial[stage]
        cost = 56 if stage == "foot" else 19
        after = play("strike", ["--load", stage], key)
        first = after["combat_report"]["attacks"][0]
        check(
            first["attacker"] == "player"
            and first["defender"] == zombie
            and after["elapsed_moves"] == before["equipment"]["attack_cost"] == cost
            and before["survivor"]["stamina"] - after["survivor"]["stamina"]
            == before["equipment"]["stamina_cost"]
            == 50
            and after["survivor"]["stamina"]
            == initial[reference]["survivor"]["stamina"]
            and after["bn_import"]["current_position"]
            == before["bn_import"]["current_position"],
            f"{stage} rider attack, cost or position",
        )
        # A horse is fast enough to finish the strike before the zombie acts.
        defended = after
        if stage == "mounted":
            defended = play("defend", ["--load", "strike"], ".")
            check(
                defended == play("both", ["--load", stage], "l.")
                and (folder / "defend").read_bytes() == (folder / "both").read_bytes()
                and defended["elapsed_moves"] == 53,
                "mounted counterattack changed across a reload",
            )
        last = defended["combat_report"]["attacks"][-1]
        horse = next(m for m in defended["monsters"] if m["id"] == "mon_horse")
        check(
            last["attacker"] == zombie
            and last["defender"] == "player"
            and last["dodge_roll"] == (30 if stage == "foot" else 10)
            and defended["survivor"]["stamina"] == after["survivor"]["stamina"]
            and horse["hp"] == 90
            and horse["ridden"] == (stage == "mounted"),
            f"{stage} counterattack target, defense or stamina",
        )
    # The same counterattack before process_turn still uses the on-foot roll.
    early = play("early", ["--load", "fresh"], "l.")
    attack = early["combat_report"]["attacks"][-1]
    check(
        early["elapsed_moves"] == 53
        and attack["attacker"] == zombie
        and attack["defender"] == "player"
        and attack["dodge_roll"] == 30
        and early["movement"]["mount_dodge_change"] == {"current": 0, "next_turn": 4},
        "rider penalty changed before the first turn",
    )
    for start, expected, keys, elapsed in (
        ("fresh", "mounted", "...", 102),
        ("fallen", "refreshed", ".", 100),
    ):
        moved = play("turn", ["--load", start], keys)
        check(
            moved["elapsed_moves"] == elapsed
            and "mount_dodge_change" not in moved["movement"]
            and moved["movement"].get("mount", {}).get("dodge_penalty")
            == initial[expected]["movement"].get("mount", {}).get("dodge_penalty"),
            f"{start} dodge did not refresh on the new turn",
        )


def verify(stage):
    native_mount_melee(stage.name, stage.report, stage.source)


def resume(run):
    continue_mount_melee(run.play, run.initial, run.folder)
