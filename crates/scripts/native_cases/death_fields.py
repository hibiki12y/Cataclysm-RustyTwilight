"""Monsters that leave a field when they die."""

from native_shared.blasts import bn_fields, saved_fields
from native_shared.common import check
from native_shared.items import bn_ground, crt_ground

DEATH_FIELDS = {
    # The first hit on the grub or smoker misses at seed 317.
    "acid": ("fd_acid", "dd", 3, 3),
    "smoke": ("fd_smoke", "dd", 150, 175),
    "gas": ("fd_toxic_gas", "d", 150, 175),
    "haze": ("fd_fungal_haze", "d", 60, 100),
    "bile": ("fd_bile", "d", 14, 16),
}
STAGES = tuple(name + suffix for name in DEATH_FIELDS for suffix in ("_alive", ""))
GFX = True


def native_death_fields(stage, report, source, cells, slot):
    """Compare every intensity and age, including tiles outside player sight."""
    actual = saved_fields(slot, report)
    if stage.endswith("_alive"):
        (native,) = source["active_monsters"]
        (target,) = report["monsters"]
        check(
            not actual
            and native["typeid"] == target["id"]
            and target["hp"] == native["hp"] == 1,
            f"{stage} expected an injured creature on clear ground",
        )
        return
    expected = bn_fields(cells, source["player"]["abs_pos"][2])
    check(
        # Each capture has a single material on an initially clear map.
        len({kind for _, _, kind in expected}) == 1
        and expected == actual
        and not report["monsters"]
        and not source["active_monsters"]
        and not bn_ground(source, cells)
        and not crt_ground(report),
        f"{stage} failed to preserve a native death field",
    )


def continue_death_fields(play, initial, folder, say):
    """Hit the original creature after removing the BN saves, then reload."""
    for stage, (kind, keys, low, high) in DEATH_FIELDS.items():
        source = stage + "_alive"
        start = ["--load", source]
        if len(keys) == 2:
            missed = play("missed", start, keys[0])
            check(
                not missed["kills"] and len(missed["monsters"]) == 1,
                f"{stage} expected a dodge before the killing blow",
            )
            start = ["--load", "missed"]
        result = play("killed", start, keys[-1])
        released = saved_fields(folder / "killed", result)
        native = saved_fields(folder / stage, initial[stage])
        x, y, _ = initial[source]["bn_import"]["current_position"]
        center = (x + 1, y, kind)
        amount = sum(n for n, _ in released.values())
        check(
            result["kills"] == 1
            and not result["monsters"]
            and not crt_ground(result)
            and not result["tactics"]["corpses"]
            and center in native
            and released.get(center) == native[center]
            and all(f == kind and px <= x + 1 for px, _, f in released)
            and low <= amount <= high
            and result["fields"] == initial[stage]["fields"],
            f"{stage} wrong death yield, source or wall crossing",
        )
        resumed = play("reopened", ["--load", "killed"], "")
        check(
            resumed == result
            and (folder / "reopened").read_bytes() == (folder / "killed").read_bytes(),
            f"{stage} changed a cloud or corpse on reload",
        )
    say("Verified five death fields on both sides of the killing blow")


def verify(stage):
    native_death_fields(stage.name, stage.report, stage.source, stage.cells, stage.slot)


def resume(run):
    continue_death_fields(run.play, run.initial, run.folder, run.say)
