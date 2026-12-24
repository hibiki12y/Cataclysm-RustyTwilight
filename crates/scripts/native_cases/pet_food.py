"""Food for a dog that is wild, tame or bonded."""

from native_shared.common import check
from native_shared.items import check_supplies
from native_shared.pets import pet_duration, stair_dogs

STAGES = (
    "before",
    "refused",
    "tamed",
    "declined",
    "refreshed",
    "trusted",
    "bonded",
    "last",
)
GFX = True


def native_food(stage, report, source):
    """Compare physical portions, taming, both clocks and the saved bond target."""
    (original,) = source["active_monsters"]
    (dog,) = stair_dogs(report)
    care = dog["animal_care"]
    tame = "pet" in original["effects"]
    owner = original["bonded_character_id"]
    bond = {
        "bond_level": original["pet_bond_level"],
        "bonding_seconds": pet_duration(original, "pet_bonding"),
        "bonded_character_id": owner if owner > 0 else None,
    }
    check(
        dog["name"] == original["unique_name"] == "Cedar"
        and care["tame"] == tame == (original["friendly"] == -1)
        and care["well_fed_seconds"] == pet_duration(original, "well_fed")
        and dog.get("pet_bond") == (bond if tame else None)
        and owner == (source["player"]["id"] if stage in ("bonded", "last") else -1),
        f"{stage} dog, food and bonding timers",
    )
    portions = {it["typeid"]: it.get("charges", 1) for it in source["player"]["inv"]}
    check_supplies(report, portions, carried=True)
    check(
        report["inventory"].get("dogfood", 0) == portions.get("dogfood", 0),
        f"{stage} remaining rations",
    )


def toward(report):
    """The keys that feed the dog on the square where it stands now."""
    x, y = report["player"]
    (dog,) = stair_dogs(report)
    at = dog["position"]
    return f"_{'789456123'[3 * (at[1] - y + 1) + at[0] - x + 1]}w]."


def continue_food(play, initial, folder):
    """Resume the second-serving question and compare both ends of the bond scale."""

    def compare_meal(stage, actual, moves):
        (dog,) = stair_dogs(actual)
        (original,) = stair_dogs(initial[stage])
        check(
            actual["elapsed_moves"] == moves
            and actual["inventory"] == initial[stage]["inventory"]
            and dog["animal_care"]["tame"] == original["animal_care"]["tame"]
            and dog["animal_care"]["well_fed_seconds"]
            == original["animal_care"]["well_fed_seconds"],
            f"{stage} portions, time and taming",
        )
        if stage == "refreshed":
            # The engines roll independently during the eight-hour bonding window.
            bond = dog["pet_bond"]
            check(
                (bond["bond_level"], bond["bonding_seconds"])
                in ((1, 28797), (2, 57597))
                and bond["bonded_character_id"] is None,
                "refeeding bond roll",
            )
        else:
            check(
                dog.get("pet_bond") == original.get("pet_bond"),
                f"{stage} bond and owner",
            )

    wrong = "_6w."
    refused = play("wrong", ["--load", "before"], wrong)
    compare_meal("refused", refused, 100)
    # The wild dog may take a step while the survivor waits.
    feed = toward(refused)
    tamed = play("fed", ["--load", "wrong"], feed)
    compare_meal("tamed", tamed, 200)
    second = toward(tamed)
    pending = play("question", ["--load", "fed"], second)
    check(
        pending["mobility"]["feed"]["confirm"]
        and pending["elapsed_moves"] == 200
        and pending["inventory"] == tamed["inventory"],
        "a second helping waits for confirmation",
    )
    declined = play("no", ["--load", "question"], "n")
    compare_meal("declined", declined, 300)
    third = toward(declined)
    again = play("again", ["--load", "no"], third + ".")
    compare_meal("refreshed", again, 400)
    check(
        play("nonstop", ["--load", "before"], wrong + feed + second + "n" + third + ".")
        == again
        and (folder / "nonstop").read_bytes() == (folder / "again").read_bytes(),
        "resumed meals and bonding roll",
    )
    bonded = play("owner", ["--load", "trusted"], toward(initial["trusted"]))
    compare_meal("bonded", bonded, 100)
    last = play("final", ["--load", "owner"], toward(bonded) + ".")
    compare_meal("last", last, 200)


def verify(stage):
    native_food(stage.name, stage.report, stage.source)


def resume(run):
    continue_food(run.play, run.initial, run.folder)
