# Cataclysm: Rusty Twilight

Read [the development guide](docs/README.md), [justfile](justfile) and
[the Rust workspace guidelines](crates/AGENTS.md) first. Search for an existing solution before
writing one. Keep the requested behavior and visible content when fixing a bug.

## Code and data

- Put game rules, BN data loading, save compatibility and deterministic simulation in
  `crates/crt-core`. Keep SIMD kernels in `crates/crt-kernel` and user interfaces in `crates/crt`.
  Follow the [client boundary](outputs/crt-port/client-boundary.md) for all three clients.
- Use the [BN compatibility fixtures](tests/data/bn/README.md) to compare behavior.
  Keep the former C++ engine, test producer and build products in a separate checkout.
  Preserve provenance and investigate differences before replacing any recorded value.
  Use `outputs/crt-port/tests/port_fixture.py` to recreate earlier package states in a test
  copy. Keep the completed port plan unchanged. Add test-only ignore rules to the temporary
  clone and run the pool tests both normally and under `nice -n 10`.
- Close multi-frame image files in the terminal capture tool and its tests. Check frame
  timing, colors and file handles with Python resource warnings enabled.
- Use real bound objects in Lua integration tests. Annotate function parameters with
  `---@param` and use `---@class` and `---@field` for table shapes. Fix binding metadata at
  its source. Check both the supported and unsupported BN methods when adding a binding.
- Preserve field semantics in JSON and JSONC, including inheritance and units. Digital files,
  including scanned books, need at least 1 ml of volume.
- Keep translation context and every requested meaning. Consult the locale glossary before
  translating. Check modified catalogs with `msgfmt -f -c -o /dev/null PATH` and
  `./tools/check_po_printf_format.py`. Fix every reported error.

## Workflow

1. Work on the requested branch. For a linked issue, inspect it with `gh` and use an isolated
   worktree. Preserve user changes and local configuration.
2. Format touched files with `just fmt <paths>`. Use `cargo fmt --all` for the Rust workspace.
   Review the diff for unrelated edits. The staged formatter stops on partially staged files.
3. Use `just build`, `just run --campaign` or `just tiles`. Run `just check` for formatting,
   JSON, dialogue, Clippy, browser modules and the default workspace tests. Stable Rust is
   required for the optional feature suite and `just crt-compare`. Keep default features
   compatible with Rust 1.75.
4. Add a short `///` comment to each new Rust test describing the behavior, reason and setup.
   Use the production refresh and input path for UI tests. Reproduce regressions with fixed
   seeds, temporary directories and the exact failing CI command.
5. Review [the CI checks](.github/workflows/rust.yml). Keep checkout credentials disabled,
   permissions read-only and action references pinned. Run `actionlint` and `dprint check`.
   Check both Docker build contexts with `just check-images` after changing image inputs.
   Include installed catalogs, generated translation templates and local backups in the
   context test. Only files the game reads belong in the image.
   Pass `data/json` directly to the recursive dialogue validator. Check root files, nested
   topics and `npc_first_topic` effects against the archived records.
6. Use atomic [Conventional Commits](docs/en/contribute/changelog_guidelines.md), with a body
   or footer only when essential. Use the [PR template](.github/pull_request_template.md).
   Track requested pushes and PR checks to completion. Fix branch failures, then rerun
   or report transient failures with the job name.
7. Follow the [contribution policy](CONTRIBUTING.md). AI writes code, tests and PR text here, and
   human-written code is discouraged. Name the model in a commit trailer, and report only checks
   that ran.
   File and read issues only with `python3 crates/scripts/issues.py` ([issue-round](./.agents/skills/issue-round/SKILL.md)). Never write to Bright Nights: no push, PR, issue, comment or link to its issues or PRs. Write `BN 1234` instead.
8. During the alpha, the owner authorized deployment on 2026-12-30 and requested fewer builds on 2027-01-01.
   - Test each fix and the code around it. Combine ready patches before building the release and its images. Keep each fix in its own commit.
   - Reuse the same binary for checks of the same revision, target and features. Put `CARGO_TARGET_DIR` and `TMPDIR` on a non-SSD volume when available. Set `CARGO_INCREMENTAL=0` for one-off builds. Remove finished worktrees and disposable build outputs.
   - Run the full suite once on the integrated changes. Start each bundled mod with `crates/scripts/mod-starts.py CRT`, check upgrades and play in a trial container. Deploy the tested image without rebuilding it. Guest worlds may start anew. Repair or roll back any failure that the parallel suite finds.
   - Keep the image that ran before as `rollback-*`, look at the public site after the swap, then push and close the issues.
   - Saves of older releases must still open. Ask the owner first about secrets, access, paid services, deleting saved data that is not a guest world, and pull requests of strangers.
9. If you find a mistake, fix it and update the applicable guidance for the next contributor.

## Private data

Use loopback and disposable credentials, volumes and saves for testing. Keep gateway keys,
lobby account files, local environment files and handoff notes out of Git, CI output and
container contexts. Check ignore rules when generated inputs change, then test every remaining
consumer from a fresh checkout. CI validates local builds only. Publishing or deploying needs
an explicit decision by the project owner.
