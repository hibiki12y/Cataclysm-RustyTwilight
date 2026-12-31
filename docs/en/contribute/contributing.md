# Contributing to Rusty Twilight

AI writes the code here, and people decide what it must do. Read the
[contribution policy](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/rusty-twilight/CONTRIBUTING.md) first.

Start at the repository root. The simulation and data loader live in `crates/crt-core`,
the compute kernels in `crates/crt-kernel` and the three clients in `crates/crt`.
Keep gameplay independent of language, renderer and thread scheduling.

1. Read the [development guide](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/main/docs/README.md)
   and the workspace instructions in `crates/AGENTS.md`.
2. Add a reproducible check for the change. Use a temporary save directory and fixed seed.
   For save changes, verify that earlier campaigns retain their original rules.
3. Format changed files with `just fmt FILE...`. Run `just check` and the affected optional
   feature tests. Compare rule changes with `just crt-compare`.
4. Use a [Conventional Commit](changelog_guidelines.md). Describe the effect and the checks
   in the pull request. Review any attachments for private data before sharing them.

The [current CI](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/main/.github/workflows/rust.yml)
tests on pushes and pull requests. Use the manual run option to repeat the checks.
