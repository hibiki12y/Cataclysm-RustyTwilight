"""Lessons for a dog, with a pause and a failure."""

from native_shared.common import check
from native_shared.pets import check_lesson, pet_duration, stair_dogs

STAGES = (
    "hungry",
    "unskilled",
    "ready",
    "training",
    "later",
    "paused",
    "resumed",
    "last",
    "done",
    "failed",
    "bonded",
    "maximum",
)
GFX = True
KEYS = "_6+"


def native_pet_training(stage, report, source):
    """Check the dog's actual level, the handler and the interrupted BN lesson."""
    player = source["player"]
    (original,) = source["active_monsters"]
    (dog,) = stair_dogs(report)
    skill = player["skills"]["survival"]["level"]
    level = original["training_level"]
    fed = pet_duration(original, "well_fed")
    owner = original["bonded_character_id"]
    info = report["mobility"]["training_preview"]
    check(
        report["mobility"]["train"]
        and dog["name"] == original["unique_name"] == "Cedar"
        and dog["hp"] == original["hp"] == 30
        and dog.get("training_level", 0) == info["level"] == level
        and info["max_level"] == 3
        and dog.get("max_hp", 30) == info["max_hp"] == (30, 36, 43, 51)[level]
        and info["skill"] == "survival"
        and info["min_skill"] == 3
        and info["skill_level"] == skill
        and info["can_train"] == (level < 3 and skill >= 3 and fed > 0)
        and info["well_fed"] == (fed > 0)
        and dog["animal_care"]["well_fed_seconds"] == fed
        and info["bonded"] == (owner == player["id"])
        and dog["pet_bond"]
        == {
            "bond_level": original["pet_bond_level"],
            "bonding_seconds": pet_duration(original, "pet_bonding"),
            "bonded_character_id": owner if owner > 0 else None,
        },
        f"{stage} training level, health, food, skill and bond",
    )
    paused = bool(player["backlog"])
    job = player["backlog"][0] if paused else player["activity"]
    left = job.get("moves_left") if job["type"] == "ACT_TRAIN_PET" else None
    check(
        info["paused"] == paused == (stage == "paused")
        and info["remaining_moves"] == left
        and info["moves"] == info["elapsed_moves"] == (left or 360000)
        and info["waiting_seconds"] == pet_duration(original, "ai_waiting"),
        f"{stage} active or suspended training and wait",
    )
    if left is not None:
        refs = job["monsters"]
        check(
            job["moves_total"] == 360000
            and len(refs) == (2 if stage in ("resumed", "last") else 1)
            and all(r == refs[0] for r in refs),
            f"{stage} retained training partner",
        )


def continue_pet_training(play, initial, folder):
    """Match both a resumed lesson and the bonded handler's final level to BN."""

    def preview(state):
        return state["mobility"]["training_preview"]

    def match(actual, stage, moves):
        expected = initial[stage]
        (dog,) = stair_dogs(actual)
        (other,) = stair_dogs(expected)
        check_lesson(actual, expected, moves)
        check(
            dog["hp"] == other["hp"]
            and dog.get("max_hp") == other.get("max_hp")
            and dog.get("training_level") == other.get("training_level")
            and dog["pet_bond"] == other["pet_bond"]
            and dog["animal_care"]["well_fed_seconds"]
            == other["animal_care"]["well_fed_seconds"],
            f"{stage} lesson, time, health and bonding",
        )

    partial = play("partial", ["--load", "ready"], "x_6+")
    match(partial, "paused", 1000)
    resumed = play("second-pause", ["--load", "paused"], "x_6+")
    check(
        resumed["elapsed_moves"] == 1000
        and preview(resumed)["waiting_seconds"]
        == preview(initial["resumed"])["waiting_seconds"] - 10
        and preview(resumed)["remaining_moves"] == 358000
        and preview(resumed)["paused"]
        and preview(resumed)["level"] == 0,
        "a resumed lesson adds an hour of waiting without resetting its progress",
    )
    for stage in ("training", "later", "paused", "resumed", "last"):
        end = play(stage + "-end", ["--load", stage], "._6+")
        match(end, "done", preview(initial[stage])["remaining_moves"])
    split = play("split", ["--load", "partial"], "._6+")
    match(split, "done", 360000)
    check(
        play("nonstop", ["--load", "ready"], "x_6+._6+") == split
        and (folder / "nonstop").read_bytes() == (folder / "split").read_bytes(),
        "reloading a partial lesson changed the final checkpoint",
    )
    match(play("capped", ["--load", "bonded"], "._6+"), "maximum", 360000)


def verify(stage):
    native_pet_training(stage.name, stage.report, stage.source)


def resume(run):
    continue_pet_training(run.play, run.initial, run.folder)
