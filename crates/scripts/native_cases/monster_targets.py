"""A monster picks the survivor or another monster.

Each row is one monster beside the survivor and one other monster. BN CHECKs
the goal square of the actor in the capture; its direction from the actor is
listed here. CRT imports the save from before BN's turn, waits, and the actor
must go the same way.
"""

from native_shared.common import check

# The actor and the sign of the way east to BN's goal; zero stays.
ROWS = {
    "nearer": ("mon_zombie", 1),
    "farther": ("mon_zombie", -1),
    "hate": ("mon_wasp", 1),
    "ignored": ("mon_wasp", 0),
    "clever": ("mon_copbot", 1),
    "fungus": ("mon_zombie_fungus", 1),
    "flight": ("mon_rabbit", -1),
}
STAGES = tuple(f"{row}_before" for row in ROWS)
GFX = True


def verify(stage):
    row = stage.name.removesuffix("_before")
    actor, way = ROWS[row]

    def east(report):
        (found,) = (m for m in report["monsters"] if m["id"] == actor)
        return found["position"][0]

    moved = stage.slot.with_name(f"{stage.name}_moved")
    later = stage.play(moved, ["--load", stage.slot], "...")
    step = east(later) - east(stage.report)
    check(
        (step > 0) - (step < 0) == way,
        f"{row}: {actor} went {step} squares east, BN's goal is {way}",
    )
    again = stage.play(moved.with_name(f"{row}_again"), ["--load", moved], "")
    check(again == later, f"{row} changed after a reload")
