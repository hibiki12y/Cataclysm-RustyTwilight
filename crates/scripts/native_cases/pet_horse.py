"""One lesson for a horse."""

from native_shared.common import check
from native_shared.pets import check_lesson, pet_duration

STAGES = ("ready", "trained")
GFX = True
KEYS = "_6+"


def native_pet_horse(stage, report, source):
    """BN writes the learned combat mount flag as an integer in monster_flags."""
    (original,) = source["active_monsters"]
    (horse,) = report["monsters"]
    info = report["mobility"]["training_preview"]
    trained = stage == "trained"
    check(
        horse["id"] == original["typeid"] == "mon_horse"
        and horse["name"] == original["unique_name"] == "Willow"
        and horse["hp"] == original["hp"] == 90
        and info["max_hp"] == (108 if trained else 90)
        and info["level"] == original["training_level"] == int(trained)
        and info["combat_mount"] == bool(original["monster_flags"]) == trained
        and info["can_train"] != trained
        and horse["animal_care"]["well_fed_seconds"]
        == pet_duration(original, "well_fed")
        and horse["pet_bond"]["bond_level"] == original["pet_bond_level"]
        and horse["pet_bond"]["bonding_seconds"]
        == pet_duration(original, "pet_bonding"),
        f"{stage} saved horse training, food, combat flag and bond",
    )


def continue_pet_horse(play, initial, folder):
    """Compare the first lesson with a horse trained by BN and reopen its save."""
    trained = play("lesson", ["--load", "ready"], "._6+")
    expected = initial["trained"]
    (horse,) = trained["monsters"]
    check_lesson(trained, expected, 360000)
    check(
        horse["pet_bond"] == expected["monsters"][0]["pet_bond"]
        and horse["training_level"] == 1
        and horse["hp"] == 90
        and horse["max_hp"] == 108
        and play("again", ["--load", "lesson"], "") == trained
        and (folder / "again").read_bytes() == (folder / "lesson").read_bytes(),
        "training did not preserve the horse's combat flag and health on reload",
    )


def verify(stage):
    native_pet_horse(stage.name, stage.report, stage.source)


def resume(run):
    continue_pet_horse(run.play, run.initial, run.folder)
