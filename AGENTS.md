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
- When changing versioned browser imports, update the private gateway asset allowlist
  and its TLS tests. Keep media files and arbitrary query strings blocked.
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
   Inspect guest Compose settings with a dummy tunnel token. Check both octal text
   and numeric file modes. Check every read-only mount, including bundled mods,
   with the default tile directory. Verify the live secret is available only in the
   connector when deploying. Never print the environment or secret contents.
   Pass `data/json` directly to the recursive dialogue validator. Check root files, nested
   topics and `npc_first_topic` effects against the archived records.
6. Use atomic [Conventional Commits](docs/en/contribute/changelog_guidelines.md), with a body
   or footer only when essential. Use the [PR template](.github/pull_request_template.md).
   Track requested pushes and PR checks to completion. Fix branch failures, then rerun
   or report transient failures with the job name.
7. If you find a mistake, fix it and update the applicable guidance for the next contributor.

## Private data

Use loopback and disposable credentials, volumes and saves for testing. Keep gateway keys,
lobby account files, local environment files and handoff notes out of Git, CI output and
container contexts. Check ignore rules when generated inputs change, then test every remaining
consumer from a fresh checkout. CI validates local builds only.

## Deployment

The owner authorized alpha deployments on 2026-12-30 and requested fewer builds on 2027-01-01.
Test each fix, combine ready patches and build each release artifact once per configuration.
Use non-SSD storage for build output and scratch files when available. Clean up temporary worktrees.
Check upgrades and bundled mods on the integrated revision. Play the image in a trial container
on loopback and deploy that same image. Guest worlds may start anew. Keep the image that
ran before as `rollback-*`, look at the public site after the swap, then push. Ask the owner first
about secrets, access, paid services, saved data that is not a guest world and pull requests of
strangers.
