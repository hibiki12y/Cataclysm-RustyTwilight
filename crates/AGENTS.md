# Rusty Twilight development

- Run `cargo fmt --all`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and
  `cargo test --workspace --locked` from the repository root for Rust changes.
- Keep BN map rules in `crt-core`. Keep terminal I/O, controls and the relay scenario in `crt`.
- Check CLI defaults against `--help` when combining modes. For example, `--overmap` uses seed 0
  on its own and seed 42 with `--survival`. An explicit `--seed` takes precedence in both modes.
- Check both languages at 56×21 and 80×24 after sidebar changes. At the minimum size only
  14 map rows are visible, so assert that key hints appear as well as checking line widths.
- Test saves with a separate data directory. The catalog scans every .json and .jsonc file under its root,
  so keep checkpoints outside it and check explicit autosave paths before entering the terminal.
- Check data-dependent assumptions against the checkout. In particular, passability and
  transparency are independent. An open cardboard door is passable and still blocks sight.
  For reach attacks, check the occupant of a passable square before testing whether its
  opacity hides the next square. Test both the destination and an intermediate door.
- When updating BN, investigate changed counts and replay results before adjusting tests.
  Keep the baseline and any deliberate differences in `crates/README.md` up to date.
- Read the cost of a strike before applying it. Stamina may change during the strike, so
  the post-action preview prices the next one. Test a low-stamina route and reload mid-turn.
- `Map::step_cost` gives the raw terrain cost. Use `World::walking_route` for player paths.
  A floor diagonal costs 142 on the map, 141 walking and 70 running in survival mode.
  Check for an automatic return to walking after charging a step and before turn recovery.
- Save BN item ids and resolved weapon eligibility, including inherited fields. Catalog
  indexes can shift when another id is added. A missing volume and an explicit 1 ml
  volume can display identically but produce different equipment rules.
- Keep large objects such as `broken_uafv_xm246e1` collectible. Its bashing value is
  positive but its swing exceeds the move limit. Only legacy weapon fixtures may omit
  both dimensions and still be wielded.
- For C++ mapgen comparisons, set `disable_mapgen = false` after `clear_all_state()` with
  `restore_on_out_of_scope`. Otherwise the Catch runner substitutes a grass field for every id.
- Check mapgen ranges against both `jmapgen_int` constructors. A one-element coordinate array
  is fixed, while a one-element array for a defaulted field retains its default upper endpoint.
- Check placement markers against the underlying furniture and terrain glyphs. For example,
  `lab_escape_cells` uses `&` for furniture as well as for overlapping placements in the overlay.
- Mission data sets may contain mining loot in terrain files without the referenced items.
  Use `Catalog::load_for_mission` for play. Keep all group checks in previews and data audits.
- Check `chance` against the relevant BN class. It defaults to 1% for `items`, 100% for
  `place_loot`, and one in N for `monsters`. Probe monster passability before regional replacement.
- Catch resets the clock to turn zero. For deterministic monster group comparisons, restore the
  clock on scope exit and set it to eight hours after the cataclysm for the sample.
- For an isolated BN data check, run `just run tiles --userdir PATH --check-mods`. The game
  treats arguments after `--check-mods` as mod IDs. Catch2 spells its option `--user-dir=PATH`.
