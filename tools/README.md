# Game data utilities

Run `just lint-json lint-dialogue` from the repository root to check JSON and NPC dialogue.
The dialogue check scans the full data tree once. It compares undefined NPC and response
targets with the [archived BN list](../tests/data/bn/README.md). To include a mod in a
diagnostic run, use `python3 tools/dialogue_validator.py data/json data/mods/MOD_ID`.
Use `check_po_printf_format.py` with Python's `polib` package for local translation catalogs.

The `json_tools`, `gfx_tools` and map utilities support the Bright Nights data formats that CRT
imports. Use disposable copies when converting game data. See [the development guide](../docs/README.md)
for the Rust workspace, save compatibility and browser tests.
