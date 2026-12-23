"""A light turret aims and fires."""

from native_shared.common import check
from native_shared.robots import light_turret, native_turret

STAGES = (
    "friendly_start",
    "friendly_aim",
    "friendly_ready",
    "friendly_fired",
    "hostile_start",
    "hostile_aim",
    "hostile_ready",
    "hostile_fired",
    "empty_aim",
    "screened",
    "screened_wait",
    "adjacent",
    "adjacent_fired",
)
GFX = True


def continue_turret(play, initial, say):
    """Run from every intermediate save, without the BN files or the RNG stream."""

    def player_hp(report):
        return sum(part["hp"] for part in report["injuries"]["parts"].values())

    def hulk(report):
        return next(m for m in report["monsters"] if m["id"] == "mon_zombie_hulk")

    def advance(begin, turns):
        result = play("after", ["--load", begin], "." * turns)
        check(result == play("again", ["--load", "after"], ""), f"{begin} shot resume")
        return result

    def state(report):
        turret = light_turret(report)
        return (
            turret["gun_attacks"],
            turret.get("move_debt_hundredths", 0),
            turret["robot_ammo"],
        )

    def shots(report):
        return (report["combat_report"] or {}).get("attacks", [])

    for side, rounds in (("friendly", 4), ("hostile", 1)):
        stages = [f"{side}_{phase}" for phase in ("start", "aim", "ready", "fired")]
        before = initial[stages[0]]
        for turn, begin in enumerate(stages[:-1]):
            for steps in range(1, 4 - turn):
                end = stages[turn + steps]
                reference = initial[end]
                result = advance(begin, steps)
                check(
                    state(result) == state(reference)
                    and result["elapsed_moves"] == 100 * steps,
                    f"{begin} +{steps} differs from BN {end}",
                )
                fired = rounds if end == stages[-1] else 0
                hits = shots(result)
                check(len(hits) == fired, f"{begin} +{steps} projectile count")
                for hit in hits:
                    trajectory = hit["trajectory"]
                    check(
                        hit["result"] == "hit"
                        and hit["defender"]
                        == (
                            {"monster": "mon_zombie_hulk"}
                            if side == "friendly"
                            else "player"
                        )
                        and trajectory["landing"]
                        == trajectory["aim"]
                        == trajectory["path"][-1]
                        and trajectory["gun"]
                        == {
                            "attack": "gun",
                            "weapon": "ksub2000_turret_fake",
                            "ammo": "9mmfmj",
                        }
                        and hit["damage"]
                        == [{"kind": "bullet", "raw": 31, "blocked": 0, "dealt": 31}],
                        f"{begin} +{steps} shot {hit}",
                    )
                # BN rounds each fractional hit to 30 or 31. CRT applies
                # one deterministic rounding step after armor on each hit.
                damage = player_hp(before) - player_hp(result)
                measured = player_hp(before) - player_hp(reference)
                if side == "friendly":
                    check(damage == measured == 0, f"{begin} friendly fire")
                    damage = hulk(before)["hp"] - hulk(result)["hp"]
                    measured = hulk(before)["hp"] - hulk(reference)["hp"]
                    check(
                        bool(hulk(result)["bleeding"]) == bool(fired),
                        f"{begin} bleeding",
                    )
                check(
                    30 * fired <= measured <= 31 * fired == damage,
                    f"{begin} +{steps} CRT damage {damage}, BN {measured}",
                )
                say(f"Verified {begin} +{steps} against BN {end}")

    for begin in ("screened", "adjacent"):
        result = advance(begin, 3)
        reference = initial["screened_wait" if begin == "screened" else begin]
        check(
            state(result) == state(reference)
            and not shots(result)
            and hulk(result)["hp"] == 480
            and player_hp(result) == player_hp(reference),
            f"{begin} failed to protect the survivor",
        )
    check(state(initial["adjacent_fired"])[2] == {"9mmfmj": 86}, "BN adjacent burst")
    empty = advance("hostile_fired", 1)
    gun = light_turret(empty)["gun_attacks"][0]
    check(
        state(initial["empty_aim"])[1] == 15000
        and gun["shots"] == gun["aimed"] == gun["cooldown"] == 0
        and state(empty)[1] == 0
        and not shots(empty),
        "empty turret tried to aim",
    )
    say("Verified friendly fire protection and no new aim after the last shot")


def verify(stage):
    native_turret(stage.name, stage.report, stage.source)


def resume(run):
    continue_turret(run.play, run.initial, run.say)
