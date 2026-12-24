"""Smoke case for `b_monster_ecology_test.cpp` (`[crt_native_ecology]`)."""

from pathlib import Path


def run(env) -> None:
    """Import BN ecology capture stages (`ecology`, `ecology_after`, `ecology_later`)."""
    root = Path(env.capture_dir)
    for stage in ("ecology", "ecology_after", "ecology_later"):
        save = root / stage
        if not save.exists():
            continue
        env.check_import(save, stage=stage)
