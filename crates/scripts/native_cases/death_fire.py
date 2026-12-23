"""Monsters that burn or fizzle when they die."""

from native_shared.blasts import burst_stages, native_burst, resume_bursts

STAGES = burst_stages("death_fire")
GFX = True
# This seed loses both coin flips that the usual one wins.
SEEDS = {"fuel_alive": "42", "fizzle_alive": "42"}


def verify(stage):
    native_burst(stage.name, stage.report, stage.source, stage.cells, stage.slot)


def resume(run):
    resume_bursts(run, STAGES)
