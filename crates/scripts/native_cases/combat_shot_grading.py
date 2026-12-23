"""The survivor and a zombie that one graded shot hit."""

from native_shared.common import check

STAGES = ("after",)
GFX = True


def verify(stage):
    # The other numbers of the capture are BN shares; CRT compares them in
    # world/ranged/flight/tests.rs, not from a save.
    found = [(m["id"], m["hp"]) for m in stage.report["monsters"]]
    check(found == [("mon_zombie", 70)], f"{stage.name} imported {found}")
