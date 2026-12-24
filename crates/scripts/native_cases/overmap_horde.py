"""Hordes that wait on an overmap, before and after BN spawns them."""

from native_shared.overmap_hordes import native_overmap_horde

STAGES = ("far", "arrive", "spawned")
GFX = True


def more_maps(names):
    """The near hordes wait on the map tiles around the survivor."""
    around = ("98.100", "100.101", "101.100")
    return [f"maps/3.3.0/{name}.0.map" for name in around]


def verify(stage):
    return native_overmap_horde(
        stage.name, stage.report, stage.source, stage.cells, stage.world, stage.slot
    )
