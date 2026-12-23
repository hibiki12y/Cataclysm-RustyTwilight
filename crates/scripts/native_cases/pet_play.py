"""Play with a dog, with a pause."""

from native_shared.common import check
from native_shared.pets import pet_duration, stair_dogs

STAGES = ("before", "playing", "later", "paused", "resumed", "done")
GFX = True
KEYS = "_6y"


def native_play(stage, report, source):
    """Compare the active or suspended job, the real partner and both clocks."""
    player = source["player"]
    (original,) = source["active_monsters"]
    (dog,) = stair_dogs(report)
    active = player["activity"]
    paused = stage == "paused"
    job = player["backlog"][0] if paused else active
    left = job.get("moves_left") if job["type"] == "ACT_PLAY_WITH_PET" else None
    preview = report["mobility"]["play_preview"]
    morale = [
        p["bonus"] for p in player["morale"] if p["type"] == "morale_play_with_pet"
    ]
    check(
        dog["name"] == original["unique_name"] == "Cedar"
        and dog["pet_bond"]["bond_level"] == original["pet_bond_level"]
        and dog["pet_bond"]["bonding_seconds"] == pet_duration(original, "pet_bonding")
        and report["mobility"]["play"]
        and preview["remaining_moves"] == left
        and preview["paused"] == paused
        and preview["waiting_seconds"] == pet_duration(original, "ai_waiting")
        and report["training"]["pet_play_morale"]
        == preview["morale_bonus"]
        == sum(morale)
        and len(morale) == int(stage == "done"),
        f"{stage} imported activity, partner, wait, bond and morale",
    )
    check(
        (left is None) == (stage in ("before", "done")),
        f"{stage} native play activity state",
    )
    if left is not None:
        refs = job["monsters"]
        check(
            len(refs) == (2 if stage == "resumed" else 1)
            and all(r == refs[0] for r in refs)
            and preview["min_moves"] == preview["max_moves"] == left
            and preview["min_elapsed_moves"] == preview["max_elapsed_moves"] == left,
            f"{stage} retained play work and repeated references",
        )


def continue_play(play, initial, folder):
    """Resume after deleting the sources and compare split and direct histories."""

    def preview(state):
        return state["mobility"]["play_preview"]

    def finish(state, moves):
        check(
            state["elapsed_moves"] == moves
            and preview(state)["remaining_moves"] is None
            and preview(state)["waiting_seconds"] == 0
            and not preview(state)["paused"]
            and 3 <= state["training"]["pet_play_morale"] <= 10,
            "complete only the remaining play activity and clear its wait",
        )

    cancelled = play("cancel", ["--load", "before"], "n")
    check(
        cancelled["elapsed_moves"] == 0
        and cancelled["monsters"] == initial["before"]["monsters"]
        and cancelled["training"]["pet_play_morale"] == 0,
        "declining play must not start bonding or award morale",
    )
    # Pick up the exact ten missing turns from the real initial job.
    partial = play("partial", ["--load", "playing"], "x_6y")
    check(
        partial["elapsed_moves"] == 1000
        and preview(partial) == preview(initial["paused"])
        and partial["monsters"][0]["pet_bond"]
        == initial["paused"]["monsters"][0]["pet_bond"],
        "play for ten seconds, then pause the same job",
    )
    remaining = preview(initial["later"])["remaining_moves"]
    for stage in ("later", "paused", "resumed"):
        end = play(stage + "-end", ["--load", stage], "._6y")
        finish(end, remaining)
    # Resumption adds the new wait to the old one while progress stays fixed.
    resumed = play("second-pause", ["--load", "paused"], "x_6y")
    check(
        preview(resumed)["waiting_seconds"]
        == preview(initial["resumed"])["waiting_seconds"] - 10
        and preview(resumed)["remaining_moves"] == remaining - 1000
        and resumed["training"]["pet_play_morale"] == 0,
        "second pause preserves accumulated waiting time without early morale",
    )
    split = play("split", ["--load", "second-pause"], "._6y")
    finish(split, remaining)
    check(
        play("nonstop", ["--load", "paused"], "x_6y._6y") == split
        and (folder / "nonstop").read_bytes() == (folder / "split").read_bytes(),
        "resuming play changed the checkpoint or random award",
    )


def verify(stage):
    native_play(stage.name, stage.report, stage.source)


def resume(run):
    continue_play(run.play, run.initial, run.folder)
